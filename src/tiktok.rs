use std::fs::File;
use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use eframe::egui::{self, Ui};

use reqwest::Url;
use reqwest::blocking::Body;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::platform::{
    self, BROKER_ADDRESS, Result, TIKTOK_CALLBACK, client, credential, save_credential,
};

use crate::tiktok_direct::{
    Audience, Creator, DirectRequest, POST_HEADER, PostInfo, PostStatus, StatusRequest,
};

const STORE: &str = "com.quupstudios.syncload";
const ACCOUNT_KEY: &str = "tiktok-account";
const HOSTED_CONNECTOR: Option<&str> = option_env!("SYNCLOAD_TIKTOK_CONNECTOR_URL");
pub const STUDIO: &str = "https://www.tiktok.com/tiktokstudio/upload";

#[derive(Clone, Serialize, Deserialize)]
pub struct Account {
    pub name: String,
    session: String,
    #[serde(default)]
    connector: Option<String>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub caption: String,
    pub include_without_caption: bool,
    pub cover_time: String,
    pub preferred_time: String,
    pub direct: bool,
}

#[derive(Deserialize)]
struct Config {
    client_key: String,
    #[serde(default)]
    direct_post: bool,
}

#[derive(Deserialize)]
pub struct Upload {
    pub publish_id: String,
    #[serde(default)]
    transfer_warning: Option<String>,
}

pub fn uses_hosted_connector() -> bool {
    HOSTED_CONNECTOR.is_some()
}

fn connector() -> Result<Url> {
    let Some(base) = HOSTED_CONNECTOR else {
        return Url::parse(&format!("http://{BROKER_ADDRESS}/"))
            .map_err(|_| "Invalid local TikTok connector address.".into());
    };
    let mut url =
        Url::parse(base).map_err(|_| "This build has an invalid TikTok connector URL.")?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("The hosted TikTok connector must use an HTTPS URL without credentials, a query, or a fragment.".into());
    }
    url.path_segments_mut()
        .map_err(|_| "Invalid TikTok connector path.")?
        .pop_if_empty()
        .push("");
    Ok(url)
}

fn endpoint(connector: &Url, route: &str) -> Url {
    connector
        .join(route)
        .expect("a validated connector URL and a fixed route")
}

pub fn account() -> Result<Option<Account>> {
    let account: Option<Account> = credential(STORE, ACCOUNT_KEY)?;
    let current = connector()?;
    Ok(
        account.filter(|account| match account.connector.as_deref() {
            Some(saved) => saved == current.as_str(),
            None => !uses_hosted_connector(),
        }),
    )
}

fn config(connector: &Url, http: &reqwest::blocking::Client) -> Result<Config> {
    let service = if uses_hosted_connector() {
        "SyncLoad’s TikTok connector"
    } else {
        "the local TikTok connector. Start it or open TikTok Studio"
    };
    platform::json(
        platform::response(
            http.get(endpoint(connector, "config"))
                .timeout(std::time::Duration::from_secs(10))
                .send(),
            service,
        )?,
        "TikTok connector",
    )
}

pub fn connect() -> Result<Account> {
    let connector = connector()?;
    let http = client()?;
    let settings = config(&connector, &http)?;
    let scope = if settings.direct_post {
        "user.info.basic,video.upload,video.publish"
    } else {
        "user.info.basic,video.upload"
    };
    let mut url = Url::parse("https://www.tiktok.com/v2/auth/authorize/").unwrap();
    url.query_pairs_mut().extend_pairs([
        ("client_key", settings.client_key.as_str()),
        ("response_type", "code"),
        ("scope", scope),
    ]);
    let auth = platform::authorize(url, TIKTOK_CALLBACK, true)?;
    let mut account: Account = platform::json(
        platform::response(
            http.post(endpoint(&connector, "connect"))
                .json(&json!({"code": auth.code, "verifier": auth.verifier, "redirect": auth.redirect}))
                .send(),
            "TikTok connector",
        )?,
        "TikTok connector",
    )?;
    account.connector = Some(connector.to_string());
    save_credential(STORE, ACCOUNT_KEY, &account)?;
    Ok(account)
}

pub fn disconnect() -> Result<()> {
    if let Some(account) = account()? {
        platform::response(
            client()?
                .post(endpoint(&connector()?, "disconnect"))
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
        return Err("TikTok uploads support MP4, MOV, and WebM.".into());
    }
    if !(1..=4 * 1024 * 1024 * 1024).contains(&size) {
        return Err("TikTok uploads require a video between 1 byte and 4 GiB.".into());
    }
    Ok(())
}

fn connected_account(expected: &str) -> Result<Account> {
    let account = account()?.ok_or("Connect a TikTok account first.")?;
    if account.name != expected {
        return Err("The connected TikTok account changed. Review the upload again.".into());
    }
    Ok(account)
}

pub fn upload(path: &Path, expected_account: &str) -> Result<Upload> {
    let account = connected_account(expected_account)?;
    let file = File::open(path).map_err(|_| "The selected video could not be opened.")?;
    send_file(path, file, &account, None)
}

fn send_file(
    path: &Path,
    file: File,
    account: &Account,
    direct: Option<&DirectRequest>,
) -> Result<Upload> {
    let size = file
        .metadata()
        .map_err(|_| "Could not read the video size.")?
        .len();
    validate_video(path, size)?;
    let route = if direct.is_some() { "direct" } else { "inbox" };
    let request = client()?
        .post(endpoint(&connector()?, route))
        .bearer_auth(&account.session)
        .header("Content-Type", platform::mime(path))
        .body(Body::sized(file, size));
    let request = if let Some(post) = direct {
        let json =
            serde_json::to_vec(post).map_err(|_| "Could not encode TikTok post settings.")?;
        request.header(POST_HEADER, URL_SAFE_NO_PAD.encode(json))
    } else {
        request
    };
    platform::json(
        platform::response(request.send(), "TikTok connector")?,
        "TikTok connector",
    )
}

#[derive(PartialEq, Eq)]
struct VideoVersion {
    bytes: u64,
    modified: SystemTime,
}

impl VideoVersion {
    fn read(file: &File) -> Result<Self> {
        let meta = file
            .metadata()
            .map_err(|_| "Could not read the video file.")?;
        Ok(Self {
            bytes: meta.len(),
            modified: meta
                .modified()
                .map_err(|_| "Could not read when the video changed.")?,
        })
    }
}

pub struct DirectReview {
    account: Account,
    creator: Creator,
    post: DirectRequest,
    version: VideoVersion,
    preview: egui::TextureHandle,
    disclosure: bool,
    consent: bool,
}

impl DirectReview {
    pub fn prepare(
        ctx: &egui::Context,
        video: &Path,
        account: &str,
        caption: String,
    ) -> Result<Self> {
        let account = connected_account(account)?;
        let connector = connector()?;
        let http = client()?;
        if !config(&connector, &http)?.direct_post {
            return Err(if uses_hosted_connector() {
                "This connector has not enabled TikTok Direct Post."
            } else {
                "Start the local connector with TIKTOK_DIRECT_POST=1, then reconnect TikTok."
            }
            .into());
        }
        let creator: Creator = platform::json(
            platform::response(
                http.post(endpoint(&connector, "direct/creator"))
                    .bearer_auth(&account.session)
                    .timeout(Duration::from_secs(40))
                    .send(),
                "TikTok connector",
            )?,
            "TikTok creator settings",
        )?;
        if !creator
            .privacy_level_options
            .iter()
            .any(|audience| *audience != Audience::Unknown)
        {
            return Err("TikTok returned no available audiences for this account.".into());
        }

        let path = video
            .canonicalize()
            .map_err(|_| "The selected video could not be opened.")?;
        let file = File::open(&path).map_err(|_| "The selected video could not be opened.")?;
        let version = VideoVersion::read(&file)?;
        validate_video(video, version.bytes)?;
        let probe = media_command(
            "ffprobe",
            &path,
            &[
                "-show_entries",
                "format=duration",
                "-of",
                "default=noprint_wrappers=1:nokey=1",
            ],
        )?;
        let duration = String::from_utf8_lossy(&probe.stdout)
            .trim()
            .parse::<f64>()
            .map_err(|_| "Could not read the video's duration.")?;
        creator.check_duration(duration)?;
        let frame = media_command(
            "ffmpeg",
            &path,
            &[
                "-map",
                "0:V:0",
                "-frames:v",
                "1",
                "-vf",
                "scale=320:320:force_original_aspect_ratio=decrease",
                "-c:v",
                "png",
                "-threads",
                "1",
                "-f",
                "image2pipe",
                "pipe:1",
            ],
        )?;
        let image = eframe::icon_data::from_png_bytes(&frame.stdout)
            .map_err(|_| "Could not load a preview for this video.")?;
        let preview = ctx.load_texture(
            "tiktok-direct-preview",
            egui::ColorImage::from_rgba_unmultiplied(
                [image.width as usize, image.height as usize],
                &image.rgba,
            ),
            egui::TextureOptions::LINEAR,
        );
        if VideoVersion::read(
            &File::open(&path).map_err(|_| "The selected video could not be opened.")?,
        )? != version
        {
            return Err("The video changed while building the preview. Review it again.".into());
        }

        Ok(Self {
            account,
            post: DirectRequest {
                creator_username: creator.creator_username.clone(),
                duration,
                post_info: PostInfo {
                    title: caption,
                    disable_comment: true,
                    disable_duet: true,
                    disable_stitch: true,
                    ..Default::default()
                },
            },
            creator,
            version,
            preview,
            disclosure: false,
            consent: false,
        })
    }

    pub fn show(&mut self, ui: &mut Ui) {
        ui.label(crate::theme::heading("Publish to TikTok", 17.0));
        ui.label(format!(
            "{} (@{})",
            self.creator.creator_nickname, self.creator.creator_username
        ));
        ui.add(
            egui::Image::new((self.preview.id(), self.preview.size_vec2()))
                .max_size(egui::vec2(ui.available_width().min(240.0), 200.0)),
        );
        ui.weak(format!("Video duration {:.1} seconds", self.post.duration));
        let info = &mut self.post.post_info;
        let before = info.clone();
        let disclosure_before = self.disclosure;
        let caption = ui.label("TikTok caption");
        ui.add(
            egui::TextEdit::multiline(&mut info.title)
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        )
        .labelled_by(caption.id);

        ui.label("Who can watch this video?");
        egui::ComboBox::from_id_salt("tiktok-direct-audience")
            .selected_text(
                info.privacy_level
                    .map_or("Choose an audience", Audience::label),
            )
            .show_ui(ui, |ui| {
                for &audience in &self.creator.privacy_level_options {
                    if audience != Audience::Unknown {
                        let allowed =
                            !info.brand_content_toggle || audience.supports_branded_content();
                        let response = ui.add_enabled(
                            allowed,
                            egui::Button::selectable(
                                info.privacy_level == Some(audience),
                                audience.label(),
                            ),
                        );
                        if response.clicked() {
                            info.privacy_level = Some(audience);
                        }
                        if !allowed {
                            response.on_disabled_hover_text(
                                "Branded content requires Everyone or Friends.",
                            );
                        }
                    }
                }
            });

        ui.label("Allow interactions");
        ui.horizontal_wrapped(|ui| {
            for (disabled, setting, label) in [
                (
                    self.creator.comment_disabled,
                    &mut info.disable_comment,
                    "Comments",
                ),
                (self.creator.duet_disabled, &mut info.disable_duet, "Duet"),
                (
                    self.creator.stitch_disabled,
                    &mut info.disable_stitch,
                    "Stitch",
                ),
            ] {
                let mut allowed = !*setting;
                if ui
                    .add_enabled(!disabled, egui::Checkbox::new(&mut allowed, label))
                    .changed()
                {
                    *setting = !allowed;
                }
            }
        });

        ui.checkbox(&mut info.is_aigc, "Label as AI-generated content");
        ui.checkbox(&mut self.disclosure, "Disclose commercial content");
        if self.disclosure {
            ui.checkbox(&mut info.brand_organic_toggle, "Your brand");
            let can_brand = info
                .privacy_level
                .is_none_or(Audience::supports_branded_content);
            ui.add_enabled(
                can_brand,
                egui::Checkbox::new(&mut info.brand_content_toggle, "Branded content"),
            )
            .on_disabled_hover_text("Branded content requires Everyone or Friends.");
            if info.brand_content_toggle {
                ui.weak("TikTok will label this post as a paid partnership.");
            } else if info.brand_organic_toggle {
                ui.weak("TikTok will label this post as promotional content.");
            } else {
                ui.weak("Choose whose brand the video promotes.");
            }
        } else {
            info.brand_organic_toggle = false;
            info.brand_content_toggle = false;
        }

        if *info != before || self.disclosure != disclosure_before {
            self.consent = false;
        }
        if let Err(error) = self.post.validate(&self.creator) {
            ui.weak(error);
        }
        ui.weak("TikTok may take a few minutes to process the post.");
        ui.horizontal_wrapped(|ui| {
            ui.label("By posting, you agree to TikTok’s");
            if self.post.post_info.brand_content_toggle {
                ui.hyperlink_to(
                    "Branded Content Policy",
                    "https://www.tiktok.com/legal/page/global/bc-policy/en",
                );
                ui.label("and");
            }
            ui.hyperlink_to(
                "Music Usage Confirmation",
                "https://www.tiktok.com/legal/page/global/music-usage-confirmation/en",
            );
        });
        ui.checkbox(
            &mut self.consent,
            "I agree and want to publish this video to TikTok",
        );
    }

    pub fn ready(&self) -> bool {
        self.consent
            && (!self.disclosure
                || self.post.post_info.brand_content_toggle
                || self.post.post_info.brand_organic_toggle)
            && self.post.validate(&self.creator).is_ok()
    }

    pub fn send(self, video: &Path) -> Result<DirectSubmission> {
        if !self.ready() {
            return Err("Review and confirm the TikTok post first.".into());
        }
        let current = connected_account(&self.account.name)?;
        if current.session != self.account.session {
            return Err("The TikTok connection changed. Review the post again.".into());
        }
        let file = File::open(video).map_err(|_| "The selected video could not be opened.")?;
        if VideoVersion::read(&file)? != self.version {
            return Err("The video changed after preview. Review it again.".into());
        }
        let upload = send_file(video, file, &current, Some(&self.post))?;
        Ok(DirectSubmission {
            account: current,
            publish_id: upload.publish_id,
            transfer_warning: upload.transfer_warning,
        })
    }
}

fn media_command(tool: &str, path: &Path, arguments: &[&str]) -> Result<Output> {
    let mut command = Command::new(tool);
    command
        .args(["-v", "error", "-protocol_whitelist", "file,pipe", "-i"])
        .arg(path)
        .args(arguments)
        .stdin(std::process::Stdio::null());
    let output = command.output().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            "Install FFmpeg (ffmpeg and ffprobe) and run SyncLoad from a terminal where it is on PATH.".into()
        } else {
            format!("Could not start {tool} to read this video.")
        }
    })?;
    if !output.status.success() {
        return Err("Could not read this video with FFmpeg. Try an MP4 export.".into());
    }
    Ok(output)
}

#[derive(Clone)]
pub struct DirectSubmission {
    account: Account,
    pub publish_id: String,
    pub transfer_warning: Option<String>,
}

impl DirectSubmission {
    pub fn status(&self) -> Result<PostStatus> {
        platform::json(
            platform::response(
                client()?
                    .post(endpoint(&connector()?, "direct/status"))
                    .bearer_auth(&self.account.session)
                    .json(&StatusRequest {
                        publish_id: self.publish_id.clone(),
                    })
                    .timeout(Duration::from_secs(40))
                    .send(),
                "TikTok connector",
            )?,
            "TikTok post status",
        )
    }
}
