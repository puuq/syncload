use std::fs::File;
use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use reqwest::blocking::{Body, Client, RequestBuilder};
use reqwest::{Url, header};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::platform::{self, Result};

const STORE: &str = "com.quupstudios.syncload";
const VERSION: &str = "v27.0";
pub const BUSINESS_SUITE: &str = "https://business.facebook.com/latest/";
pub const EXPLORER: &str = "https://developers.facebook.com/tools/explorer/";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Instagram,
    Facebook,
}

impl Service {
    pub const ALL: [Self; 2] = [Self::Instagram, Self::Facebook];

    pub fn index(self) -> usize {
        self as usize
    }

    fn credential_key(self) -> &'static str {
        match self {
            Self::Instagram => "instagram-reels-account",
            Self::Facebook => "facebook-reels-page",
        }
    }

    pub fn website(self) -> &'static str {
        match self {
            Self::Instagram => "https://www.instagram.com/",
            Self::Facebook => "https://www.facebook.com/",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
}

#[derive(Serialize, Deserialize)]
struct Account {
    profile: Profile,
    token: String,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub include: bool,
    pub caption: String,
    pub ai_generated: bool,
}

pub fn profile(service: Service) -> Result<Option<Profile>> {
    let saved: Option<Account> = platform::credential(STORE, service.credential_key())?;
    Ok(saved.map(|account| account.profile))
}

pub fn connect(service: Service, id: String, token: String) -> Result<Profile> {
    if !valid_id(id.trim()) {
        return Err("Enter the numeric account or Page ID from Meta.".into());
    }
    let token = token.trim();
    if token.is_empty() {
        return Err("Paste a Facebook Page access token.".into());
    }

    let http = platform::client()?;
    let brief = match service {
        Service::Instagram => get(&http, id.trim(), "id,username", token)?,
        Service::Facebook => {
            // The Page token must resolve to the Page typed into SyncLoad.
            get(&http, "me", "id,name,category", token)?
        }
    };
    if brief["id"].as_str() != Some(id.trim()) {
        return Err("The access token and destination ID do not match.".into());
    }
    let name = match service {
        Service::Instagram => format!("@{}", required(&brief, "username")?),
        Service::Facebook => required(&brief, "name")?.to_owned(),
    };
    let account = Account {
        profile: Profile {
            id: id.trim().to_owned(),
            name,
        },
        token: token.to_owned(),
    };
    platform::save_credential(STORE, service.credential_key(), &account)?;
    Ok(account.profile)
}

pub fn disconnect(service: Service) -> Result<()> {
    platform::forget(STORE, service.credential_key())
}

pub fn validate_video(service: Service, video: &Path, options: &Options) -> Result<()> {
    let mime = platform::mime(video);
    if !(mime == "video/mp4" || service == Service::Instagram && mime == "video/quicktime") {
        return Err(match service {
            Service::Instagram => "Choose an MP4 or MOV for Instagram Reels.",
            Service::Facebook => "Choose an MP4 for Facebook Reels.",
        }
        .into());
    }
    if service == Service::Instagram && options.caption.chars().count() > 2200 {
        return Err("Instagram captions can contain up to 2,200 characters.".into());
    }
    Ok(())
}

pub fn validate_schedule(time: DateTime<Utc>) -> Result<()> {
    let advance = time - Utc::now();
    if advance <= TimeDelta::minutes(10) || advance > TimeDelta::days(29) {
        return Err("Schedule Facebook Reels more than 10 minutes and up to 29 days ahead.".into());
    }
    Ok(())
}

pub fn publish(
    service: Service,
    expected: &Profile,
    video: &Path,
    options: &Options,
    schedule: Option<DateTime<Utc>>,
) -> Result<String> {
    validate_video(service, video, options)?;
    let account: Account = platform::credential(STORE, service.credential_key())?
        .ok_or("Connect the destination again.")?;
    if expected.id != account.profile.id || !valid_id(&account.profile.id) {
        return Err("The Meta destination changed. Review the upload again.".into());
    }
    let file = File::open(video).map_err(|_| "The selected video could not be opened.")?;
    let size = file
        .metadata()
        .map_err(|_| "Could not read the video size.")?
        .len();
    if size == 0 {
        return Err("Choose a video that contains data.".into());
    }

    let http = platform::client()?;
    match service {
        Service::Instagram => instagram(&http, &account, file, size, options),
        Service::Facebook => facebook(&http, &account, file, size, options, schedule),
    }
}

fn instagram(
    http: &Client,
    account: &Account,
    file: File,
    size: u64,
    options: &Options,
) -> Result<String> {
    let id = &account.profile.id;
    let token = &account.token;
    let container = request(
        http.post(graph(&format!("{id}/media")))
            .bearer_auth(token)
            .json(&json!({
                "media_type": "REELS", "upload_type": "resumable",
                "caption": options.caption, "is_ai_generated": options.ai_generated,
            })),
    )?;
    let container_id = remote_id(&container, "id")?;
    send_file(
        http,
        Url::parse(&format!(
            "https://rupload.facebook.com/ig-api-upload/{VERSION}/{container_id}"
        ))
        .map_err(|_| "Meta returned an invalid container ID.")?,
        token,
        file,
        size,
    )?;

    for minute in 0..5 {
        if minute != 0 {
            std::thread::sleep(Duration::from_secs(60));
        }
        let status = get(http, container_id, "status_code", token)?;
        match required(&status, "status_code")? {
            "IN_PROGRESS" => continue,
            "PUBLISHED" => return Ok(format!("Published to Instagram. Container {container_id}.")),
            "FINISHED" => {
                let finish = http
                    .post(graph(&format!("{id}/media_publish")))
                    .bearer_auth(token)
                    .json(&json!({"creation_id": container_id}))
                    .timeout(Duration::from_secs(30))
                    .send();
                return match finish {
                    Ok(reply) => {
                        let result: Value = platform::json(
                            platform::response(Ok(reply), "Instagram")?,
                            "Instagram",
                        )?;
                        Ok(match result["id"].as_str() {
                            Some(media_id) => {
                                format!("Published to Instagram. Reel ID {media_id}.")
                            }
                            None => format!(
                                "Instagram returned no Reel ID. Check your profile before retrying. Container {container_id}."
                            ),
                        })
                    }
                    Err(_) => Ok(format!(
                        "Instagram did not confirm publication. Check your profile before retrying. Container {container_id}."
                    )),
                };
            }
            status => {
                return Err(format!(
                    "Instagram could not process the Reel ({status}). Container {container_id}."
                ));
            }
        }
    }
    Err(format!(
        "Instagram is still processing the video. No publish request was sent. Container {container_id}."
    ))
}

fn facebook(
    http: &Client,
    account: &Account,
    file: File,
    size: u64,
    options: &Options,
    schedule: Option<DateTime<Utc>>,
) -> Result<String> {
    if let Some(time) = schedule {
        validate_schedule(time)?;
    }
    let endpoint = graph(&format!("{}/video_reels", account.profile.id));
    let token = &account.token;
    let session = request(
        http.post(&endpoint)
            .bearer_auth(token)
            .json(&json!({"upload_phase": "start"})),
    )?;
    let video_id = remote_id(&session, "video_id")?;
    let upload = Url::parse(required(&session, "upload_url")?)
        .map_err(|_| "Meta returned an invalid upload URL.")?;
    send_file(http, upload, token, file, size)?;

    let mut settings = json!({
        "upload_phase": "finish", "video_id": video_id,
        "video_state": if schedule.is_some() { "SCHEDULED" } else { "PUBLISHED" },
        "description": options.caption, "is_ai_generated": options.ai_generated,
    });
    if let Some(time) = schedule {
        validate_schedule(time)?;
        settings["scheduled_publish_time"] = json!(time.timestamp());
    }
    let response = http
        .post(endpoint)
        .bearer_auth(token)
        .json(&settings)
        .timeout(Duration::from_secs(30))
        .send();
    let Ok(response) = response else {
        return Ok(format!(
            "Facebook did not confirm submission. Check Business Suite before retrying. Reel ID {video_id}."
        ));
    };
    let result: Value = platform::json(platform::response(Ok(response), "Facebook")?, "Facebook")?;
    if result["success"].as_bool() != Some(true) {
        return Err(format!(
            "Facebook did not accept the Reel. Reel ID {video_id}."
        ));
    }
    let action = if schedule.is_some() {
        "scheduled publishing"
    } else {
        "publishing"
    };
    Ok(format!(
        "Facebook accepted the Reel for {action}. Reel ID {video_id}."
    ))
}

fn graph(path: &str) -> String {
    format!("https://graph.facebook.com/{VERSION}/{path}")
}

fn get(http: &Client, path: &str, fields: &str, token: &str) -> Result<Value> {
    request(
        http.get(graph(path))
            .bearer_auth(token)
            .query(&[("fields", fields)]),
    )
}

fn request(request: RequestBuilder) -> Result<Value> {
    let response = platform::response(request.timeout(Duration::from_secs(30)).send(), "Meta")?;
    platform::json(response, "Meta")
}

fn send_file(http: &Client, url: Url, token: &str, file: File, size: u64) -> Result<()> {
    if url.scheme() != "https"
        || url.host_str() != Some("rupload.facebook.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || !(url.path().starts_with("/video-upload/") || url.path().starts_with("/ig-api-upload/"))
    {
        return Err("Meta returned an unexpected upload URL.".into());
    }
    let response = http
        .post(url)
        .header(header::AUTHORIZATION, format!("OAuth {token}"))
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header("offset", "0")
        .header("file_size", size.to_string())
        .body(Body::sized(file, size))
        .timeout(Duration::from_secs(900))
        .send();
    let result: Value = platform::json(
        platform::response(response, "Meta video upload")?,
        "Meta video upload",
    )?;
    if result["success"].as_bool() == Some(true) {
        Ok(())
    } else {
        Err("Meta did not accept the video file.".into())
    }
}

fn required<'a>(value: &'a Value, field: &str) -> Result<&'a str> {
    value[field]
        .as_str()
        .filter(|text| !text.is_empty())
        .ok_or_else(|| format!("Meta did not return {field}. Check the destination permissions."))
}

fn remote_id<'a>(value: &'a Value, field: &str) -> Result<&'a str> {
    let id = required(value, field)?;
    if !valid_id(id) {
        return Err("Meta returned an invalid ID.".into());
    }
    Ok(id)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|byte| byte.is_ascii_digit())
}
