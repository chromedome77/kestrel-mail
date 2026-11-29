//! OAuth 2.0 sign-in for Gmail and Outlook: system browser + loopback redirect + PKCE.

use anyhow::{anyhow, bail, Result};
use base64::Engine;
use rand::Rng;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

pub struct Endpoints {
    pub auth_url: &'static str,
    pub token_url: &'static str,
    pub scope: &'static str,
    pub redirect_host: &'static str,
}

pub fn endpoints(provider: &str) -> Result<Endpoints> {
    match provider {
        "gmail" => Ok(Endpoints {
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth",
            token_url: "https://oauth2.googleapis.com/token",
            scope: "https://mail.google.com/",
            redirect_host: "127.0.0.1",
        }),
        "outlook" => Ok(Endpoints {
            auth_url: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            token_url: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            scope: "https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send offline_access",
            redirect_host: "localhost",
        }),
        _ => bail!("Browser sign-in is only available for Gmail and Outlook accounts"),
    }
}

pub struct Tokens {
    pub access: String,
    pub refresh: Option<String>,
    pub expires_in: u64,
}

fn random_string(len: usize) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
    let mut rng = rand::rngs::OsRng;
    (0..len).map(|_| CHARS[rng.gen_range(0..CHARS.len())] as char).collect()
}

fn token_request(url: &str, form: &[(&str, &str)]) -> Result<Tokens> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(30)).build();
    let resp = match agent.post(url).send_form(form) {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            let body: serde_json::Value = r.into_json().unwrap_or_default();
            let detail = body["error_description"].as_str().or(body["error"].as_str()).unwrap_or("no details");
            bail!("Sign-in was rejected ({code}): {detail}");
        }
        Err(e) => bail!("Could not reach the sign-in server: {e}"),
    };
    let body: serde_json::Value = resp.into_json()?;
    let access = body["access_token"].as_str().ok_or_else(|| anyhow!("The sign-in server returned no access token"))?.to_string();
    Ok(Tokens { access, refresh: body["refresh_token"].as_str().map(|s| s.to_string()), expires_in: body["expires_in"].as_u64().unwrap_or(3000) })
}

/// Opens the browser, waits for the redirect on a loopback port and exchanges the code.
pub fn authorize(provider: &str, client_id: &str, client_secret: &str, email: &str) -> Result<Tokens> {
    let ep = endpoints(provider)?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let redirect = format!("http://{}:{port}", ep.redirect_host);
    let verifier = random_string(64);
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random_string(32);
    let mut url = url::Url::parse(ep.auth_url)?;
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", &redirect)
        .append_pair("response_type", "code")
        .append_pair("scope", ep.scope)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", &state)
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent")
        .append_pair("login_hint", email);
    open::that(url.as_str()).map_err(|e| anyhow!("Could not open the browser: {e}"))?;

    listener.set_nonblocking(true)?;
    let deadline = Instant::now() + Duration::from_secs(300);
    let code = loop {
        if Instant::now() > deadline {
            bail!("Sign-in timed out. No response came back from the browser within 5 minutes");
        }
        let (mut stream, _) = match listener.accept() {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(150));
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut buf = [0u8; 8192];
        let n = stream.read(&mut buf).unwrap_or(0);
        let req = String::from_utf8_lossy(&buf[..n]);
        let path = req.split_whitespace().nth(1).unwrap_or("/");
        let Ok(parsed) = url::Url::parse(&format!("http://localhost{path}")) else {
            let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            continue;
        };
        let get = |k: &str| parsed.query_pairs().find(|(key, _)| key == k).map(|(_, v)| v.to_string());
        let (ok, result) = if get("state").as_deref() != Some(state.as_str()) {
            // A favicon request, a stray request, or a response that is not for this sign-in: answer and keep waiting.
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            continue;
        } else if let Some(err) = get("error") {
            (false, Err(anyhow!("Sign-in was cancelled or refused: {}", get("error_description").unwrap_or(err))))
        } else if let Some(code) = get("code") {
            (true, Ok(code))
        } else {
            (false, Err(anyhow!("Sign-in response had no authorization code")))
        };
        let text = if ok { "Signed in. You can close this tab and return to Kestrel Mail." } else { "Sign-in did not complete. Return to Kestrel Mail for details." };
        let body = format!("<!doctype html><meta charset=utf-8><title>Kestrel Mail</title><body style=\"font:16px system-ui;margin:15vh auto;max-width:28rem;text-align:center\"><h2>Kestrel Mail</h2><p>{text}</p>");
        let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
        break result?;
    };

    let mut form = vec![("client_id", client_id), ("code", code.as_str()), ("code_verifier", verifier.as_str()), ("grant_type", "authorization_code"), ("redirect_uri", redirect.as_str())];
    if !client_secret.is_empty() {
        form.push(("client_secret", client_secret));
    }
    let tokens = token_request(ep.token_url, &form)?;
    if tokens.refresh.is_none() {
        bail!("The provider did not return a refresh token, so the sign-in could not be saved");
    }
    Ok(tokens)
}

pub fn refresh(provider: &str, client_id: &str, client_secret: &str, refresh_token: &str) -> Result<Tokens> {
    let ep = endpoints(provider)?;
    let mut form = vec![("client_id", client_id), ("refresh_token", refresh_token), ("grant_type", "refresh_token")];
    if !client_secret.is_empty() {
        form.push(("client_secret", client_secret));
    }
    token_request(ep.token_url, &form)
}
