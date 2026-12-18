use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local, Utc};
use eframe::egui::{self, RichText, Ui};

use crate::draft::{Draft, PublishSettings};
use crate::platform::Result;
use crate::theme::{self, ACCENT, MUTED};
use crate::{meta, tiktok, youtube};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    YouTube,
    TikTok,
    Meta(meta::Service),
}

impl Provider {
    pub const ALL: [Self; 4] = [
        Self::YouTube,
        Self::TikTok,
        Self::Meta(meta::Service::Instagram),
        Self::Meta(meta::Service::Facebook),
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::YouTube => "YouTube",
            Self::TikTok => "TikTok",
            Self::Meta(meta::Service::Instagram) => "Instagram",
            Self::Meta(meta::Service::Facebook) => "Facebook",
        }
    }
}

enum Delivery {
    YouTube {
        options: Box<youtube::Options>,
        time: Option<DateTime<Utc>>,
    },
    MetaReel {
        service: meta::Service,
        profile: meta::Profile,
        options: meta::Options,
        time: Option<DateTime<Utc>>,
    },
    TikTokInbox,
    TikTokDirect {
        caption: String,
        review: Option<Box<tiktok::DirectReview>>,
    },
}

struct Target {
    account: String,
    delivery: Delivery,
}

impl Target {
    fn description(&self) -> String {
        match &self.delivery {
            Delivery::YouTube {
                options,
                time: Some(time),
            } => {
                format!(
                    "{} · Scheduled for {}",
                    options.title.trim(),
                    local_time(*time)
                )
            }
            Delivery::YouTube { options, .. } => {
                format!(
                    "{} · {} upload",
                    options.title.trim(),
                    options.visibility.label()
                )
            }
            Delivery::MetaReel {
                service,
                options,
                time,
                ..
            } => {
                let timing = match time {
                    Some(time) => format!("Schedule Reel for {}", local_time(*time)),
                    None => "Publish Reel now".to_owned(),
                };
                let audience = match service {
                    meta::Service::Facebook => "Public on the Facebook Page",
                    meta::Service::Instagram => "Uses the Instagram account’s audience",
                };
                if options.caption.trim().is_empty() {
                    format!("{timing} · {audience}")
                } else {
                    format!(
                        "{timing} · {audience}
{}",
                        options.caption.trim()
                    )
                }
            }
            Delivery::TikTokInbox if tiktok::uses_hosted_connector() => {
                "Send through SyncLoad’s connector to your inbox. Finish the post in TikTok.".into()
            }
            Delivery::TikTokInbox => "Send to inbox. Finish the post in TikTok.".into(),
            Delivery::TikTokDirect { .. } => {
                "Publish to your profile. Choose the audience in review.".into()
            }
        }
    }

    fn send(self, provider: Provider, video: &Path) -> Outcome {
        let account_id = match &self.delivery {
            Delivery::MetaReel { profile, .. } => Some(profile.id.clone()),
            _ => None,
        };
        let result = match self.delivery {
            Delivery::MetaReel { service, profile, options, time } => {
                meta::publish(service, &profile, video, &options, time).map(|message| (message, None))
            }
            Delivery::TikTokDirect { review, .. } => {
                match review.ok_or("Review the TikTok post first.".to_owned())
                    .and_then(|review| review.send(video))
                {
                    Ok(submission) => {
                        let mut status = submission.status();
                        for _ in 0..2 {
                            if !matches!(&status, Ok(value) if value.status.starts_with("PROCESSING_")) {
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_secs(2));
                            status = submission.status();
                        }
                        return Outcome::direct_status(self.account, submission, status);
                    }
                    Err(error) => Err(error),
                }
            }
            Delivery::YouTube { options, time } => {
                youtube::upload(video, &options, time, &self.account).map(|upload| {
                    let message = match (time, upload.scheduled) {
                        (Some(time), true) => format!("Scheduled for {}.", local_time(time)),
                        (Some(_), false) => "Uploaded as private.".into(),
                        (None, _) => "Uploaded to YouTube.".into(),
                    };
                    let message = match upload.warning {
                        Some(warning) => format!("{message} {warning}"),
                        None => message,
                    };
                    let link = format!("https://studio.youtube.com/video/{}/edit", upload.id);
                    (message, Some(link))
                })
            }
            Delivery::TikTokInbox => tiktok::upload(video, &self.account).map(|upload| {
                (format!("Video sent. Open your TikTok inbox notification after processing. Upload ID: {}", upload.publish_id), None)
            }),
        };
        Outcome {
            provider,
            account: self.account,
            account_id,
            result,
            pending: None,
        }
    }
}

fn local_time(time: DateTime<Utc>) -> String {
    time.with_timezone(&Local)
        .format("%b %-d, %Y at %H:%M %Z")
        .to_string()
}

pub struct Outcome {
    pub provider: Provider,
    pub account: String,
    pub account_id: Option<String>,
    pub result: Result<(String, Option<String>)>,
    pub pending: Option<tiktok::DirectSubmission>,
}

impl Outcome {
    pub fn check_tiktok(account: String, ticket: tiktok::DirectSubmission) -> Self {
        let status = ticket.status();
        Self::direct_status(account, ticket, status)
    }

    fn direct_status(
        account: String,
        ticket: tiktok::DirectSubmission,
        status: Result<crate::tiktok_direct::PostStatus>,
    ) -> Self {
        let id = &ticket.publish_id;
        let (result, pending) = match status {
            Ok(status) if status.status == "PUBLISH_COMPLETE" => (
                Ok((format!("Published to TikTok. Publish ID {id}."), None)),
                None,
            ),
            Ok(status) if status.status == "FAILED" => {
                let reason = status
                    .fail_reason
                    .unwrap_or_else(|| "No reason provided".into());
                (
                    Err(format!(
                        "TikTok could not publish the video. {reason}. Publish ID {id}."
                    )),
                    None,
                )
            }
            status => {
                let detail = match status {
                    Ok(status) => format!(
                        "TikTok status {}.",
                        status.status.replace('_', " ").to_lowercase()
                    ),
                    Err(error) => format!("Could not check TikTok status. {error}"),
                };
                let transfer = ticket
                    .transfer_warning
                    .as_deref()
                    .unwrap_or("TikTok received the upload.");
                let message = format!("{transfer} {detail} Publish ID {id}.");
                (Ok((message, None)), Some(ticket))
            }
        };
        Self {
            provider: Provider::TikTok,
            account,
            account_id: None,
            result,
            pending,
        }
    }
}

pub struct Plan {
    pub video: PathBuf,
    pub schedule: bool,
    targets: [(Provider, Result<Target>); 4],
}

impl Plan {
    pub fn new(
        video: &Path,
        draft: &Draft,
        settings: &PublishSettings,
        [youtube_account, tiktok_account]: [Result<&str>; 2],
        [instagram_account, facebook_account]: [Result<&meta::Profile>; 2],
    ) -> Self {
        let size = fs::metadata(video)
            .map_err(|_| "The selected video could not be opened.".to_owned())
            .and_then(|file| {
                if file.is_file() && file.len() > 0 {
                    Ok(file.len())
                } else {
                    Err("Choose a video file that contains data.".into())
                }
            });
        let youtube = (|| {
            let account = youtube_account?;
            size.as_ref().map_err(Clone::clone)?;
            let options = draft.youtube.as_ref().ok_or("Set up the YouTube post.")?;
            youtube::validate_options(options)?;
            let time = settings
                .schedule
                .then(|| youtube::publish_time(&settings.local_time))
                .transpose()?;
            Ok(Target {
                account: account.to_owned(),
                delivery: Delivery::YouTube {
                    options: Box::new(options.clone()),
                    time,
                },
            })
        })();
        let tiktok = (|| {
            if settings.schedule {
                return Err("Schedule in TikTok Studio.".into());
            }
            let account = tiktok_account?;
            let size = *size.as_ref().map_err(Clone::clone)?;
            let options = draft.tiktok.as_ref().ok_or("Set up the TikTok post.")?;
            if options.caption.trim().is_empty() && !options.include_without_caption {
                return Err("Add a caption or allow an upload without one.".into());
            }
            tiktok::validate_video(video, size)?;
            Ok(Target {
                account: account.to_owned(),
                delivery: if options.direct {
                    Delivery::TikTokDirect {
                        caption: options.caption.clone(),
                        review: None,
                    }
                } else {
                    Delivery::TikTokInbox
                },
            })
        })();
        let meta_target =
            |service, options: Option<&meta::Options>, account: Result<&meta::Profile>| {
                let options = options
                    .filter(|options| options.include)
                    .ok_or("Enable this destination in Post settings.")?;
                let account = account?;
                size.as_ref().map_err(Clone::clone)?;
                meta::validate_video(service, video, options)?;
                let time = if settings.schedule {
                    if service == meta::Service::Instagram {
                        return Err("Schedule Instagram Reels in Meta Business Suite.".into());
                    }
                    let time = youtube::publish_time(&settings.local_time)?;
                    meta::validate_schedule(time)?;
                    Some(time)
                } else {
                    None
                };
                Ok(Target {
                    account: account.name.clone(),
                    delivery: Delivery::MetaReel {
                        service,
                        profile: account.clone(),
                        options: options.clone(),
                        time,
                    },
                })
            };
        let instagram = meta_target(
            meta::Service::Instagram,
            draft.instagram.as_ref(),
            instagram_account,
        );
        let facebook = meta_target(
            meta::Service::Facebook,
            draft.facebook.as_ref(),
            facebook_account,
        );
        Self {
            video: video.to_owned(),
            schedule: settings.schedule,
            targets: [
                (Provider::YouTube, youtube),
                (Provider::TikTok, tiktok),
                (Provider::Meta(meta::Service::Facebook), facebook),
                (Provider::Meta(meta::Service::Instagram), instagram),
            ],
        }
    }

    pub fn ready(&self) -> bool {
        self.targets.iter().any(|(_, target)| target.is_ok())
    }

    pub fn needs_tiktok_review(&self) -> bool {
        matches!(
            &self.targets[1].1,
            Ok(Target {
                delivery: Delivery::TikTokDirect { .. },
                ..
            })
        )
    }

    pub fn prepare(mut self, ctx: &egui::Context) -> Result<Self> {
        if let Ok(target) = &mut self.targets[1].1
            && let Delivery::TikTokDirect { caption, review } = &mut target.delivery
        {
            *review = Some(Box::new(tiktok::DirectReview::prepare(
                ctx,
                &self.video,
                &target.account,
                std::mem::take(caption),
            )?));
        }
        Ok(self)
    }

    pub fn show_destinations(&self, ui: &mut Ui) {
        for (provider, target) in &self.targets {
            if let Ok(target) = target {
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(
                        RichText::new(format!("{} · {}", provider.title(), target.account))
                            .color(ACCENT),
                    );
                    ui.weak(target.description());
                });
            }
        }
        for (provider, target) in &self.targets {
            if let Err(reason) = target {
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(theme::heading(
                        &format!("{} skipped", provider.title()),
                        13.0,
                    ));
                    ui.weak(reason.as_str());
                });
            }
        }
    }

    pub fn review(&mut self, ctx: &egui::Context) -> Option<bool> {
        let heading = if self.schedule {
            "Confirm schedule"
        } else {
            "Confirm upload"
        };
        let response = theme::dialog(ctx, "publish-review", heading, 470.0, |ui| {
            theme::dialog_body(ui, |ui| {
                let filename = self
                    .video
                    .file_name()
                    .unwrap_or(self.video.as_os_str())
                    .to_string_lossy();
                ui.add(egui::Label::new(RichText::new(filename).color(MUTED)).truncate())
                    .on_hover_text(self.video.display().to_string());
                ui.add_space(6.0);
                ui.label(theme::heading("Destinations", 16.0));
                self.show_destinations(ui);
                ui.add_space(4.0);
                if let Ok(Target {
                    delivery:
                        Delivery::TikTokDirect {
                            review: Some(review),
                            ..
                        },
                    ..
                }) = &mut self.targets[1].1
                {
                    ui.separator();
                    review.show(ui);
                }
                ui.weak("Keep SyncLoad open until the upload finishes.");
            });
            theme::dialog_actions(ui, |ui| {
                let (label, enabled) = match &self.targets[1].1 {
                    Ok(Target {
                        delivery: Delivery::TikTokDirect { review, .. },
                        ..
                    }) => {
                        let label = if self.targets.iter().any(|(provider, target)| {
                            *provider != Provider::TikTok && target.is_ok()
                        }) {
                            "Confirm upload and publish"
                        } else {
                            "Publish to TikTok"
                        };
                        (label, review.as_ref().is_some_and(|review| review.ready()))
                    }
                    _ if self.schedule => ("Upload and schedule", true),
                    _ if self.targets[2..].iter().any(|(_, target)| target.is_ok()) => {
                        ("Confirm upload and publish", true)
                    }
                    _ => ("Confirm upload", true),
                };
                let confirm = theme::primary(ui, label, enabled, [150.0, 38.0]).clicked();
                let cancel = ui.button("Cancel").clicked();
                if confirm {
                    Some(true)
                } else if cancel {
                    Some(false)
                } else {
                    None
                }
            })
        });
        response
            .inner
            .or_else(|| response.should_close().then_some(false))
    }

    pub fn send(self) -> (PathBuf, Vec<Outcome>) {
        let results = self
            .targets
            .into_iter()
            .filter_map(|(provider, target)| {
                target.ok().map(|target| target.send(provider, &self.video))
            })
            .collect();
        (self.video, results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan_without_meta(
        video: &Path,
        draft: &Draft,
        settings: &PublishSettings,
        accounts: [Result<&str>; 2],
    ) -> Plan {
        Plan::new(
            video,
            draft,
            settings,
            accounts,
            [
                Err("Connect Instagram.".into()),
                Err("Connect Facebook.".into()),
            ],
        )
    }

    #[test]
    fn requires_a_connection_and_ready_settings_for_each_platform() -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let video = directory.path().join("test.mp4");
        fs::write(&video, b"local fixture")?;
        let mut draft = Draft {
            youtube: Some(youtube::Options {
                title: "Video title".into(),
                audience: Some(false),
                ..Default::default()
            }),
            tiktok: Some(tiktok::Options::default()),
            ..Default::default()
        };
        let settings = PublishSettings::default();

        let plan = plan_without_meta(&video, &draft, &settings, [Ok("Channel"), Ok("Creator")]);
        assert!(plan.targets[0].1.is_ok());
        assert!(plan.targets[1].1.is_err());

        draft.tiktok.as_mut().unwrap().include_without_caption = true;
        let plan = plan_without_meta(
            &video,
            &draft,
            &settings,
            [Err("Connect an account.".into()), Ok("Creator")],
        );
        assert!(plan.targets[0].1.is_err());
        assert!(plan.targets[1].1.is_ok());
        Ok(())
    }

    #[test]
    fn scheduling_excludes_tiktok_and_rejects_past_times() -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let video = directory.path().join("test.mp4");
        fs::write(&video, b"local fixture")?;
        let draft = Draft {
            youtube: Some(youtube::Options {
                title: "Video title".into(),
                audience: Some(false),
                ..Default::default()
            }),
            tiktok: Some(tiktok::Options {
                caption: "A caption".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut settings = PublishSettings {
            schedule: true,
            local_time: "2000-01-01 12:00".into(),
        };
        let plan = plan_without_meta(&video, &draft, &settings, [Ok("Channel"), Ok("Creator")]);
        assert!(!plan.ready());

        settings.local_time = (Local::now() + chrono::TimeDelta::hours(24))
            .format("%Y-%m-%d %H:%M")
            .to_string();
        let plan = plan_without_meta(&video, &draft, &settings, [Ok("Channel"), Ok("Creator")]);
        assert!(matches!(
            &plan.targets[0].1,
            Ok(Target {
                delivery: Delivery::YouTube { time: Some(_), .. },
                ..
            })
        ));
        assert!(plan.targets[1].1.is_err());
        Ok(())
    }
}
