use std::path::Path;
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::Url;
use reqwest::blocking::{Client, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use tiny_http::{Header, Method, Server};

pub type Result<T> = std::result::Result<T, String>;
pub const TIKTOK_CALLBACK: &str = "/callback/";
pub const BROKER_ADDRESS: &str = "127.0.0.1:38481";

pub fn client() -> Result<Client> {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(3600))
        .build()
        .map_err(|_| "Could not initialize the network client.".into())
}

pub fn response(response: reqwest::Result<Response>, service: &str) -> Result<Response> {
    let response = response.map_err(|error| {
        if error.is_timeout() {
            format!("{service} timed out.")
        } else {
            format!("Could not reach {service}.")
        }
    })?;
    if response.status().is_success() {
        return Ok(response);
    }
    let status = response.status();
    let body = response.json::<serde_json::Value>().unwrap_or_default();
    let error = &body["error"];
    let code = error["code"]
        .as_str()
        .or_else(|| error.as_str())
        .unwrap_or_default();
    let message = error["message"]
        .as_str()
        .or_else(|| body["message"].as_str());
    if status.as_u16() == 401 || code == "invalid_grant" {
        return Err(format!(
            "{service} sign-in expired or was revoked. Reconnect the account."
        ));
    }
    match message {
        Some(message) => Err(format!("{service} ({status}): {message}")),
        None => Err(format!(
            "{service} returned {status}{}.",
            if code.is_empty() {
                String::new()
            } else {
                format!(" ({code})")
            }
        )),
    }
}

pub fn json<T: DeserializeOwned>(response: Response, service: &str) -> Result<T> {
    response
        .json()
        .map_err(|_| format!("{service} returned an unexpected response."))
}

pub fn credential<T: DeserializeOwned>(service: &str, key: &str) -> Result<Option<T>> {
    let entry = keyring::Entry::new(service, key).map_err(store_error)?;
    match entry.get_password() {
        Ok(value) => serde_json::from_str(&value)
            .map(Some)
            .map_err(|_| "The saved credential could not be read.".into()),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(store_error(error)),
    }
}

pub fn save_credential<T: Serialize>(service: &str, key: &str, value: &T) -> Result<()> {
    let value = serde_json::to_string(value).map_err(|_| "Could not encode the credential.")?;
    keyring::Entry::new(service, key)
        .and_then(|entry| entry.set_password(&value))
        .map_err(store_error)
}

pub fn forget(service: &str, key: &str) -> Result<()> {
    match keyring::Entry::new(service, key).and_then(|entry| entry.delete_credential()) {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(store_error(error)),
    }
}

fn store_error(error: keyring::Error) -> String {
    format!("The system credential store is unavailable: {error}")
}

pub fn random_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| "Could not generate a secure sign-in token.")?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub struct Authorization {
    pub code: String,
    pub verifier: String,
    pub redirect: String,
}

pub fn authorize(mut url: Url, callback_path: &str, hex_challenge: bool) -> Result<Authorization> {
    let server =
        Server::http("127.0.0.1:0").map_err(|_| "Could not start the local sign-in callback.")?;
    let address = server
        .server_addr()
        .to_ip()
        .ok_or("No sign-in callback address.")?;
    let redirect = format!("http://{address}{callback_path}");
    let state = random_token()?;
    let verifier = random_token()?;
    let digest = Sha256::digest(verifier.as_bytes());
    let challenge = if hex_challenge {
        format!("{digest:x}")
    } else {
        URL_SAFE_NO_PAD.encode(digest)
    };
    url.query_pairs_mut().extend_pairs([
        ("redirect_uri", redirect.as_str()),
        ("state", state.as_str()),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
    ]);
    open(url.as_str())?;
    let base = Url::parse(&redirect).map_err(|_| "Invalid callback URL.")?;
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let Some(request) = server
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| "Failed while waiting for the browser.")?
        else {
            return Err("Sign-in timed out. Try connecting again.".into());
        };
        let route = base.join(request.url()).ok();
        let Some(route) = route.filter(|route| {
            request.method() == &Method::Get
                && route.origin() == base.origin()
                && route.path() == callback_path
                && route
                    .query_pairs()
                    .any(|(key, value)| key == "state" && value == state)
        }) else {
            let _ = request.respond(
                tiny_http::Response::from_string("Invalid request.").with_status_code(400),
            );
            continue;
        };
        let code = route
            .query_pairs()
            .find(|(key, _)| key == "code")
            .map(|(_, value)| value.into_owned());
        let message = if code.is_some() {
            "Return to SyncLoad to finish connecting your account."
        } else {
            "Sign-in was not completed. Return to SyncLoad."
        };
        let mut reply = tiny_http::Response::from_string(message);
        if let Ok(header) = Header::from_bytes("Cache-Control", "no-store") {
            reply.add_header(header);
        }
        if let Ok(header) = Header::from_bytes("Referrer-Policy", "no-referrer") {
            reply.add_header(header);
        }
        let _ = request.respond(reply);
        return Ok(Authorization {
            code: code.ok_or("Sign-in was cancelled or access was denied.")?,
            verifier,
            redirect,
        });
    }
}

pub fn open(url: &str) -> Result<()> {
    webbrowser::open(url).map_err(|_| "Could not open your browser.".into())
}

pub fn mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "png" => "image/png",
        "jpeg" | "jpg" => "image/jpeg",
        _ => "application/octet-stream",
    }
}
