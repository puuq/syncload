use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local, Utc};
use eframe::egui::{self, RichText, Ui};

use crate::draft::{Draft, PublishSettings};
use crate::platform::Result;
use crate::theme::{self, ACCENT, MUTED};
use crate::{tiktok, youtube};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    YouTube,
    TikTok,
}

impl Provider {
    pub const ALL: [Self; 2] = [Self::YouTube, Self::TikTok];

    pub fn title(self) -> &'static str {
        match self {
            Self::YouTube => "YouTube",
            Self::TikTok => "TikTok",
        }
    }
}

enum Delivery {
    YouTube {
        options: Box<youtube::Options>,
        time: Option<DateTime<Utc>>,
    },
    TikTokInbox,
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
            Delivery::TikTokInbox => "Send to inbox. Finish the post in TikTok.".into(),
        }
    }

    fn send(self, provider: Provider, video: &Path) -> Outcome {
        let result = match self.delivery {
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
            result,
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
    pub result: Result<(String, Option<String>)>,
}

pub struct Plan {
    pub video: PathBuf,
    pub schedule: bool,
    targets: [(Provider, Result<Target>); 2],
}

impl Plan {
    pub fn new(
        video: &Path,
        draft: &Draft,
        settings: &PublishSettings,
        [youtube_account, tiktok_account]: [Result<&str>; 2],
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
                delivery: Delivery::TikTokInbox,
            })
        })();
        Self {
            video: video.to_owned(),
            schedule: settings.schedule,
            targets: [(Provider::YouTube, youtube), (Provider::TikTok, tiktok)],
        }
    }

    pub fn ready(&self) -> bool {
        self.targets.iter().any(|(_, target)| target.is_ok())
    }

    pub fn show_destinations(&self, ui: &mut Ui) {
        // List the confirmed targets first so the actual effect is easy to scan.
        for (provider, target) in &self.targets {
            if let Ok(target) = target {
                ui.label(
                    RichText::new(format!("{} · {}", provider.title(), target.account))
                        .color(ACCENT),
                );
                ui.label(RichText::new(target.description()).color(MUTED).size(12.0));
            }
        }
        for (provider, target) in &self.targets {
            if let Err(reason) = target {
                ui.label(
                    RichText::new(format!("{} skipped · {reason}", provider.title()))
                        .color(MUTED)
                        .size(12.0),
                );
            }
        }
    }

    pub fn review(&self, ctx: &egui::Context) -> Option<bool> {
        let response = egui::Modal::new(egui::Id::unique("publish-review"))
            .frame(theme::card(22))
            .show(ctx, |ui| {
                ui.set_width(455.0);
                let heading = if self.schedule {
                    "Confirm schedule"
                } else {
                    "Confirm upload"
                };
                ui.label(theme::heading(heading, 24.0));
                let filename = self
                    .video
                    .file_name()
                    .unwrap_or(self.video.as_os_str())
                    .to_string_lossy();
                ui.label(RichText::new(filename).color(MUTED));
                ui.add_space(12.0);
                self.show_destinations(ui);
                ui.add_space(16.0);
                ui.weak("Keep SyncLoad open until the upload finishes.");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let cancel = ui.button("Cancel").clicked();
                    let label = if self.schedule {
                        "Upload and schedule"
                    } else {
                        "Confirm upload"
                    };
                    let confirm = theme::primary(ui, label, true, [142.0, 36.0]).clicked();
                    if confirm {
                        Some(true)
                    } else if cancel {
                        Some(false)
                    } else {
                        None
                    }
                })
                .inner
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

        let plan = Plan::new(&video, &draft, &settings, [Ok("Channel"), Ok("Creator")]);
        assert!(plan.targets[0].1.is_ok());
        assert!(plan.targets[1].1.is_err());

        draft.tiktok.as_mut().unwrap().include_without_caption = true;
        let plan = Plan::new(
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
        let plan = Plan::new(&video, &draft, &settings, [Ok("Channel"), Ok("Creator")]);
        assert!(!plan.ready());

        settings.local_time = (Local::now() + chrono::TimeDelta::hours(24))
            .format("%Y-%m-%d %H:%M")
            .to_string();
        let plan = Plan::new(&video, &draft, &settings, [Ok("Channel"), Ok("Creator")]);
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
