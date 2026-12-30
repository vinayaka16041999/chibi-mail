use std::sync::{Arc, OnceLock};
use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, Mutex};
use tokio::task::JoinHandle;

use crate::error::{MailError, Result};
use crate::mail::accounts;
use crate::state::{AppState, UiEvent};
use crate::types::{Account, AccountAuthMetadata, AuthKind, Provider};

pub use crate::types::is_placeholder_client_id;

pub const REDIRECT_PORT: u16 = 7891;
pub const REDIRECT_URI: &str = "http://localhost:7891/callback";
const CALLBACK_TIMEOUT: Duration = Duration::from_secs(300);
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthEndpoints {
    pub auth_url: String,
    pub token_url: String,
    pub userinfo_url: Option<String>,
    pub tokeninfo_url: Option<String>,
    pub redirect_uri: String,
}

impl OAuthEndpoints {
    pub fn for_provider(provider: &Provider) -> Self {
        let (auth_url, token_url, userinfo_url, tokeninfo_url) = match provider {
            Provider::Gmail => (
                "https://accounts.google.com/o/oauth2/v2/auth",
                "https://oauth2.googleapis.com/token",
                Some("https://openidconnect.googleapis.com/v1/userinfo"),
                Some("https://oauth2.googleapis.com/tokeninfo"),
            ),
            Provider::Outlook => (
                "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
                "https://login.microsoftonline.com/common/oauth2/v2.0/token",
                Some("https://graph.microsoft.com/oidc/userinfo"),
                None,
            ),
            Provider::Custom => ("", "", None, None),
        };
        Self {
            auth_url: auth_url.to_string(),
            token_url: token_url.to_string(),
            userinfo_url: userinfo_url.map(str::to_string),
            tokeninfo_url: tokeninfo_url.map(str::to_string),
            redirect_uri: REDIRECT_URI.to_string(),
        }
    }

    pub fn with_redirect_uri(mut self, redirect_uri: impl Into<String>) -> Self {
        self.redirect_uri = redirect_uri.into();
        self
    }
}

impl Default for OAuthEndpoints {
    fn default() -> Self {
        Self::for_provider(&Provider::Gmail)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<i64>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub id_token: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthErrorKind {
    MissingClientConfig,
    MissingMailScope,
    ExpiredOrRevoked,
    NetworkOrTransient,
    Other,
}

pub type AuthFailureKind = AuthErrorKind;

pub fn classify_auth_error(err: &str) -> AuthFailureKind {
    let message = err.to_ascii_lowercase();
    if message.contains("missingclientconfig")
        || message.contains("client id")
        || message.contains("client_id")
        || message.contains("placeholder")
        || message.contains("client secret")
        || message.contains("client_secret")
        || message.contains("invalid_client")
    {
        AuthFailureKind::MissingClientConfig
    } else if message.contains("missingmailscope")
        || message.contains("scope")
        || message.contains("mail.google.com")
        || message.contains("insufficient")
    {
        AuthFailureKind::MissingMailScope
    } else if message.contains("expired")
        || message.contains("revoked")
        || message.contains("invalid_grant")
        || message.contains("refresh token")
        || message.contains("reauthentication")
        || message.contains("needsreconnect")
    {
        AuthFailureKind::ExpiredOrRevoked
    } else if message.contains("network")
        || message.contains("timeout")
        || message.contains("request failed")
        || message.contains("transient")
        || message.contains("connect")
    {
        AuthFailureKind::NetworkOrTransient
    } else {
        AuthFailureKind::Other
    }
}

pub fn auth_error(kind: AuthErrorKind, message: impl Into<String>) -> MailError {
    MailError::Auth(format!("{kind:?}: {}", message.into()))
}

pub fn validate_client_id(client_id: &str) -> Result<()> {
    if is_placeholder_client_id(client_id) {
        return Err(auth_error(
            AuthErrorKind::MissingClientConfig,
            "OAuth client ID is missing or is a placeholder; configure a real client ID",
        ));
    }
    Ok(())
}

pub fn provider_scope(provider: &Provider) -> &'static str {
    match provider {
        Provider::Gmail => "openid email https://mail.google.com/",
        Provider::Outlook => "openid email offline_access https://outlook.office.com/Mail.ReadWrite https://outlook.office.com/SMTP.Send",
        Provider::Custom => "",
    }
}

fn random_url_safe(byte_len: usize) -> String {
    let mut bytes = vec![0_u8; byte_len];
    rand::thread_rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn generate_code_verifier() -> String {
    random_url_safe(64)
}

pub fn compute_code_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

fn generate_account_id() -> String {
    let mut bytes = [0_u8; 16];
    rand::thread_rng().fill_bytes(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn build_auth_url(provider: &Provider, client_id: &str, code_challenge: &str) -> String {
    let state = random_url_safe(32);
    build_auth_url_with_state(provider, client_id, code_challenge, &state, "")
}

pub fn build_auth_url_with_state(
    provider: &Provider,
    client_id: &str,
    code_challenge: &str,
    state: &str,
    email: &str,
) -> String {
    build_auth_url_with_endpoints(
        &OAuthEndpoints::for_provider(provider),
        provider,
        client_id,
        code_challenge,
        state,
        email,
    )
}

pub fn build_auth_url_with_endpoints(
    endpoints: &OAuthEndpoints,
    provider: &Provider,
    client_id: &str,
    code_challenge: &str,
    state: &str,
    email: &str,
) -> String {
    let Ok(mut url) = url::Url::parse(&endpoints.auth_url) else {
        return String::new();
    };
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("client_id", client_id);
        pairs.append_pair("response_type", "code");
        pairs.append_pair("redirect_uri", &endpoints.redirect_uri);
        pairs.append_pair("scope", provider_scope(provider));
        pairs.append_pair("state", state);
        pairs.append_pair("code_challenge_method", "S256");
        pairs.append_pair("code_challenge", code_challenge);
        if matches!(provider, Provider::Gmail | Provider::Outlook) {
            pairs.append_pair("access_type", "offline");
            pairs.append_pair("prompt", "consent");
        }
        if !email.is_empty() {
            pairs.append_pair("login_hint", email);
        }
    }
    url.to_string()
}

fn urlencoding(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(value) = u8::from_str_radix(&input[index + 1..index + 3], 16) {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(if bytes[index] == b'+' {
            b' '
        } else {
            bytes[index]
        });
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn extract_query_param(path: &str, key: &str) -> Option<String> {
    let query = path.split_once('?')?.1;
    query.split('&').find_map(|pair| {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        (name == key).then(|| percent_decode(value))
    })
}

fn parse_scopes(scope: &str) -> Vec<String> {
    scope
        .split(|character: char| character.is_whitespace() || character == ',')
        .filter(|scope| !scope.is_empty())
        .map(|scope| percent_decode(scope.trim_matches(['"', '\''])))
        .collect()
}

pub fn has_required_mail_scope(provider: &Provider, scope_str: &str) -> bool {
    let scopes = parse_scopes(scope_str);
    match provider {
        Provider::Gmail => scopes
            .iter()
            .any(|scope| scope == "https://mail.google.com/"),
        Provider::Outlook => {
            scopes.iter().any(|scope| scope.ends_with("Mail.ReadWrite"))
                && scopes.iter().any(|scope| scope.ends_with("SMTP.Send"))
        }
        Provider::Custom => true,
    }
}

fn http_client(timeout: Duration) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

async fn response_text(response: reqwest::Response) -> Result<(reqwest::StatusCode, String)> {
    let status = response.status();
    let body = response.text().await.map_err(|_| {
        auth_error(
            AuthErrorKind::NetworkOrTransient,
            "token response read failed",
        )
    })?;
    Ok((status, body))
}

pub async fn exchange_code_for_tokens(
    token_url: &str,
    client_id: &str,
    client_secret: &str,
    code: &str,
    code_verifier: &str,
) -> Result<TokenResponse> {
    exchange_code_for_tokens_with_redirect(
        token_url,
        client_id,
        client_secret,
        code,
        code_verifier,
        REDIRECT_URI,
    )
    .await
}

async fn exchange_code_for_tokens_with_redirect(
    token_url: &str,
    client_id: &str,
    client_secret: &str,
    code: &str,
    code_verifier: &str,
    redirect_uri: &str,
) -> Result<TokenResponse> {
    let mut body = format!(
        "grant_type=authorization_code&code={}&client_id={}&redirect_uri={}&code_verifier={}",
        urlencoding(code),
        urlencoding(client_id),
        urlencoding(redirect_uri),
        urlencoding(code_verifier),
    );
    if !client_secret.is_empty() {
        body.push_str("&client_secret=");
        body.push_str(&urlencoding(client_secret));
    }
    let response = http_client(HTTP_TIMEOUT)
        .post(token_url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|_| {
            auth_error(
                AuthErrorKind::NetworkOrTransient,
                "token exchange request failed",
            )
        })?;
    let (status, body) = response_text(response).await?;
    if !status.is_success() {
        let mut kind = classify_auth_error(&body);
        if kind == AuthErrorKind::Other {
            kind = if status.is_client_error() {
                AuthErrorKind::ExpiredOrRevoked
            } else {
                AuthErrorKind::NetworkOrTransient
            };
        }
        return Err(auth_error(
            kind,
            format!("token endpoint returned {status}"),
        ));
    }
    let tokens: TokenResponse = serde_json::from_str(&body)
        .map_err(|_| auth_error(AuthErrorKind::Other, "invalid token response"))?;
    if tokens.access_token.is_empty() {
        return Err(auth_error(
            AuthErrorKind::Other,
            "token response did not contain an access token",
        ));
    }
    Ok(tokens)
}

pub async fn refresh_token_request(
    token_url: &str,
    client_id: &str,
    client_secret: &str,
    refresh_token: &str,
) -> Result<TokenResponse> {
    if refresh_token.is_empty() {
        return Err(auth_error(
            AuthErrorKind::ExpiredOrRevoked,
            "NeedsReconnect: no refresh token is available",
        ));
    }
    let mut body = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}",
        urlencoding(refresh_token),
        urlencoding(client_id)
    );
    if !client_secret.is_empty() {
        body.push_str("&client_secret=");
        body.push_str(&urlencoding(client_secret));
    }
    let response = http_client(HTTP_TIMEOUT)
        .post(token_url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|_| auth_error(AuthErrorKind::NetworkOrTransient, "refresh request failed"))?;
    let (status, body) = response_text(response).await?;
    if !status.is_success() {
        let mut kind = classify_auth_error(&body);
        if kind == AuthErrorKind::Other {
            kind = if status.as_u16() == 400 || status.as_u16() == 401 {
                AuthErrorKind::ExpiredOrRevoked
            } else if status.is_server_error() {
                AuthErrorKind::NetworkOrTransient
            } else {
                AuthErrorKind::Other
            };
        }
        return Err(auth_error(
            kind,
            format!("refresh endpoint returned {status}"),
        ));
    }
    let tokens: TokenResponse = serde_json::from_str(&body)
        .map_err(|_| auth_error(AuthErrorKind::Other, "invalid refresh response"))?;
    if tokens.access_token.is_empty() {
        return Err(auth_error(
            AuthErrorKind::Other,
            "refresh response did not contain an access token",
        ));
    }
    Ok(tokens)
}

struct CallbackRequest {
    code: String,
    stream: TcpStream,
}

async fn read_request(stream: &mut TcpStream) -> Option<String> {
    let mut request = Vec::new();
    let mut buffer = [0_u8; 1024];
    loop {
        let count = stream.read(&mut buffer).await.ok()?;
        if count == 0 {
            break;
        }
        request.extend_from_slice(&buffer[..count]);
        if request.windows(4).any(|window| window == b"\r\n\r\n") || request.len() > 16 * 1024 {
            break;
        }
    }
    (!request.is_empty()).then(|| String::from_utf8_lossy(&request).into_owned())
}

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

async fn write_html(stream: &mut TcpStream, status: &str, title: &str, message: &str) {
    let body = format!(
        "<!doctype html><html><head><title>{}</title></head><body><h1>{}</h1><p>{}</p></body></html>",
        html_escape(title),
        html_escape(title),
        html_escape(message)
    );
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
}

async fn wait_for_callback(
    listener: TcpListener,
    expected_state: &str,
    timeout: Duration,
) -> Result<CallbackRequest> {
    tokio::time::timeout(timeout, async {
        loop {
            let (mut stream, _) = listener
                .accept()
                .await
                .map_err(|error| MailError::Auth(format!("loopback accept failed: {error}")))?;
            let request = match tokio::time::timeout(
                Duration::from_secs(10),
                read_request(&mut stream),
            )
            .await
            {
                Ok(Some(request)) => request,
                _ => continue,
            };
            let target = request
                .lines()
                .next()
                .and_then(|line| line.split(' ').nth(1))
                .unwrap_or("/")
                .to_string();
            let path = url::Url::parse(&target)
                .ok()
                .map(|url| url.path().to_string())
                .unwrap_or_else(|| target.split('?').next().unwrap_or(&target).to_string());
            if path != "/callback" {
                let _ = write_html(&mut stream, "404 Not Found", "Not found", "Not found").await;
                continue;
            }

            if let Some(error) = extract_query_param(&target, "error") {
                let _ = write_html(
                    &mut stream,
                    "400 Bad Request",
                    "Sign-in failed",
                    "The authorization request was denied.",
                )
                .await;
                let kind = if error.eq_ignore_ascii_case("access_denied") {
                    AuthErrorKind::ExpiredOrRevoked
                } else {
                    AuthErrorKind::Other
                };
                return Err(auth_error(kind, "OAuth authorization was denied"));
            }
            if extract_query_param(&target, "state").as_deref() != Some(expected_state) {
                let _ = write_html(
                    &mut stream,
                    "403 Forbidden",
                    "Sign-in rejected",
                    "The security state did not match.",
                )
                .await;
                continue;
            }
            let Some(code) = extract_query_param(&target, "code").filter(|code| !code.is_empty())
            else {
                let _ = write_html(
                    &mut stream,
                    "400 Bad Request",
                    "Sign-in failed",
                    "The callback did not contain an authorization code.",
                )
                .await;
                continue;
            };
            return Ok(CallbackRequest { code, stream });
        }
    })
    .await
    .map_err(|_| auth_error(AuthErrorKind::NetworkOrTransient, "OAuth login timed out"))?
}

async fn fetch_userinfo(
    endpoint: Option<&str>,
    tokens: &TokenResponse,
) -> Result<Option<serde_json::Value>> {
    let Some(endpoint) = endpoint else {
        return Ok(None);
    };
    let response = http_client(HTTP_TIMEOUT)
        .get(endpoint)
        .bearer_auth(&tokens.access_token)
        .send()
        .await
        .map_err(|_| auth_error(AuthErrorKind::NetworkOrTransient, "identity request failed"))?;
    if !response.status().is_success() {
        return Ok(None);
    }
    let value = response
        .json::<serde_json::Value>()
        .await
        .map_err(|_| auth_error(AuthErrorKind::Other, "invalid identity response"))?;
    Ok(Some(value))
}

async fn fetch_tokeninfo(
    endpoint: Option<&str>,
    tokens: &TokenResponse,
) -> Result<Option<serde_json::Value>> {
    let Some(endpoint) = endpoint else {
        return Ok(None);
    };
    let response = if let Some(id_token) = tokens.id_token.as_deref() {
        http_client(HTTP_TIMEOUT)
            .post(endpoint)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(format!("id_token={}", urlencoding(id_token)))
            .send()
            .await
    } else {
        http_client(HTTP_TIMEOUT)
            .get(endpoint)
            .bearer_auth(&tokens.access_token)
            .send()
            .await
    }
    .map_err(|_| auth_error(AuthErrorKind::NetworkOrTransient, "token inspection failed"))?;
    if !response.status().is_success() {
        return Ok(None);
    }
    let value = response
        .json::<serde_json::Value>()
        .await
        .map_err(|_| auth_error(AuthErrorKind::Other, "invalid token inspection response"))?;
    Ok(Some(value))
}

fn value_scopes(value: &serde_json::Value) -> Option<Vec<String>> {
    value
        .get("scope")
        .or_else(|| value.get("scp"))
        .and_then(|scope| match scope {
            serde_json::Value::String(scope) => Some(parse_scopes(scope)),
            serde_json::Value::Array(scopes) => Some(
                scopes
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .flat_map(|scope| scope.split_whitespace())
                    .map(str::to_string)
                    .collect(),
            ),
            _ => None,
        })
}

fn validate_scope(provider: &Provider, scopes: &[String]) -> Result<()> {
    if has_required_mail_scope(provider, &scopes.join(" ")) {
        Ok(())
    } else {
        Err(auth_error(
            AuthErrorKind::MissingMailScope,
            "The OAuth grant does not include the required mail scope; reconnect and approve mail access",
        ))
    }
}

async fn verify_token_scope(
    provider: &Provider,
    tokens: &TokenResponse,
    endpoints: &OAuthEndpoints,
    userinfo: Option<&serde_json::Value>,
    tokeninfo: Option<&serde_json::Value>,
) -> Result<Vec<String>> {
    if let Some(scope) = tokens.scope.as_deref() {
        let scopes = parse_scopes(scope);
        validate_scope(provider, &scopes)?;
        return Ok(scopes);
    }
    if let Some(scopes) = userinfo.and_then(value_scopes) {
        validate_scope(provider, &scopes)?;
        return Ok(scopes);
    }
    if let Some(scopes) = tokeninfo.and_then(value_scopes) {
        validate_scope(provider, &scopes)?;
        return Ok(scopes);
    }
    if *provider == Provider::Custom {
        return Ok(Vec::new());
    }
    let _ = endpoints;
    Err(auth_error(
        AuthErrorKind::MissingMailScope,
        "The OAuth grant does not include the required mail scope; reconnect and approve mail access",
    ))
}

fn jwt_payload(token: &str) -> Option<serde_json::Value> {
    let payload = token.split('.').nth(1)?;
    let decoded = URL_SAFE_NO_PAD
        .decode(payload)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(payload))
        .ok()?;
    serde_json::from_slice(&decoded).ok()
}

fn identity_email(value: &serde_json::Value) -> Option<String> {
    if value
        .get("email_verified")
        .and_then(serde_json::Value::as_bool)
        == Some(false)
    {
        return None;
    }
    value
        .get("email")
        .and_then(serde_json::Value::as_str)
        .filter(|email| !email.is_empty())
        .map(str::to_string)
}

fn identity_unverified(value: &serde_json::Value) -> bool {
    value
        .get("email_verified")
        .and_then(serde_json::Value::as_bool)
        == Some(false)
}

fn resolve_identity(
    requested_email: &str,
    userinfo: Option<&serde_json::Value>,
    tokeninfo: Option<&serde_json::Value>,
    id_token: Option<&str>,
    _endpoints: &OAuthEndpoints,
) -> Result<String> {
    if let Some(email) = userinfo.and_then(identity_email) {
        return Ok(email);
    }
    if let Some(email) = tokeninfo.and_then(identity_email) {
        return Ok(email);
    }
    let id_payload = id_token.and_then(jwt_payload);
    if let Some(email) = id_payload.as_ref().and_then(identity_email) {
        return Ok(email);
    }
    let unverified = userinfo.map(identity_unverified).unwrap_or(false)
        || tokeninfo.map(identity_unverified).unwrap_or(false)
        || id_payload
            .as_ref()
            .map(identity_unverified)
            .unwrap_or(false);
    if unverified {
        return Err(auth_error(
            AuthErrorKind::Other,
            "The OAuth provider returned an unverified email address",
        ));
    }
    if !requested_email.is_empty() {
        return Ok(requested_email.to_string());
    }
    Err(auth_error(
        AuthErrorKind::Other,
        "The OAuth provider did not return a verified email address",
    ))
}

fn merge_scopes(old: &[String], new: Vec<String>) -> Vec<String> {
    let mut merged = old.to_vec();
    for scope in new {
        if !merged.iter().any(|existing| existing == &scope) {
            merged.push(scope);
        }
    }
    merged
}

#[allow(clippy::too_many_arguments)]
async fn complete_login(
    state: &Arc<AppState>,
    provider: Provider,
    requested_email: String,
    client_id: String,
    code: String,
    code_verifier: String,
    endpoints: OAuthEndpoints,
    reconnect_account_id: Option<String>,
) -> Result<Account> {
    let client_secret = resolve_client_secret_for_state(state, &provider);
    let tokens = exchange_code_for_tokens_with_redirect(
        &endpoints.token_url,
        &client_id,
        &client_secret,
        &code,
        &code_verifier,
        &endpoints.redirect_uri,
    )
    .await?;

    let userinfo = fetch_userinfo(endpoints.userinfo_url.as_deref(), &tokens).await?;
    let needs_tokeninfo = tokens.scope.is_none()
        && (userinfo.as_ref().and_then(value_scopes).is_none())
        || (userinfo.as_ref().and_then(identity_email).is_none() && tokens.id_token.is_none());
    let tokeninfo = if needs_tokeninfo {
        fetch_tokeninfo(endpoints.tokeninfo_url.as_deref(), &tokens).await?
    } else {
        None
    };
    let scopes = verify_token_scope(
        &provider,
        &tokens,
        &endpoints,
        userinfo.as_ref(),
        tokeninfo.as_ref(),
    )
    .await?;
    let verified_email = resolve_identity(
        &requested_email,
        userinfo.as_ref(),
        tokeninfo.as_ref(),
        tokens.id_token.as_deref(),
        &endpoints,
    )?;

    let existing = if let Some(account_id) = reconnect_account_id.as_deref() {
        let existing = accounts::get(state, account_id)?;
        if !existing.email.eq_ignore_ascii_case(&verified_email) {
            return Err(auth_error(
                AuthErrorKind::Other,
                "The verified OAuth email does not match the account being reconnected",
            ));
        }
        Some(existing)
    } else {
        state
            .config
            .lock()
            .unwrap()
            .accounts
            .iter()
            .find(|account| {
                account.provider == provider && account.email.eq_ignore_ascii_case(&verified_email)
            })
            .cloned()
    };

    let old_refresh_token = existing
        .as_ref()
        .and_then(|account| account.refresh_token.clone());
    let refresh_token = tokens
        .refresh_token
        .clone()
        .filter(|token| !token.is_empty())
        .or(old_refresh_token)
        .ok_or_else(|| {
            auth_error(
                AuthErrorKind::ExpiredOrRevoked,
                "NeedsReconnect: no refresh token is available; reconnect the account",
            )
        })?;
    let now = chrono::Utc::now().timestamp();
    let expiry = now + tokens.expires_in.unwrap_or(3600).max(0);
    let mut account = if let Some(existing_account) = existing.clone() {
        let mut account = existing_account;
        account.email = verified_email.clone();
        account
    } else {
        let defaults = provider.defaults();
        Account {
            id: generate_account_id(),
            email: verified_email.clone(),
            display_name: verified_email.clone(),
            provider,
            imap_host: defaults.imap_host,
            imap_port: defaults.imap_port,
            smtp_host: defaults.smtp_host,
            smtp_port: defaults.smtp_port,
            auth: AuthKind::OAuth2,
            access_token: None,
            refresh_token: None,
            token_expiry: 0,
            password: None,
            signature: String::new(),
        }
    };
    account.auth = AuthKind::OAuth2;
    account.access_token = Some(tokens.access_token.clone());
    account.refresh_token = Some(refresh_token);
    account.token_expiry = expiry;

    let old_scopes = existing
        .as_ref()
        .map(|account| {
            state
                .config
                .lock()
                .unwrap()
                .auth_metadata(&account.id)
                .granted_scopes
        })
        .unwrap_or_default();
    let metadata = AccountAuthMetadata {
        granted_scopes: merge_scopes(&old_scopes, scopes),
        needs_reconnect: false,
    };
    if let Some(existing) = existing.as_ref() {
        accounts::update(state, account.clone())?;
        debug_assert_eq!(existing.id, account.id);
    } else {
        accounts::add(state, account.clone())?;
    }
    {
        let mut config = state.config.lock().unwrap();
        config.set_auth_metadata(account.id.clone(), metadata);
        config.save_to(&state.config_path)?;
    }
    Ok(account)
}

#[allow(clippy::too_many_arguments)]
pub async fn run_callback_server(
    state: Arc<AppState>,
    provider: Provider,
    email: String,
    client_id: String,
    code_verifier: String,
    expected_state: String,
    endpoints: OAuthEndpoints,
    listener: TcpListener,
    reconnect_account_id: Option<String>,
) -> Result<()> {
    let callback = wait_for_callback(listener, &expected_state, CALLBACK_TIMEOUT).await?;
    let mut stream = callback.stream;
    match complete_login(
        &state,
        provider,
        email,
        client_id,
        callback.code,
        code_verifier,
        endpoints,
        reconnect_account_id,
    )
    .await
    {
        Ok(account) => {
            write_html(
                &mut stream,
                "200 OK",
                "Sign-in complete",
                "You can close this window.",
            )
            .await;
            let _ = state.tx.send(UiEvent::AuthOk(account));
            Ok(())
        }
        Err(error) => {
            write_html(
                &mut stream,
                "400 Bad Request",
                "Sign-in failed",
                "Authentication could not be completed.",
            )
            .await;
            Err(error)
        }
    }
}

struct OAuthFlowHandle {
    cancel: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

static OAUTH_CONTROLLER: OnceLock<Mutex<Option<OAuthFlowHandle>>> = OnceLock::new();

fn oauth_controller() -> &'static Mutex<Option<OAuthFlowHandle>> {
    OAUTH_CONTROLLER.get_or_init(|| Mutex::new(None))
}

pub fn resolve_client_id(provider: &Provider) -> String {
    let env_key = match provider {
        Provider::Gmail => "CHIBI_MAIL_GMAIL_CLIENT_ID",
        Provider::Outlook => "CHIBI_MAIL_OUTLOOK_CLIENT_ID",
        Provider::Custom => "CHIBI_MAIL_CUSTOM_CLIENT_ID",
    };
    if let Ok(value) = std::env::var(env_key) {
        if !value.is_empty() {
            return value;
        }
    }
    provider.defaults().oauth_client_id.unwrap_or_default()
}

pub fn resolve_client_id_for_state(state: &AppState, provider: &Provider) -> String {
    if let Ok(config) = state.config.lock() {
        if let Some(id) = config.settings.oauth_client_id.clone() {
            if !id.is_empty() {
                return id;
            }
        }
    }
    resolve_client_id(provider)
}

pub fn resolve_client_secret(provider: &Provider) -> String {
    let env_key = match provider {
        Provider::Gmail => "CHIBI_MAIL_GMAIL_CLIENT_SECRET",
        Provider::Outlook => "CHIBI_MAIL_OUTLOOK_CLIENT_SECRET",
        Provider::Custom => return String::new(),
    };
    std::env::var(env_key).unwrap_or_default()
}

pub fn resolve_client_secret_for_state(state: &AppState, provider: &Provider) -> String {
    if let Ok(config) = state.config.lock() {
        if let Some(secret) = config.settings.oauth_client_secret.clone() {
            if !secret.is_empty() {
                return secret;
            }
        }
    }
    resolve_client_secret(provider)
}

pub async fn cancel_login() {
    let mut controller = oauth_controller().lock().await;
    if let Some(previous) = controller.take() {
        let _ = previous.cancel.send(());
        let _ = previous.task.await;
    }
}

pub async fn begin_login(
    state: Arc<AppState>,
    provider: Provider,
    email: String,
    client_id: String,
) -> Result<String> {
    begin_login_with_endpoints(
        state,
        provider,
        email,
        client_id,
        OAuthEndpoints::for_provider(&provider),
    )
    .await
}

pub async fn begin_login_with_endpoints(
    state: Arc<AppState>,
    provider: Provider,
    email: String,
    client_id: String,
    endpoints: OAuthEndpoints,
) -> Result<String> {
    if !provider.defaults().supports_oauth {
        return Err(MailError::Auth(format!(
            "{} does not support OAuth2",
            provider.label()
        )));
    }
    validate_client_id(&client_id)?;
    let csrf_state = random_url_safe(32);
    let code_verifier = generate_code_verifier();
    let code_challenge = compute_code_challenge(&code_verifier);
    let auth_url = build_auth_url_with_endpoints(
        &endpoints,
        &provider,
        &client_id,
        &code_challenge,
        &csrf_state,
        &email,
    );
    if auth_url.is_empty() {
        return Err(auth_error(
            AuthErrorKind::MissingClientConfig,
            "OAuth authorization endpoint is not configured",
        ));
    }
    let reconnect_account_id = if email.is_empty() {
        None
    } else {
        state
            .config
            .lock()
            .unwrap()
            .accounts
            .iter()
            .find(|account| {
                account.provider == provider && account.email.eq_ignore_ascii_case(&email)
            })
            .map(|account| account.id.clone())
    };

    let mut controller = oauth_controller().lock().await;
    if let Some(previous) = controller.take() {
        let _ = previous.cancel.send(());
        let _ = previous.task.await;
    }
    let listener = TcpListener::bind(("127.0.0.1", REDIRECT_PORT))
        .await
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AddrInUse {
                auth_error(
                    AuthErrorKind::NetworkOrTransient,
                    format!("cannot bind loopback port {REDIRECT_PORT}: address already in use"),
                )
            } else {
                auth_error(
                    AuthErrorKind::NetworkOrTransient,
                    format!("cannot bind loopback port {REDIRECT_PORT}: {error}"),
                )
            }
        })?;
    let (cancel, cancel_receiver) = oneshot::channel();
    let task_state = state.clone();
    let task_provider = provider;
    let task_email = email.clone();
    let task_client_id = client_id.clone();
    let task_endpoints = endpoints.clone();
    let task_reconnect = reconnect_account_id.clone();
    let task = tokio::spawn(async move {
        let mut cancel_receiver = cancel_receiver;
        tokio::select! {
            _ = &mut cancel_receiver => {}
            result = run_callback_server(
                task_state.clone(),
                task_provider,
                task_email,
                task_client_id,
                code_verifier,
                csrf_state,
                task_endpoints,
                listener,
                task_reconnect,
            ) => {
                if let Err(error) = result {
                    let _ = task_state.tx.send(UiEvent::AuthErr(error.to_string()));
                }
            }
        }
    });
    *controller = Some(OAuthFlowHandle { cancel, task });
    Ok(auth_url)
}

fn mark_reconnect(state: &AppState, account_id: &str) {
    if let Ok(mut config) = state.config.lock() {
        let mut metadata = config.auth_metadata(account_id);
        metadata.needs_reconnect = true;
        config.set_auth_metadata(account_id.to_string(), metadata);
        let _ = config.save_to(&state.config_path);
    }
}

fn ensure_account_can_authenticate(state: &AppState, account: &Account) -> Result<()> {
    let config = state.config.lock().unwrap();
    let has_metadata = config.has_auth_metadata(&account.id);
    let metadata = config.auth_metadata(&account.id);
    drop(config);
    let scopes_missing = has_metadata
        && !metadata.granted_scopes.is_empty()
        && !has_required_mail_scope(&account.provider, &metadata.granted_scopes.join(" "));
    let scopes_empty_without_reconnect =
        has_metadata && metadata.granted_scopes.is_empty() && !metadata.needs_reconnect;
    if account.provider != Provider::Custom && (scopes_missing || scopes_empty_without_reconnect) {
        return Err(auth_error(
            AuthErrorKind::MissingMailScope,
            "NeedsReconnect: the saved OAuth grant is missing mail access",
        ));
    }
    if metadata.needs_reconnect {
        return Err(auth_error(
            AuthErrorKind::ExpiredOrRevoked,
            "NeedsReconnect: reconnect this account",
        ));
    }
    Ok(())
}

pub async fn valid_token(state: &AppState, account: &Account) -> Result<String> {
    valid_token_with_endpoints(
        state,
        account,
        &OAuthEndpoints::for_provider(&account.provider),
    )
    .await
}

pub async fn valid_token_with_endpoints(
    state: &AppState,
    account: &Account,
    endpoints: &OAuthEndpoints,
) -> Result<String> {
    match account.auth {
        AuthKind::Password => account
            .password
            .clone()
            .ok_or_else(|| MailError::Auth("no password stored".to_string())),
        AuthKind::OAuth2 => {
            ensure_account_can_authenticate(state, account)?;
            let now = chrono::Utc::now().timestamp();
            if account.token_expiry > now + 60 {
                if let Some(token) = account.access_token.clone() {
                    return Ok(token);
                }
            }
            refresh_access_token_with_endpoints(state, account, endpoints).await
        }
    }
}

pub async fn refresh_access_token(state: &AppState, account: &Account) -> Result<String> {
    refresh_access_token_with_endpoints(
        state,
        account,
        &OAuthEndpoints::for_provider(&account.provider),
    )
    .await
}

pub async fn refresh_access_token_with_endpoints(
    state: &AppState,
    account: &Account,
    endpoints: &OAuthEndpoints,
) -> Result<String> {
    refresh_access_token_inner(state, account, endpoints, false).await
}

pub async fn force_refresh_and_get_token(state: &AppState, account: &Account) -> Result<String> {
    force_refresh_and_get_token_with_endpoints(
        state,
        account,
        &OAuthEndpoints::for_provider(&account.provider),
    )
    .await
}

pub async fn force_refresh_and_get_token_with_endpoints(
    state: &AppState,
    account: &Account,
    endpoints: &OAuthEndpoints,
) -> Result<String> {
    refresh_access_token_inner(state, account, endpoints, true).await
}

async fn refresh_access_token_inner(
    state: &AppState,
    account: &Account,
    endpoints: &OAuthEndpoints,
    force: bool,
) -> Result<String> {
    ensure_account_can_authenticate(state, account)?;
    let lock = state.refresh_lock(&account.id).await;
    let _guard = lock.lock().await;
    let latest = accounts::get(state, &account.id)?;
    ensure_account_can_authenticate(state, &latest)?;
    let now = chrono::Utc::now().timestamp();
    if !force && latest.access_token != account.access_token && latest.token_expiry > now + 60 {
        if let Some(token) = latest.access_token.clone() {
            return Ok(token);
        }
    }
    let refresh_token = latest
        .refresh_token
        .clone()
        .filter(|token| !token.is_empty())
        .ok_or_else(|| {
            auth_error(
                AuthErrorKind::ExpiredOrRevoked,
                "NeedsReconnect: no refresh token is available",
            )
        })?;
    let client_id = resolve_client_id_for_state(state, &latest.provider);
    let client_secret = resolve_client_secret_for_state(state, &latest.provider);
    validate_client_id(&client_id)?;
    let tokens = match refresh_token_request(
        &endpoints.token_url,
        &client_id,
        &client_secret,
        &refresh_token,
    )
    .await
    {
        Ok(tokens) => tokens,
        Err(error) => {
            let kind = classify_auth_error(&error.to_string());
            if matches!(
                kind,
                AuthErrorKind::ExpiredOrRevoked | AuthErrorKind::MissingMailScope
            ) {
                mark_reconnect(state, &latest.id);
            }
            return Err(error);
        }
    };
    let scopes = match refresh_scopes(state, &latest, &tokens, endpoints).await {
        Ok(scopes) => scopes,
        Err(error) => {
            mark_reconnect(state, &latest.id);
            return Err(error);
        }
    };
    let new_refresh_token = tokens
        .refresh_token
        .clone()
        .filter(|token| !token.is_empty())
        .or_else(|| {
            latest
                .refresh_token
                .clone()
                .filter(|token| !token.is_empty())
        })
        .ok_or_else(|| {
            auth_error(
                AuthErrorKind::ExpiredOrRevoked,
                "NeedsReconnect: no refresh token is available",
            )
        })?;
    let mut updated = latest.clone();
    updated.access_token = Some(tokens.access_token.clone());
    updated.refresh_token = Some(new_refresh_token);
    updated.token_expiry =
        chrono::Utc::now().timestamp() + tokens.expires_in.unwrap_or(3600).max(0);
    accounts::update(state, updated)?;
    {
        let mut config = state.config.lock().unwrap();
        config.set_auth_metadata(
            latest.id.clone(),
            AccountAuthMetadata {
                granted_scopes: scopes,
                needs_reconnect: false,
            },
        );
        config.save_to(&state.config_path)?;
    }
    Ok(tokens.access_token)
}

async fn refresh_scopes(
    state: &AppState,
    account: &Account,
    tokens: &TokenResponse,
    endpoints: &OAuthEndpoints,
) -> Result<Vec<String>> {
    if let Some(scope) = tokens.scope.as_deref() {
        let scopes = parse_scopes(scope);
        validate_scope(&account.provider, &scopes)?;
        return Ok(scopes);
    }
    let old_scopes = state
        .config
        .lock()
        .unwrap()
        .auth_metadata(&account.id)
        .granted_scopes;
    if !old_scopes.is_empty() && has_required_mail_scope(&account.provider, &old_scopes.join(" ")) {
        return Ok(old_scopes);
    }
    let userinfo = fetch_userinfo(endpoints.userinfo_url.as_deref(), tokens).await?;
    let tokeninfo = fetch_tokeninfo(endpoints.tokeninfo_url.as_deref(), tokens).await?;
    verify_token_scope(
        &account.provider,
        tokens,
        endpoints,
        userinfo.as_ref(),
        tokeninfo.as_ref(),
    )
    .await
}

// __TESTS__
