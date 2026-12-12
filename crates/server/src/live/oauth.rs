//! Personal desktop OAuth clients. A single-use loopback callback with a
//! random state and PKCE keeps provider redirects off the authenticated API.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::Url;
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    time::{Duration, Instant},
};

fn google(c: &Config) -> bool {
    matches!(c.kind, Kind::Gmail | Kind::Calendar)
}
pub fn authorization(c: &Config, redirect: &str, challenge: &str, state: &str) -> Url {
    let mut u = Url::parse(if google(c) {
        "https://accounts.google.com/o/oauth2/v2/auth"
    } else {
        "https://login.microsoftonline.com/common/oauth2/v2.0/authorize"
    })
    .unwrap();
    u.query_pairs_mut().extend_pairs([
        ("client_id", c.client_id.as_str()),
        ("scope", c.kind.scope()),
        ("response_type", "code"),
        ("redirect_uri", redirect),
        ("state", state),
        ("code_challenge_method", "S256"),
        ("code_challenge", challenge),
    ]);
    if google(c) {
        u.query_pairs_mut()
            .extend_pairs([("access_type", "offline"), ("prompt", "consent")]);
    }
    u
}
const RETRY: &str = "Sign-in failed. Check your app registration and read permissions, then sign in again from Add a source.";
fn exchange(c: &mut Config, now: Time, params: &[(&str, &str)]) -> Result<(), String> {
    let url = if google(c) {
        "https://oauth2.googleapis.com/token"
    } else {
        "https://login.microsoftonline.com/common/oauth2/v2.0/token"
    };
    let mut fields = params.to_vec();
    fields.push(("client_id", &c.client_id));
    if !c.client_secret.is_empty() {
        fields.push(("client_secret", &c.client_secret));
    }
    let response = reqwest::blocking::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
        .and_then(|client| client.post(url).form(&fields).send())
        .and_then(|r| r.error_for_status())
        .map_err(|_| RETRY)?;
    let v: Value = serde_json::from_reader(response.take(65536)).map_err(|_| RETRY)?;
    if let Some(scopes) = v["scope"].as_str() {
        for grant in scopes.split_whitespace() {
            let grant = grant
                .strip_prefix("https://graph.microsoft.com/")
                .unwrap_or(grant);
            if !c
                .kind
                .scope()
                .split_whitespace()
                .any(|want| grant.eq_ignore_ascii_case(want))
                && !matches!(grant, "openid" | "profile" | "email")
            {
                return Err("The provider granted extra access. Remove prior consent and sign in with a dedicated read-only app.".into());
            }
        }
    }
    c.token = v["access_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(RETRY)?
        .into();
    if let Some(token) = v["refresh_token"].as_str() {
        c.refresh = token.into();
    }
    c.expires = now
        .0
        .saturating_add(v["expires_in"].as_i64().unwrap_or(3600));
    Ok(())
}
pub(super) fn refresh(c: &mut Config, now: Time) -> Result<(), String> {
    if c.refresh.is_empty() {
        return Err("Sign-in required. Use Add a source with the same name to reconnect.".into());
    }
    let token = c.refresh.clone();
    exchange(
        c,
        now,
        &[("grant_type", "refresh_token"), ("refresh_token", &token)],
    )
}
fn nonce() -> Result<String, String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| RETRY)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}
pub(super) fn start(s: &Shared, id: SourceId, saved: Saved) -> Result<Value, String> {
    let socket = TcpListener::bind(("127.0.0.1", 0)).map_err(|_| RETRY)?;
    socket.set_nonblocking(true).map_err(|_| RETRY)?;
    let redirect = format!("http://{}", socket.local_addr().map_err(|_| RETRY)?);
    let verifier = nonce()?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = nonce()?;
    let url = authorization(&saved.config, &redirect, &challenge, &state);
    let root = s.root().to_path_buf();
    let events = s.events().clone();
    std::thread::spawn(move || {
        let mut c = saved.config.clone();
        let result = receive(socket, &redirect, &state).and_then(|code| {
            exchange(
                &mut c,
                Time(jiff::Timestamp::now().as_second()),
                &[
                    ("grant_type", "authorization_code"),
                    ("code", &code),
                    ("redirect_uri", &redirect),
                    ("code_verifier", &verifier),
                ],
            )
        });
        let _ = update(&root, &id, &saved, |next| {
            if result.is_ok() {
                next.config = c;
            }
            next.error = result.err();
        });
        events.publish("scope", json!({"source":id}));
    });
    Ok(json!({"authorize":url.as_str()}))
}
fn receive(listener: TcpListener, redirect: &str, state: &str) -> Result<String, String> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(300) {
        let (mut stream, _) = match listener.accept() {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(150));
                continue;
            }
            Err(_) => return Err(RETRY.into()),
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut line = String::new();
        if BufReader::new((&stream).take(16384))
            .read_line(&mut line)
            .is_err()
        {
            continue;
        }
        let Some(query) = line
            .strip_prefix("GET /?")
            .and_then(|v| v.split_once(' '))
            .map(|x| x.0)
        else {
            continue;
        };
        let Ok(u) = Url::parse(&format!("{redirect}/?{query}")) else {
            continue;
        };
        let params = u.query_pairs().collect::<std::collections::HashMap<_, _>>();
        if params.get("state").map(|x| x.as_ref()) != Some(state) {
            continue;
        }
        let _=stream.write_all(b"HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nReturn to Sources to check your sign-in.");
        return params
            .get("code")
            .map(|v| v.to_string())
            .ok_or_else(|| RETRY.into());
    }
    Err("Sign-in timed out. Choose Add a source and try again.".into())
}
