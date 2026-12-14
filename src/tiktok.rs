use std::fs::File;
use std::path::Path;

use reqwest::Url;
use reqwest::blocking::Body;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::platform::{
    self, BROKER_ADDRESS, Result, TIKTOK_CALLBACK, client, credential, save_credential,
};

const STORE: &str = "com.quupstudios.syncload";
const ACCOUNT_KEY: &str = "tiktok-account";
pub const STUDIO: &str = "https://www.tiktok.com/tiktokstudio/upload";

#[derive(Clone, Serialize, Deserialize)]
pub struct Account {
    pub name: String,
    session: String,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub caption: String,
    pub include_without_caption: bool,
    pub cover_time: String,
    pub preferred_time: String,
}

#[derive(Deserialize)]
struct Config {
    client_key: String,
}

#[derive(Deserialize)]
pub struct Upload {
    pub publish_id: String,
}

fn endpoint(path: &str) -> String {
    format!("http://{BROKER_ADDRESS}{path}")
}

pub fn account() -> Result<Option<Account>> {
    credential(STORE, ACCOUNT_KEY)
}

pub fn connect() -> Result<Account> {
    let http = client()?;
    let settings: Config = platform::json(
        platform::response(
            http.get(endpoint("/config"))
                .timeout(std::time::Duration::from_secs(10))
                .send(),
            "TikTok connector. Start the connector or use TikTok Studio",
        )?,
        "TikTok connector",
    )?;
    let mut url = Url::parse("https://www.tiktok.com/v2/auth/authorize/").unwrap();
    url.query_pairs_mut().extend_pairs([
        ("client_key", settings.client_key.as_str()),
        ("response_type", "code"),
        ("scope", "user.info.basic,video.upload"),
    ]);
    let auth = platform::authorize(url, TIKTOK_CALLBACK, true)?;
    let account = platform::json(platform::response(
        http.post(endpoint("/connect"))
            .json(&json!({"code": auth.code, "verifier": auth.verifier, "redirect": auth.redirect}))
            .send(), "TikTok connector")?, "TikTok connector")?;
    save_credential(STORE, ACCOUNT_KEY, &account)?;
    Ok(account)
}

pub fn disconnect() -> Result<()> {
    if let Some(account) = account()? {
        platform::response(
            client()?
                .post(endpoint("/disconnect"))
                .bearer_auth(account.session)
                .send(),
            "TikTok connector",
        )?;
    }
    forget_account()
}

pub fn forget_account() -> Result<()> {
    platform::forget(STORE, ACCOUNT_KEY)
}

pub fn validate_video(path: &Path, size: u64) -> Result<()> {
    if !matches!(
        platform::mime(path),
        "video/mp4" | "video/quicktime" | "video/webm"
    ) {
        return Err("TikTok inbox uploads support MP4, MOV, and WebM.".into());
    }
    if !(1..=4 * 1024 * 1024 * 1024).contains(&size) {
        return Err("TikTok inbox uploads require a video between 1 byte and 4 GiB.".into());
    }
    Ok(())
}

pub fn upload(path: &Path, expected_account: &str) -> Result<Upload> {
    let file = File::open(path).map_err(|_| "The selected video could not be opened.")?;
    let size = file
        .metadata()
        .map_err(|_| "Could not read the video size.")?
        .len();
    validate_video(path, size)?;
    let account = account()?.ok_or("Connect a TikTok account first.")?;
    if account.name != expected_account {
        return Err("The connected TikTok account changed. Review the upload again.".into());
    }
    platform::json(
        platform::response(
            client()?
                .post(endpoint("/inbox"))
                .bearer_auth(account.session)
                .header("Content-Type", platform::mime(path))
                .body(Body::sized(file, size))
                .send(),
            "TikTok connector",
        )?,
        "TikTok connector",
    )
}
