use std::fs::File;
use std::path::Path;

use chrono::{DateTime, Local, NaiveDateTime, TimeZone, Utc};
use reqwest::Url;
use reqwest::blocking::{Body, Client};
use reqwest::header::{AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE, LOCATION};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::platform::{self, Result, client, credential, save_credential};

const STORE: &str = "com.quupstudios.syncload";
const ACCOUNT_KEY: &str = "youtube-account";
const OAUTH_KEY: &str = "youtube-desktop-client";
const YOUTUBE_SCOPE: &str = "https://www.googleapis.com/auth/youtube";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

#[derive(Clone, Deserialize, Serialize)]
pub struct Account {
    pub name: String,
    id: String,
    refresh_token: String,
}

#[derive(Deserialize, Serialize)]
struct DesktopClient {
    client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client_secret: Option<String>,
}

#[derive(Deserialize)]
struct ClientFile {
    installed: DesktopClient,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    refresh_token: Option<String>,
    scope: Option<String>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Visibility {
    #[default]
    Private,
    Unlisted,
    Public,
}

impl Visibility {
    pub fn label(self) -> &'static str {
        match self {
            Self::Private => "Private",
            Self::Unlisted => "Unlisted",
            Self::Public => "Public",
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub title: String,
    pub description: String,
    pub tags: String,
    pub category: String,
    pub audience: Option<bool>,
    pub visibility: Visibility,
    // Read by older drafts to pre-fill the shared scheduling controls.
    pub schedule: bool,
    pub publish_time: String,
    pub thumbnail: Option<std::path::PathBuf>,
    pub paid_promotion: bool,
    pub synthetic_media: bool,
}

pub struct Upload {
    pub id: String,
    pub scheduled: bool,
    pub warning: Option<String>,
}

pub fn account() -> Result<Option<Account>> {
    credential(STORE, ACCOUNT_KEY)
}

pub fn distributed_client() -> bool {
    option_env!("SYNCLOAD_YOUTUBE_CLIENT_ID").is_some_and(valid_client_id)
}

pub fn configured() -> Result<bool> {
    desktop_client().map(|config| config.is_some())
}

fn valid_client_id(id: &str) -> bool {
    id.ends_with(".apps.googleusercontent.com")
        && id.len() > ".apps.googleusercontent.com".len()
        && !id.chars().any(char::is_whitespace)
}

pub fn import_client(path: &Path) -> Result<()> {
    let file = File::open(path).map_err(|_| "Could not open the Google OAuth file.")?;
    let ClientFile { installed } = serde_json::from_reader(file)
        .map_err(|_| "Choose the JSON for a Google OAuth Desktop app client.")?;
    if !valid_client_id(&installed.client_id) {
        return Err("The Google OAuth file is missing a valid desktop client ID.".into());
    }
    save_credential(STORE, OAUTH_KEY, &installed)
}

fn desktop_client() -> Result<Option<DesktopClient>> {
    if let Some(client) = credential(STORE, OAUTH_KEY)? {
        return Ok(Some(client));
    }
    let Some(client_id) = option_env!("SYNCLOAD_YOUTUBE_CLIENT_ID") else {
        return Ok(None);
    };
    if !valid_client_id(client_id) {
        return Err("This build has an invalid YouTube client ID.".into());
    }
    Ok(Some(DesktopClient {
        client_id: client_id.into(),
        client_secret: option_env!("SYNCLOAD_YOUTUBE_CLIENT_SECRET")
            .filter(|secret| !secret.trim().is_empty())
            .map(str::to_owned),
    }))
}

fn oauth_client() -> Result<DesktopClient> {
    desktop_client()?
        .ok_or_else(|| "YouTube is unavailable until this build has a Google OAuth client.".into())
}

fn exchange_tokens(http: &Client, oauth: &DesktopClient, grant: &[(&str, &str)]) -> Result<Tokens> {
    let mut form = vec![("client_id", oauth.client_id.as_str())];
    if let Some(secret) = oauth
        .client_secret
        .as_deref()
        .filter(|secret| !secret.is_empty())
    {
        form.push(("client_secret", secret));
    }
    form.extend_from_slice(grant);
    platform::json(
        platform::response(http.post(TOKEN_URL).form(&form).send(), "Google")?,
        "Google",
    )
}

pub fn connect() -> Result<Account> {
    let oauth = oauth_client()?;
    let mut url = Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap();
    url.query_pairs_mut().extend_pairs([
        ("client_id", oauth.client_id.as_str()),
        ("response_type", "code"),
        ("scope", YOUTUBE_SCOPE),
        ("access_type", "offline"),
        ("prompt", "consent select_account"),
    ]);
    let authorization = platform::authorize(url, "/", false)?;
    let http = client()?;
    let tokens = exchange_tokens(
        &http,
        &oauth,
        &[
            ("grant_type", "authorization_code"),
            ("code", authorization.code.as_str()),
            ("redirect_uri", authorization.redirect.as_str()),
            ("code_verifier", authorization.verifier.as_str()),
        ],
    )?;
    check_management_scope(&tokens)?;
    let (id, name) = channel(&http, &tokens.access_token)?;
    let account = Account {
        id,
        name,
        refresh_token: tokens
            .refresh_token
            .ok_or("Google did not grant a refresh token. Reconnect and approve offline access.")?,
    };
    save_credential(STORE, ACCOUNT_KEY, &account)?;
    Ok(account)
}

pub fn disconnect() -> Result<()> {
    if let Some(account) = account()? {
        platform::response(
            client()?
                .post("https://oauth2.googleapis.com/revoke")
                .form(&[("token", &account.refresh_token)])
                .send(),
            "Google",
        )?;
    }
    platform::forget(STORE, ACCOUNT_KEY)
}

pub fn forget_account() -> Result<()> {
    platform::forget(STORE, ACCOUNT_KEY)
}

fn channel(http: &Client, token: &str) -> Result<(String, String)> {
    let result: Value = platform::json(
        platform::response(
            http.get("https://www.googleapis.com/youtube/v3/channels")
                .query(&[("part", "snippet"), ("mine", "true")])
                .bearer_auth(token)
                .send(),
            "YouTube",
        )?,
        "YouTube",
    )?;
    let item = &result["items"][0];
    let id = item["id"]
        .as_str()
        .ok_or("Google did not return a YouTube channel for this account.")?;
    let title = item["snippet"]["title"]
        .as_str()
        .ok_or("YouTube did not return a channel name.")?;
    Ok((id.into(), title.into()))
}

fn check_management_scope(tokens: &Tokens) -> Result<()> {
    if tokens.scope.as_deref().is_some_and(|scopes| {
        !scopes
            .split_ascii_whitespace()
            .any(|scope| scope == YOUTUBE_SCOPE)
    }) {
        return Err(
            "Reconnect YouTube and allow the requested access to upload and schedule videos."
                .into(),
        );
    }
    Ok(())
}

fn access(http: &Client, account: &Account, scheduling: bool) -> Result<String> {
    let oauth = oauth_client()?;
    let tokens = exchange_tokens(
        http,
        &oauth,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", account.refresh_token.as_str()),
        ],
    )?;
    // Existing upload-only connections need to reconnect before scheduling.
    if scheduling {
        check_management_scope(&tokens)?;
    }
    if let Some(refresh_token) = tokens.refresh_token {
        let mut updated = account.clone();
        updated.refresh_token = refresh_token;
        save_credential(STORE, ACCOUNT_KEY, &updated)?;
    }
    if channel(http, &tokens.access_token)?.0 != account.id {
        return Err(
            "The YouTube channel changed. Reconnect the intended channel before publishing.".into(),
        );
    }
    Ok(tokens.access_token)
}

pub fn publish_time(text: &str) -> Result<DateTime<Utc>> {
    let local = NaiveDateTime::parse_from_str(text.trim(), "%Y-%m-%d %H:%M")
        .map_err(|_| "Enter the local publish time as YYYY-MM-DD HH:MM.")?;
    let time = Local
        .from_local_datetime(&local)
        .single()
        .ok_or("That local time is ambiguous or unavailable. Choose another time.")?
        .with_timezone(&Utc);
    if time <= Utc::now() + chrono::TimeDelta::seconds(60) {
        return Err("Choose a publish time more than one minute from now.".into());
    }
    Ok(time)
}

pub fn validate_options(options: &Options) -> Result<()> {
    if options.title.trim().is_empty()
        || options.title.chars().count() > 100
        || options.title.contains(['<', '>'])
    {
        return Err("Enter a YouTube title of 1–100 characters without angle brackets.".into());
    }
    if options.description.len() > 5000 || options.description.contains(['<', '>']) {
        return Err(
            "The YouTube description allows up to 5,000 bytes and no angle brackets.".into(),
        );
    }
    options
        .audience
        .ok_or("Choose whether the video is made for kids.")?;
    if let Some(path) = &options.thumbnail {
        check_thumbnail(path)?;
    }
    Ok(())
}

pub fn upload(
    path: &Path,
    options: &Options,
    scheduled: Option<DateTime<Utc>>,
    expected_account: &str,
) -> Result<Upload> {
    validate_options(options)?;
    if scheduled.is_some_and(|time| time <= Utc::now() + chrono::TimeDelta::seconds(60)) {
        return Err("Choose a publish time more than one minute from now.".into());
    }
    let file = File::open(path).map_err(|_| "The selected video could not be opened.")?;
    let size = file
        .metadata()
        .map_err(|_| "Could not read the video size.")?
        .len();
    if size == 0 {
        return Err("The selected video is empty.".into());
    }
    let account = account()?.ok_or("Connect a YouTube channel first.")?;
    if account.name != expected_account {
        return Err("The connected YouTube account changed. Review the upload again.".into());
    }
    let http = client()?;
    let token = access(&http, &account, scheduled.is_some())?;
    let tags: Vec<_> = options
        .tags
        .split(',')
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .collect();
    let category = if options.category.is_empty() {
        "22"
    } else {
        options.category.as_str()
    };
    let metadata = json!({
        "snippet": {"title": options.title.trim(), "description": options.description, "tags": tags, "categoryId": category},
        "status": {
            "privacyStatus": if scheduled.is_some() { "private".into() } else { options.visibility.label().to_ascii_lowercase() },
            "selfDeclaredMadeForKids": options.audience,
            "containsSyntheticMedia": options.synthetic_media
        },
        "paidProductPlacementDetails": {"hasPaidProductPlacement": options.paid_promotion}
    });
    let response = platform::response(
        http.post("https://www.googleapis.com/upload/youtube/v3/videos")
            .query(&[
                ("uploadType", "resumable"),
                ("part", "snippet,status,paidProductPlacementDetails"),
            ])
            .bearer_auth(&token)
            .header("X-Upload-Content-Length", size)
            .header("X-Upload-Content-Type", platform::mime(path))
            .json(&metadata)
            .send(),
        "YouTube",
    )?;
    let location = response
        .headers()
        .get(LOCATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Url::parse(value).ok())
        .filter(|url| {
            url.scheme() == "https"
                && matches!(
                    url.host_str(),
                    Some("www.googleapis.com" | "youtube.googleapis.com")
                )
        })
        .ok_or("YouTube did not provide a usable upload URL.")?;
    let response: Value = platform::json(
        platform::response(
            http.put(location)
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .header(CONTENT_TYPE, platform::mime(path))
                .header(CONTENT_LENGTH, size)
                .body(Body::sized(file, size))
                .send(),
            "YouTube video upload",
        )
        .map_err(|error| {
            format!(
                "{error} Check YouTube Studio before retrying if the transfer may have finished."
            )
        })?,
        "YouTube",
    )?;
    let id = response["id"]
        .as_str()
        .ok_or("YouTube did not return a video ID. Check YouTube Studio before retrying.")?;
    let mut notes = Vec::new();
    if let Some(path) = &options.thumbnail
        && let Err(error) = set_thumbnail(&http, &token, id, path)
    {
        notes.push(format!("Thumbnail: {error}"));
    }
    let mut scheduled_ok = false;
    if let Some(time) = scheduled {
        if time <= Utc::now() + chrono::TimeDelta::seconds(60) {
            notes.push(
                "The requested time is too close or has passed. The video was uploaded as private."
                    .into(),
            );
        } else {
            let mut status = metadata["status"].clone();
            status["publishAt"] = json!(time.to_rfc3339());
            match platform::response(
                http.put("https://www.googleapis.com/youtube/v3/videos")
                    .query(&[("part", "status")])
                    .bearer_auth(&token)
                    .json(&json!({"id": id, "status": status}))
                    .send(),
                "YouTube scheduling",
            ) {
                Ok(_) => scheduled_ok = true,
                Err(error) => notes.push(format!("Check the schedule in YouTube Studio. {error}")),
            }
        }
    }
    Ok(Upload {
        id: id.into(),
        scheduled: scheduled_ok,
        warning: (!notes.is_empty()).then(|| notes.join(" ")),
    })
}

fn check_thumbnail(path: &Path) -> Result<u64> {
    let size = std::fs::metadata(path)
        .map_err(|_| "The thumbnail file could not be opened.")?
        .len();
    if !matches!(platform::mime(path), "image/png" | "image/jpeg")
        || !(4..=50 * 1024 * 1024).contains(&size)
    {
        return Err("Choose a JPEG or PNG thumbnail up to 50 MiB.".into());
    }
    Ok(size)
}

fn set_thumbnail(http: &Client, token: &str, id: &str, path: &Path) -> Result<()> {
    let size = check_thumbnail(path)?;
    let file = File::open(path).map_err(|_| "Could not open the thumbnail.")?;
    platform::response(
        http.post("https://www.googleapis.com/upload/youtube/v3/thumbnails/set")
            .query(&[("videoId", id), ("uploadType", "media")])
            .bearer_auth(token)
            .header(CONTENT_TYPE, platform::mime(path))
            .body(Body::sized(file, size))
            .send(),
        "YouTube thumbnail",
    )
    .map(|_| ())
}
