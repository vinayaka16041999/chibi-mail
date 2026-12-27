use std::sync::Arc;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::Rng;
use sha2::{Digest, Sha256};

use crate::error::{MailError, Result};
use crate::mail::accounts;
use crate::state::{AppState, UiEvent};
use crate::types::{Account, AuthKind, Provider};

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

const REDIRECT_PORT: u16 = 7891;
const REDIRECT_URI: &str = "http://localhost:7891/callback";

// ---------------------------------------------------------------------------
// PKCE helpers
// ---------------------------------------------------------------------------

/// Generate a random 64-character URL-safe code verifier (within the 43-128 spec).
fn generate_code_verifier() -> String {
    const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
    let mut rng = rand::thread_rng();
    (0..64)
        .map(|_| {
            let idx = rng.gen_range(0..CHARSET.len());
            CHARSET[idx] as char
        })
        .collect()
}

/// Compute the S256 code challenge from a verifier.
fn compute_code_challenge(verifier: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(verifier.as_bytes());
    let digest = hasher.finalize();
    URL_SAFE_NO_PAD.encode(digest)
}

// ---------------------------------------------------------------------------
// Provider-specific URL / scope configuration
// ---------------------------------------------------------------------------

struct ProviderOAuth {
    auth_url: &'static str,
    token_url: &'static str,
    scope: &'static str,
}

fn provider_oauth_config(provider: &Provider) -> ProviderOAuth {
    match provider {
        Provider::Gmail => ProviderOAuth {
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth",
            token_url: "https://oauth2.googleapis.com/token",
            scope: "openid email https://mail.google.com/",
        },
        Provider::Outlook => ProviderOAuth {
            auth_url: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            token_url: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            scope: "openid email offline_access https://outlook.office.com/Mail.ReadWrite https://outlook.office.com/SMTP.Send",
        },
        Provider::Custom => ProviderOAuth {
            auth_url: "",
            token_url: "",
            scope: "",
        },
    }
}

// ---------------------------------------------------------------------------
// Authorization URL builder
// ---------------------------------------------------------------------------

fn build_auth_url(provider: &Provider, client_id: &str, code_challenge: &str) -> String {
    let cfg = provider_oauth_config(provider);
    let mut url = url::Url::parse(cfg.auth_url).expect("valid auth url");
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("client_id", client_id);
        pairs.append_pair("response_type", "code");
        pairs.append_pair("redirect_uri", REDIRECT_URI);
        pairs.append_pair("scope", cfg.scope);
        pairs.append_pair("code_challenge_method", "S256");
        pairs.append_pair("code_challenge", code_challenge);
    }
    url.into()
}

// ---------------------------------------------------------------------------
// Random account ID
// ---------------------------------------------------------------------------

fn generate_account_id() -> String {
    let mut rng = rand::thread_rng();
    (0..16)
        .map(|_| format!("{:02x}", rng.gen::<u8>()))
        .collect()
}

// ---------------------------------------------------------------------------
// Token exchange (shared between begin_login callback and refresh)
// ---------------------------------------------------------------------------

async fn exchange_code_for_tokens(
    token_url: &str,
    client_id: &str,
    client_secret: &str,
    code: &str,
    code_verifier: &str,
) -> Result<TokenResponse> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());
    let resp = client
        .post(token_url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body({
            let mut body = format!(
                "grant_type=authorization_code&code={}&client_id={}&redirect_uri={}&code_verifier={}",
                urlencoding(code),
                urlencoding(client_id),
                urlencoding(REDIRECT_URI),
                urlencoding(code_verifier),
            );
            if !client_secret.is_empty() {
                body.push_str("&client_secret=");
                body.push_str(&urlencoding(client_secret));
            }
            body
        })
        .send()
        .await
        .map_err(|e| MailError::Auth(format!("token exchange request failed: {e}")))?;

    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| MailError::Auth(format!("token exchange read failed: {e}")))?;

    if !status.is_success() {
        return Err(MailError::Auth(format!(
            "token endpoint returned {status}: {body}"
        )));
    }

    serde_json::from_str::<TokenResponse>(&body)
        .map_err(|e| MailError::Auth(format!("token response parse failed: {e}")))
}

async fn refresh_token_request(
    token_url: &str,
    client_id: &str,
    client_secret: &str,
    refresh_token: &str,
) -> Result<TokenResponse> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());
    let mut body = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}",
        urlencoding(refresh_token),
        urlencoding(client_id),
    );
    if !client_secret.is_empty() {
        body.push_str("&client_secret=");
        body.push_str(&urlencoding(client_secret));
    }
    let resp = client
        .post(token_url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|e| MailError::Auth(format!("refresh request failed: {e}")))?;

    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| MailError::Auth(format!("refresh read failed: {e}")))?;

    if !status.is_success() {
        return Err(MailError::Auth(format!(
            "refresh endpoint returned {status}: {body}"
        )));
    }

    serde_json::from_str::<TokenResponse>(&body)
        .map_err(|e| MailError::Auth(format!("refresh response parse failed: {e}")))
}

#[derive(serde::Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
}

// ---------------------------------------------------------------------------
// Minimal URL-encoding for form bodies (no external crate needed)
// ---------------------------------------------------------------------------

fn urlencoding(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{:02X}", byte));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Loopback HTTP server (manual, no framework)
// ---------------------------------------------------------------------------

/// Wait for one HTTP GET on the loopback port, extract the `code` query param,
/// respond with a success HTML page, then exchange the code for tokens.
async fn run_callback_server(
    state: Arc<AppState>,
    provider: Provider,
    email: String,
    client_id: String,
    code_verifier: String,
) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(format!("127.0.0.1:{REDIRECT_PORT}"))
        .await
        .map_err(|e| MailError::Auth(format!("cannot bind loopback port {REDIRECT_PORT}: {e}")))?;

    // Wait for the OAuth redirect (with a 5-minute timeout).
    let (mut stream, _peer) =
        tokio::time::timeout(std::time::Duration::from_secs(300), listener.accept())
            .await
            .map_err(|_| MailError::Auth("OAuth login timed out (5 minutes)".to_string()))?
            .map_err(|e| MailError::Auth(format!("loopback accept failed: {e}")))?;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // Read the HTTP request (up to 8KB is plenty for a redirect).
    let mut buf = vec![0u8; 8192];
    let n = stream
        .read(&mut buf)
        .await
        .map_err(|e| MailError::Auth(format!("loopback read failed: {e}")))?;
    let request = String::from_utf8_lossy(&buf[..n]).to_string();

    // Parse the first line: GET /callback?code=...&state=... HTTP/1.1
    let first_line = request.lines().next().unwrap_or("");
    let path = first_line.split(' ').nth(1).unwrap_or("/");

    // Extract the `code` query parameter.
    let code = extract_query_param(path, "code")
        .ok_or_else(|| MailError::Auth(format!("no code parameter in callback: {path}")))?;
    eprintln!("[chibi-mail] callback received; code extracted");

    // Send a success response to the browser.
    let html = "<!DOCTYPE html><html><head><title>Chibi Mail</title></head>\
<body><h1>Sign-in complete</h1><p>You can close this window.</p></body></html>";
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        html.len(),
        html
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;

    // Exchange the authorization code for tokens.
    let cfg = provider_oauth_config(&provider);
    let client_secret = resolve_client_secret_for_state(&state, &provider);
    eprintln!("[chibi-mail] exchanging code for tokens…");
    let tokens = exchange_code_for_tokens(
        cfg.token_url,
        &client_id,
        &client_secret,
        &code,
        &code_verifier,
    )
    .await?;
    eprintln!("[chibi-mail] token exchange ok");

    // Build the account.
    let defaults = provider.defaults();
    let now = chrono::Utc::now().timestamp();
    let expiry = now + tokens.expires_in.unwrap_or(3600);

    let account = Account {
        id: generate_account_id(),
        email: email.clone(),
        display_name: email.clone(),
        provider,
        imap_host: defaults.imap_host,
        imap_port: defaults.imap_port,
        smtp_host: defaults.smtp_host,
        smtp_port: defaults.smtp_port,
        auth: AuthKind::OAuth2,
        access_token: Some(tokens.access_token),
        refresh_token: tokens.refresh_token,
        token_expiry: expiry,
        password: None,
        signature: String::new(),
    };

    // Persist.
    accounts::add(&state, account.clone())?;

    // Notify the UI.
    let _ = state.tx.send(UiEvent::AuthOk(account));

    Ok(())
}

/// Extract a query parameter value from a URL path (e.g. "/callback?code=xyz&...").
fn extract_query_param(path: &str, key: &str) -> Option<String> {
    let query = path.split('?').nth(1)?;
    for pair in query.split('&') {
        let mut parts = pair.splitn(2, '=');
        if let (Some(k), Some(v)) = (parts.next(), parts.next()) {
            if k == key {
                // Percent-decode (minimal: just handle + and %XX).
                return Some(percent_decode(v));
            }
        }
    }
    None
}

fn percent_decode(input: &str) -> String {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = &bytes[i + 1..i + 3];
                if let Some(val) = std::str::from_utf8(hex)
                    .ok()
                    .and_then(|s| u8::from_str_radix(s, 16).ok())
                {
                    out.push(val);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            _ => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Resolve the OAuth2 client id for a provider.
///
/// Real Gmail/Outlook desktop apps need a client id from the user's own Google
/// Cloud / Azure AD project. Read it from the environment so users can supply
/// real credentials without recompiling; fall back to the built-in default.
pub fn resolve_client_id(provider: &Provider) -> String {
    let env_key = match provider {
        Provider::Gmail => "CHIBI_MAIL_GMAIL_CLIENT_ID",
        Provider::Outlook => "CHIBI_MAIL_OUTLOOK_CLIENT_ID",
        Provider::Custom => "CHIBI_MAIL_CUSTOM_CLIENT_ID",
    };
    if let Ok(v) = std::env::var(env_key) {
        if !v.is_empty() {
            return v;
        }
    }
    provider
        .defaults()
        .oauth_client_id
        .unwrap_or_else(|| String::from(""))
}

pub fn resolve_client_id_for_state(state: &AppState, provider: &Provider) -> String {
    if let Ok(cfg) = state.config.lock() {
        if let Some(id) = cfg.settings.oauth_client_id.clone() {
            if !id.is_empty() {
                return id;
            }
        }
    }
    resolve_client_id(provider)
}

/// The client secret the token endpoint requires for this client. Desktop
/// clients still need it at the token endpoint. Env first, then config.
pub fn resolve_client_secret(provider: &Provider) -> String {
    let env_key = match provider {
        Provider::Gmail => "CHIBI_MAIL_GMAIL_CLIENT_SECRET",
        Provider::Outlook => "CHIBI_MAIL_OUTLOOK_CLIENT_SECRET",
        Provider::Custom => return String::new(),
    };
    if let Ok(v) = std::env::var(env_key) {
        if !v.is_empty() {
            return v;
        }
    }
    String::new()
}

pub fn resolve_client_secret_for_state(state: &AppState, provider: &Provider) -> String {
    if let Ok(cfg) = state.config.lock() {
        if let Some(secret) = cfg.settings.oauth_client_secret.clone() {
            if !secret.is_empty() {
                return secret;
            }
        }
    }
    resolve_client_secret(provider)
}

/// Start the OAuth2 PKCE login for a provider.
///
/// Builds the authorization URL, opens the system browser, and spawns a
/// loopback HTTP server that catches the redirect, exchanges the code for
/// tokens, stores the account, and sends `UiEvent::AuthOk` / `AuthErr`.
///
/// Returns the authorization URL so the UI can show it as a fallback link.
pub async fn begin_login(
    state: Arc<AppState>,
    provider: Provider,
    email: String,
    client_id: String,
) -> Result<String> {
    if !provider.defaults().supports_oauth {
        return Err(MailError::Auth(format!(
            "{} does not support OAuth2",
            provider.label()
        )));
    }

    let code_verifier = generate_code_verifier();
    let code_challenge = compute_code_challenge(&code_verifier);
    let auth_url = build_auth_url(&provider, &client_id, &code_challenge);

    // Spawn the loopback callback server in the background.
    let bg_state = state.clone();
    let bg_provider = provider;
    let bg_email = email;
    let bg_client_id = client_id;
    let bg_verifier = code_verifier;

    state.spawn(async move {
        match run_callback_server(
            bg_state.clone(),
            bg_provider,
            bg_email,
            bg_client_id,
            bg_verifier,
        )
        .await
        {
            Ok(()) => {
                // AuthOk already sent inside run_callback_server.
            }
            Err(e) => {
                let _ = bg_state.tx.send(UiEvent::AuthErr(e.to_string()));
            }
        }
    });

    Ok(auth_url)
}

/// Return a valid access token for an OAuth2 account, refreshing if needed.
/// For `AuthKind::Password` accounts this returns the stored password.
pub async fn valid_token(state: &AppState, account: &Account) -> Result<String> {
    match &account.auth {
        AuthKind::OAuth2 => {
            let now = chrono::Utc::now().timestamp();
            // 60-second buffer before actual expiry.
            if account.token_expiry > now + 60 {
                account
                    .access_token
                    .clone()
                    .ok_or_else(|| MailError::Auth("no access token stored".into()))
            } else {
                refresh_access_token(state, account).await
            }
        }
        AuthKind::Password => account
            .password
            .clone()
            .ok_or_else(|| MailError::Auth("no password stored".into())),
    }
}

/// Exchange a refresh token for a new access token and persist it.
pub async fn refresh_access_token(state: &AppState, account: &Account) -> Result<String> {
    let refresh_tok = account
        .refresh_token
        .as_deref()
        .ok_or_else(|| MailError::Auth("no refresh token available".to_string()))?;

    let client_id = resolve_client_id_for_state(state, &account.provider);
    let client_secret = resolve_client_secret_for_state(state, &account.provider);

    let cfg = provider_oauth_config(&account.provider);
    let tokens =
        match refresh_token_request(cfg.token_url, &client_id, &client_secret, refresh_tok).await {
            Ok(t) => t,
            Err(e) => {
                eprintln!("[chibi-mail] refresh failed: {e}");
                return Err(e);
            }
        };

    // Update the account with new tokens.
    let now = chrono::Utc::now().timestamp();
    let expiry = now + tokens.expires_in.unwrap_or(3600);

    let mut updated = account.clone();
    updated.access_token = Some(tokens.access_token.clone());
    if let Some(new_refresh) = tokens.refresh_token {
        updated.refresh_token = Some(new_refresh);
    }
    updated.token_expiry = expiry;

    accounts::update(state, updated)?;

    Ok(tokens.access_token)
}

#[cfg(test)]
mod tests {
    use super::refresh_token_request;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn refresh_request_sends_client_secret_and_parses_response() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buffer = [0u8; 2048];
            loop {
                let count = stream.read(&mut buffer).await.unwrap();
                if count == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..count]);
                if let Some(header_end) =
                    request.windows(4).position(|window| window == b"\r\n\r\n")
                {
                    let headers = String::from_utf8_lossy(&request[..header_end]);
                    let content_length = headers
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            if name.eq_ignore_ascii_case("content-length") {
                                value.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    if request.len() >= header_end + 4 + content_length {
                        break;
                    }
                }
            }
            let request = String::from_utf8_lossy(&request);
            assert!(request.starts_with("POST /token HTTP/1.1"));
            assert!(request.contains("grant_type=refresh_token"));
            assert!(request.contains("refresh_token=refresh%2Ftoken"));
            assert!(request.contains("client_id=client%20id"));
            assert!(request.contains("client_secret=not-a-real-secret"));

            let body = r#"{"access_token":"new-access-token","refresh_token":"new-refresh-token","expires_in":3600}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(), body
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        });

        let tokens = refresh_token_request(
            &format!("http://{address}/token"),
            "client id",
            "not-a-real-secret",
            "refresh/token",
        )
        .await
        .unwrap();
        assert_eq!(tokens.access_token, "new-access-token");
        assert_eq!(tokens.refresh_token.as_deref(), Some("new-refresh-token"));
        server.await.unwrap();
    }
}
