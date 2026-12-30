use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chibi_mail::mail::{accounts, auth};
use chibi_mail::state::{AppState, UiEvent};
use chibi_mail::types::{Account, AuthKind, Provider};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

struct TestState {
    state: Option<Arc<AppState>>,
    _receiver: Option<std::sync::mpsc::Receiver<UiEvent>>,
    root: PathBuf,
}

impl TestState {
    fn new(name: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "chibi-mail-m1-{name}-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let (state, receiver) =
            AppState::bootstrap_live(root.join("config.json"), root.join("chibi-mail.db")).unwrap();
        Self {
            state: Some(state),
            _receiver: Some(receiver),
            root,
        }
    }

    fn state(&self) -> Arc<AppState> {
        self.state.as_ref().unwrap().clone()
    }
}

impl Drop for TestState {
    fn drop(&mut self) {
        self.state.take();
        self._receiver.take();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn test_account() -> Account {
    Account {
        id: "account-1".to_string(),
        email: "user@example.test".to_string(),
        display_name: "Keep Me".to_string(),
        provider: Provider::Gmail,
        imap_host: "imap.custom.test".to_string(),
        imap_port: 1993,
        smtp_host: "smtp.custom.test".to_string(),
        smtp_port: 2465,
        auth: AuthKind::OAuth2,
        access_token: Some("old-access".to_string()),
        refresh_token: Some("old-refresh".to_string()),
        token_expiry: 0,
        password: None,
        signature: "signature".to_string(),
    }
}

fn endpoints(token_url: String) -> auth::OAuthEndpoints {
    auth::OAuthEndpoints {
        auth_url: "http://127.0.0.1/auth".to_string(),
        token_url,
        userinfo_url: None,
        tokeninfo_url: None,
        redirect_uri: auth::REDIRECT_URI.to_string(),
    }
}

async fn read_http(stream: &mut TcpStream) -> String {
    let mut request = Vec::new();
    let mut buffer = [0_u8; 2048];
    loop {
        let count = stream.read(&mut buffer).await.unwrap();
        if count == 0 {
            break;
        }
        request.extend_from_slice(&buffer[..count]);
        if let Some(header_end) = request.windows(4).position(|window| window == b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&request[..header_end]);
            let content_length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            if request.len() >= header_end + 4 + content_length {
                break;
            }
        }
    }
    String::from_utf8_lossy(&request).into_owned()
}

async fn write_response(stream: &mut TcpStream, status: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes()).await.unwrap();
    stream.shutdown().await.unwrap();
}

async fn request(address: std::net::SocketAddr, target: &str) -> String {
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream
        .write_all(
            format!("GET {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await
        .unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).await.unwrap();
    String::from_utf8_lossy(&response).into_owned()
}

#[test]
fn placeholder_client_ids_are_rejected_before_listener_setup() {
    let test = TestState::new("placeholder");
    let state = test.state();
    for client_id in [
        "",
        "000000000000-placeholdergmail.apps.googleusercontent.com",
        "000000000000-placeholdermicrosoft",
    ] {
        let error = state
            .runtime
            .block_on(auth::begin_login(
                state.clone(),
                Provider::Gmail,
                "user@example.test".to_string(),
                client_id.to_string(),
            ))
            .unwrap_err()
            .to_string();
        assert!(error.contains("MissingClientConfig"), "{error}");
    }
}

#[test]
fn authorization_url_contains_offline_consent_csrf_and_login_hint() {
    let url = auth::build_auth_url_with_state(
        &Provider::Gmail,
        "client-id",
        "challenge",
        "random-state",
        "user@example.test",
    );
    let url = url::Url::parse(&url).unwrap();
    let parameters: HashMap<String, String> = url.query_pairs().into_owned().collect();
    assert_eq!(
        parameters.get("access_type").map(String::as_str),
        Some("offline")
    );
    assert_eq!(
        parameters.get("prompt").map(String::as_str),
        Some("consent")
    );
    assert_eq!(
        parameters.get("state").map(String::as_str),
        Some("random-state")
    );
    assert_eq!(
        parameters.get("login_hint").map(String::as_str),
        Some("user@example.test")
    );
    assert!(parameters["scope"].contains("https://mail.google.com/"));
}

#[test]
fn callback_paths_and_csrf_errors_do_not_kill_the_listener() {
    let test = TestState::new("callback");
    let state = test.state();
    let listener = state
        .runtime
        .block_on(TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let address = listener.local_addr().unwrap();
    let server_state = test.state();
    let server = state.runtime.spawn(async move {
        auth::run_callback_server(
            server_state,
            Provider::Gmail,
            "user@example.test".to_string(),
            "client".to_string(),
            "verifier".to_string(),
            "expected-state".to_string(),
            endpoints("http://127.0.0.1:1/token".to_string()),
            listener,
            None,
        )
        .await
    });
    let responses = state.runtime.block_on(async {
        let mut responses = Vec::new();
        for target in [
            "/favicon.ico",
            "/other",
            "/callback?code=bad&state=wrong",
            "/callback?error=access_denied",
        ] {
            responses.push(request(address, target).await);
        }
        responses
    });
    assert!(responses[0].starts_with("HTTP/1.1 404"));
    assert!(responses[1].starts_with("HTTP/1.1 404"));
    assert!(responses[2].starts_with("HTTP/1.1 403"));
    assert!(responses[3].starts_with("HTTP/1.1 400"));
    let error = state
        .runtime
        .block_on(async { tokio::time::timeout(Duration::from_secs(5), server).await })
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        auth::classify_auth_error(&error.to_string()),
        auth::AuthFailureKind::ExpiredOrRevoked
    );
}

#[test]
fn missing_gmail_scope_is_not_saved() {
    let test = TestState::new("scope");
    let state = test.state();
    let token_listener = state
        .runtime
        .block_on(TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let token_address = token_listener.local_addr().unwrap();
    let token_server = state.runtime.spawn(async move {
        let (mut stream, _) = token_listener.accept().await.unwrap();
        let _ = read_http(&mut stream).await;
        write_response(
            &mut stream,
            "200 OK",
            r#"{"access_token":"new-access","refresh_token":"new-refresh","scope":"openid email","expires_in":3600}"#,
        )
        .await;
    });
    let listener = state
        .runtime
        .block_on(TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let address = listener.local_addr().unwrap();
    let server_state = test.state();
    let server = state.runtime.spawn(async move {
        auth::run_callback_server(
            server_state,
            Provider::Gmail,
            "user@example.test".to_string(),
            "client".to_string(),
            "verifier".to_string(),
            "expected-state".to_string(),
            endpoints(format!("http://{token_address}/token")),
            listener,
            None,
        )
        .await
    });
    let response = state
        .runtime
        .block_on(request(address, "/callback?code=code&state=expected-state"));
    assert!(response.starts_with("HTTP/1.1 400"));
    let error = state
        .runtime
        .block_on(async { tokio::time::timeout(Duration::from_secs(5), server).await })
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        auth::classify_auth_error(&error.to_string()),
        auth::AuthFailureKind::MissingMailScope
    );
    state.runtime.block_on(token_server).unwrap();
    assert!(state.config.lock().unwrap().accounts.is_empty());
}

#[test]
fn reconnect_preserves_profile_and_refresh_token() {
    let test = TestState::new("reconnect");
    let state = test.state();
    accounts::add(&state, test_account()).unwrap();
    let token_listener = state
        .runtime
        .block_on(TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let token_address = token_listener.local_addr().unwrap();
    let userinfo_listener = state
        .runtime
        .block_on(TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let userinfo_address = userinfo_listener.local_addr().unwrap();
    let token_server = state.runtime.spawn(async move {
        let (mut stream, _) = token_listener.accept().await.unwrap();
        let _ = read_http(&mut stream).await;
        write_response(
            &mut stream,
            "200 OK",
            r#"{"access_token":"new-access","scope":"openid email https://mail.google.com/","expires_in":3600}"#,
        )
        .await;
    });
    let userinfo_server = state.runtime.spawn(async move {
        let (mut stream, _) = userinfo_listener.accept().await.unwrap();
        let _ = read_http(&mut stream).await;
        write_response(
            &mut stream,
            "200 OK",
            r#"{"email":"user@example.test","email_verified":true}"#,
        )
        .await;
    });
    let listener = state
        .runtime
        .block_on(TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let address = listener.local_addr().unwrap();
    let server_state = test.state();
    let mut endpoints = endpoints(format!("http://{token_address}/token"));
    endpoints.userinfo_url = Some(format!("http://{userinfo_address}/userinfo"));
    let server = state.runtime.spawn(async move {
        auth::run_callback_server(
            server_state,
            Provider::Gmail,
            "user@example.test".to_string(),
            "client".to_string(),
            "verifier".to_string(),
            "expected-state".to_string(),
            endpoints,
            listener,
            Some("account-1".to_string()),
        )
        .await
    });
    let response = state
        .runtime
        .block_on(request(address, "/callback?code=code&state=expected-state"));
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    state.runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        token_server.await.unwrap();
        userinfo_server.await.unwrap();
    });
    let saved = accounts::get(&state, "account-1").unwrap();
    assert_eq!(saved.id, "account-1");
    assert_eq!(saved.display_name, "Keep Me");
    assert_eq!(saved.signature, "signature");
    assert_eq!(saved.imap_host, "imap.custom.test");
    assert_eq!(saved.imap_port, 1993);
    assert_eq!(saved.smtp_host, "smtp.custom.test");
    assert_eq!(saved.smtp_port, 2465);
    assert_eq!(saved.refresh_token.as_deref(), Some("old-refresh"));
    assert_eq!(saved.access_token.as_deref(), Some("new-access"));
}

#[test]
fn concurrent_refreshes_use_one_token_request_and_keep_refresh_token() {
    let test = TestState::new("refresh");
    let state = test.state();
    accounts::add(&state, test_account()).unwrap();
    state.config.lock().unwrap().settings.oauth_client_id =
        Some("real-test-client-id.apps.googleusercontent.com".to_string());
    let token_listener = state
        .runtime
        .block_on(TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let token_address = token_listener.local_addr().unwrap();
    let requests = Arc::new(AtomicUsize::new(0));
    let server_requests = requests.clone();
    let token_server = state.runtime.spawn(async move {
        let (mut stream, _) = token_listener.accept().await.unwrap();
        server_requests.fetch_add(1, Ordering::SeqCst);
        let _ = read_http(&mut stream).await;
        write_response(
            &mut stream,
            "200 OK",
            r#"{"access_token":"new-access","scope":"https://mail.google.com/","expires_in":3600}"#,
        )
        .await;
    });
    let endpoints = endpoints(format!("http://{token_address}/token"));
    let account = accounts::get(&state, "account-1").unwrap();
    let (first, second) = state.runtime.block_on(async {
        let first_state = state.clone();
        let second_state = state.clone();
        let first_account = account.clone();
        let second_account = account.clone();
        let first_endpoints = endpoints.clone();
        let second_endpoints = endpoints.clone();
        tokio::join!(
            auth::valid_token_with_endpoints(&first_state, &first_account, &first_endpoints),
            auth::valid_token_with_endpoints(&second_state, &second_account, &second_endpoints),
        )
    });
    assert_eq!(first.unwrap(), "new-access");
    assert_eq!(second.unwrap(), "new-access");
    state.runtime.block_on(token_server).unwrap();
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    let saved = accounts::get(&state, "account-1").unwrap();
    assert_eq!(saved.refresh_token.as_deref(), Some("old-refresh"));
    assert_eq!(saved.access_token.as_deref(), Some("new-access"));
}

#[test]
fn refresh_rejects_placeholder_client_id_and_classifies_invalid_client() {
    assert_eq!(
        auth::classify_auth_error("invalid_client"),
        auth::AuthErrorKind::MissingClientConfig
    );

    let test = TestState::new("placeholder-refresh");
    let state = test.state();
    state.config.lock().unwrap().settings.oauth_client_id =
        Some("000000000000-placeholdergmail.apps.googleusercontent.com".to_string());
    let account = test_account();
    accounts::add(&state, account.clone()).unwrap();

    let listener = state
        .runtime
        .block_on(TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let address = listener.local_addr().unwrap();
    let requests = Arc::new(AtomicUsize::new(0));
    let server_requests = requests.clone();
    let server = state.runtime.spawn(async move {
        match tokio::time::timeout(Duration::from_millis(100), listener.accept()).await {
            Ok(Ok(_)) => {
                server_requests.fetch_add(1, Ordering::SeqCst);
            }
            Ok(Err(error)) => panic!("accept failed: {error}"),
            Err(_) => {}
        }
    });
    let endpoints = endpoints(format!("http://{address}/token"));

    let error = state
        .runtime
        .block_on(auth::refresh_access_token_with_endpoints(
            &state, &account, &endpoints,
        ))
        .unwrap_err();

    assert_eq!(
        auth::classify_auth_error(&error.to_string()),
        auth::AuthErrorKind::MissingClientConfig
    );
    state.runtime.block_on(server).unwrap();
    assert_eq!(requests.load(Ordering::SeqCst), 0);
}

#[test]
fn separate_app_states_do_not_share_refresh_locks() {
    let first = TestState::new("lock-a");
    let second = TestState::new("lock-b");
    let state_a = first.state();
    let state_b = second.state();

    state_a.runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(1), async {
            let lock_a = state_a.refresh_lock("account-1").await;
            let lock_b = state_b.refresh_lock("account-1").await;
            assert!(!Arc::ptr_eq(&lock_a, &lock_b));
            let _guard_a = lock_a.lock().await;
            let _guard_b = lock_b.lock().await;
        })
        .await
        .expect("independent app states must not share a refresh lock");
    });
}

#[test]
fn starting_a_new_login_replaces_the_pending_listener() {
    let test = TestState::new("listener-replacement");
    let state = test.state();
    let endpoints = endpoints("http://127.0.0.1:1/token".to_string());
    let first = state.runtime.block_on(auth::begin_login_with_endpoints(
        state.clone(),
        Provider::Gmail,
        "user@example.test".to_string(),
        "client-id".to_string(),
        endpoints.clone(),
    ));
    if first.is_err() {
        state.runtime.block_on(auth::cancel_login());
    }
    assert!(first.is_ok(), "{:?}", first.err());
    let second = state.runtime.block_on(auth::begin_login_with_endpoints(
        state.clone(),
        Provider::Gmail,
        "user@example.test".to_string(),
        "client-id".to_string(),
        endpoints,
    ));
    if second.is_err() {
        state.runtime.block_on(auth::cancel_login());
    }
    assert!(second.is_ok(), "{:?}", second.err());
    state.runtime.block_on(auth::cancel_login());
}

#[test]
fn saved_openid_only_scope_requires_reconnect_even_with_a_fresh_token() {
    let test = TestState::new("saved-scope");
    let state = test.state();
    let mut account = test_account();
    account.token_expiry = chrono::Utc::now().timestamp() + 3600;
    accounts::add(&state, account.clone()).unwrap();
    {
        let mut config = state.config.lock().unwrap();
        config.set_auth_metadata(
            account.id.clone(),
            chibi_mail::types::AccountAuthMetadata {
                granted_scopes: vec!["openid".to_string(), "email".to_string()],
                needs_reconnect: false,
            },
        );
        config.save_to(&state.config_path).unwrap();
    }
    let error = state
        .runtime
        .block_on(auth::valid_token(&state, &account))
        .unwrap_err();
    assert_eq!(
        auth::classify_auth_error(&error.to_string()),
        auth::AuthFailureKind::MissingMailScope
    );
}

#[test]
fn missing_refresh_token_requires_reconnect() {
    let test = TestState::new("missing-refresh");
    let state = test.state();
    let mut account = test_account();
    account.refresh_token = None;
    accounts::add(&state, account.clone()).unwrap();
    let error = state
        .runtime
        .block_on(auth::refresh_access_token(&state, &account))
        .unwrap_err();
    assert_eq!(
        auth::classify_auth_error(&error.to_string()),
        auth::AuthFailureKind::ExpiredOrRevoked
    );
}
