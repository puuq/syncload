// The connector keeps TikTok client secrets and provider tokens outside the desktop app.
#[allow(dead_code)]
#[path = "../platform.rs"]
mod platform;

use std::env;
use std::io::Read;
use std::sync::Arc;

use chrono::Utc;
use reqwest::Url;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tiny_http::{Header, Method, Request, Response, Server};

use platform::{BROKER_ADDRESS, Result, TIKTOK_CALLBACK};

const STORE: &str = "com.quupstudios.syncload.tiktok-connector";
const TOKENS: &str = "https://open.tiktokapis.com/v2/oauth/token/";
const CHUNK_SIZE: u64 = 16 * 1024 * 1024;

struct Connector {
    http: Client,
    client_key: String,
    client_secret: String,
    session_lock: std::sync::Mutex<()>,
}

#[derive(Serialize, Deserialize)]
struct Token {
    access_token: String,
    refresh_token: String,
    expires_in: i64,
    refresh_expires_in: i64,
    open_id: String,
    scope: String,
}

#[derive(Serialize, Deserialize)]
struct Session {
    token: Token,
    issued_at: i64,
}

#[derive(Deserialize)]
struct ConnectRequest {
    code: String,
    verifier: String,
    redirect: String,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let config = Arc::new(Connector {
        http: platform::client()?,
        client_key: env::var("TIKTOK_CLIENT_KEY").map_err(|_| "Set TIKTOK_CLIENT_KEY.")?,
        client_secret: env::var("TIKTOK_CLIENT_SECRET").map_err(|_| "Set TIKTOK_CLIENT_SECRET.")?,
        session_lock: Default::default(),
    });
    let server = Server::http(BROKER_ADDRESS).map_err(|error| error.to_string())?;
    println!("SyncLoad TikTok connector listening on http://{BROKER_ADDRESS}");
    let (queue, incoming) = std::sync::mpsc::sync_channel::<Request>(8);
    let incoming = Arc::new(std::sync::Mutex::new(incoming));
    for _ in 0..4 {
        let config = Arc::clone(&config);
        let incoming = Arc::clone(&incoming);
        std::thread::spawn(move || {
            loop {
                let request = match incoming.lock() {
                    Ok(receiver) => receiver.recv(),
                    Err(_) => return,
                };
                let Ok(mut request) = request else { return };
                let result = config.handle(&mut request);
                let (status, body) = match result {
                    Ok(body) => (200, body),
                    Err(message) => (400, json!({"message": message})),
                };
                let mut reply = Response::from_string(body.to_string()).with_status_code(status);
                reply.add_header(Header::from_bytes("Content-Type", "application/json").unwrap());
                reply.add_header(Header::from_bytes("Cache-Control", "no-store").unwrap());
                let _ = request.respond(reply);
            }
        });
    }
    for request in server.incoming_requests() {
        if queue.send(request).is_err() {
            break;
        }
    }
    Ok(())
}

impl Connector {
    fn handle(&self, request: &mut Request) -> Result<Value> {
        if header(request, "Origin").is_some() || header(request, "Host") != Some(BROKER_ADDRESS) {
            return Err("Use the SyncLoad desktop app to access the connector.".into());
        }
        match (request.method(), request.url()) {
            (&Method::Get, "/config") => Ok(json!({"client_key": self.client_key})),
            (&Method::Post, "/connect")
                if header(request, "Content-Type") == Some("application/json") =>
            {
                let auth: ConnectRequest =
                    serde_json::from_reader(request.as_reader().take(16 * 1024))
                        .map_err(|_| "Invalid TikTok OAuth request.")?;
                self.connect(auth)
            }
            (&Method::Post, "/disconnect") => {
                let key = session_key(request)?;
                let _lock = self
                    .session_lock
                    .lock()
                    .map_err(|_| "TikTok session is unavailable.")?;
                if let Some(session) = platform::credential::<Session>(STORE, &key)? {
                    platform::response(
                        self.http
                            .post("https://open.tiktokapis.com/v2/oauth/revoke/")
                            .form(&[
                                ("client_key", self.client_key.as_str()),
                                ("client_secret", self.client_secret.as_str()),
                                ("token", session.token.access_token.as_str()),
                            ])
                            .send(),
                        "TikTok",
                    )?;
                }
                platform::forget(STORE, &key)?;
                Ok(json!({}))
            }
            (&Method::Post, "/inbox") => self.inbox(request),
            _ => Err("Unknown TikTok connector request.".into()),
        }
    }

    fn connect(&self, auth: ConnectRequest) -> Result<Value> {
        let redirect = Url::parse(&auth.redirect).map_err(|_| "Invalid TikTok callback URL.")?;
        if redirect.scheme() != "http"
            || redirect.host_str() != Some("127.0.0.1")
            || redirect.port().is_none()
            || redirect.path() != TIKTOK_CALLBACK
            || redirect.query().is_some()
            || redirect.fragment().is_some()
            || !redirect.username().is_empty()
            || redirect.password().is_some()
        {
            return Err("Invalid TikTok callback URL.".into());
        }
        let token = self.exchange(&[
            ("grant_type", "authorization_code"),
            ("code", auth.code.as_str()),
            ("code_verifier", auth.verifier.as_str()),
            ("redirect_uri", auth.redirect.as_str()),
        ])?;
        if !token
            .scope
            .split(',')
            .any(|scope| scope.trim() == "video.upload")
        {
            return Err("TikTok did not grant video.upload. Check the app’s approved scopes and connect again.".into());
        }
        let profile = self.tiktok(
            self.http
                .get("https://open.tiktokapis.com/v2/user/info/")
                .query(&[("fields", "open_id,display_name")])
                .bearer_auth(&token.access_token),
        )?;
        let user = &profile["user"];
        if user["open_id"].as_str() != Some(token.open_id.as_str()) {
            return Err("TikTok returned a different account from the one authorized.".into());
        }
        let name = user["display_name"]
            .as_str()
            .ok_or("TikTok did not return a display name.")?;
        let session = platform::random_token()?;
        let key = format!("{:x}", Sha256::digest(session.as_bytes()));
        platform::save_credential(
            STORE,
            &key,
            &Session {
                token,
                issued_at: Utc::now().timestamp(),
            },
        )?;
        Ok(json!({"session": session, "name": name}))
    }

    fn exchange(&self, fields: &[(&str, &str)]) -> Result<Token> {
        let mut form = vec![
            ("client_key", self.client_key.as_str()),
            ("client_secret", self.client_secret.as_str()),
        ];
        form.extend_from_slice(fields);
        platform::json(
            platform::response(self.http.post(TOKENS).form(&form).send(), "TikTok")?,
            "TikTok",
        )
    }

    fn access(&self, key: &str) -> Result<String> {
        let _lock = self
            .session_lock
            .lock()
            .map_err(|_| "TikTok session is unavailable.")?;
        let saved: Session = platform::credential(STORE, key)?
            .ok_or("This TikTok session was removed. Reconnect the account.")?;
        let now = Utc::now().timestamp();
        if now
            < saved
                .issued_at
                .saturating_add(saved.token.expires_in)
                .saturating_sub(300)
        {
            return Ok(saved.token.access_token);
        }
        if now
            >= saved
                .issued_at
                .saturating_add(saved.token.refresh_expires_in)
        {
            return Err("TikTok sign-in expired. Reconnect the account.".into());
        }
        let token = self.exchange(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", &saved.token.refresh_token),
        ])?;
        let access = token.access_token.clone();
        platform::save_credential(
            STORE,
            key,
            &Session {
                token,
                issued_at: now,
            },
        )?;
        Ok(access)
    }

    fn tiktok(&self, request: reqwest::blocking::RequestBuilder) -> Result<Value> {
        let result: Value =
            platform::json(platform::response(request.send(), "TikTok")?, "TikTok")?;
        if result["error"]["code"].as_str() != Some("ok") {
            return Err(result["error"]["message"]
                .as_str()
                .filter(|message| !message.is_empty())
                .unwrap_or("TikTok rejected the request.")
                .into());
        }
        Ok(result["data"].clone())
    }

    fn inbox(&self, request: &mut Request) -> Result<Value> {
        let key = session_key(request)?;
        let size = request
            .body_length()
            .map(|length| length as u64)
            .filter(|size| (1..=4 * 1024 * 1024 * 1024).contains(size))
            .ok_or("TikTok requires a video with a known size up to 4 GiB.")?;
        let mime = header(request, "Content-Type")
            .filter(|mime| matches!(*mime, "video/mp4" | "video/quicktime" | "video/webm"))
            .ok_or("TikTok inbox uploads support MP4, MOV, and WebM.")?
            .to_owned();
        let access = self.access(&key)?;
        let chunk = size.min(CHUNK_SIZE);
        let chunks = size / chunk;
        let upload = self.tiktok(
            self.http
                .post("https://open.tiktokapis.com/v2/post/publish/inbox/video/init/")
                .bearer_auth(&access)
                .json(&json!({"source_info": {
                    "source": "FILE_UPLOAD", "video_size": size,
                    "chunk_size": chunk, "total_chunk_count": chunks
                }})),
        )?;
        let url = upload["upload_url"]
            .as_str()
            .and_then(|url| Url::parse(url).ok())
            .filter(|url| {
                url.scheme() == "https"
                    && url.host_str().is_some_and(|host| {
                        host == "tiktokapis.com" || host.ends_with(".tiktokapis.com")
                    })
            })
            .ok_or("TikTok did not return a usable upload URL.")?;
        let publish_id = upload["publish_id"]
            .as_str()
            .ok_or("TikTok did not return an upload ID.")?;

        let mut buffer = Vec::new();
        let reader: &mut dyn Read = request.as_reader();
        for index in 0..chunks {
            let start = index * chunk;
            let end = if index + 1 == chunks {
                size
            } else {
                start + chunk
            };
            buffer.resize((end - start) as usize, 0);
            reader
                .read_exact(&mut buffer)
                .map_err(|_| "The video transfer was interrupted.")?;
            platform::response(
                self.http
                    .put(url.clone())
                    .header("Content-Type", &mime)
                    .header("Content-Range", format!("bytes {start}-{}/{size}", end - 1))
                    .body(buffer.clone())
                    .send(),
                "TikTok video upload",
            )?;
        }
        Ok(json!({"publish_id": publish_id}))
    }
}

fn header<'a>(request: &'a Request, name: &'static str) -> Option<&'a str> {
    request
        .headers()
        .iter()
        .find(|header| header.field.equiv(name))
        .map(|header| header.value.as_str())
}

fn session_key(request: &Request) -> Result<String> {
    let session = header(request, "Authorization")
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|value| {
            value.len() == 43
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        })
        .ok_or("Connect your TikTok account first.")?;
    Ok(format!("{:x}", Sha256::digest(session.as_bytes())))
}
