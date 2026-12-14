use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui::{self, Color32, Margin, Pos2, Rect, RichText, Shape, Stroke, Ui};
use rfd::FileDialog;

use crate::draft::Draft;
use crate::publish::{Outcome, Plan, Provider};
use crate::theme::{self, ACCENT, ERROR, MUTED};
use crate::{platform, tiktok, youtube};

enum Finished {
    Accounts {
        youtube: platform::Result<Option<String>>,
        tiktok: platform::Result<Option<String>>,
        google_ready: platform::Result<bool>,
    },
    Connected(Provider, String),
    Disconnected(Provider),
    Published(PathBuf, Vec<Outcome>),
}

struct Job {
    label: &'static str,
    result: Receiver<platform::Result<Finished>>,
}

struct Receipt {
    video: PathBuf,
    outcome: Outcome,
}

pub struct Destinations {
    youtube_name: Option<String>,
    tiktok_name: Option<String>,
    google_ready: bool,
    dialog: Option<Provider>,
    job: Option<Job>,
    error: Option<String>,
    review: Option<Plan>,
    receipts: Vec<Receipt>,
}

impl Destinations {
    pub fn new(ctx: &egui::Context) -> Self {
        let mut state = Self {
            youtube_name: None,
            tiktok_name: None,
            google_ready: false,
            dialog: None,
            job: None,
            error: None,
            review: None,
            receipts: Vec::new(),
        };
        state.start(ctx, "Reading account connections…", || {
            Ok(Finished::Accounts {
                youtube: youtube::account().map(|value| value.map(|account| account.name)),
                tiktok: tiktok::account().map(|value| value.map(|account| account.name)),
                google_ready: youtube::configured(),
            })
        });
        state
    }

    fn start(
        &mut self,
        ctx: &egui::Context,
        label: &'static str,
        work: impl FnOnce() -> platform::Result<Finished> + Send + 'static,
    ) {
        let (send, result) = mpsc::channel();
        let ctx = ctx.clone();
        self.error = None;
        self.job = Some(Job { label, result });
        std::thread::spawn(move || {
            let _ = send.send(work());
            ctx.request_repaint();
        });
    }

    pub fn poll(&mut self) {
        let Some(job) = &self.job else { return };
        let result = match job.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err("The background operation ended unexpectedly.".into())
            }
        };
        self.job = None;
        match result {
            Ok(Finished::Accounts {
                youtube,
                tiktok,
                google_ready,
            }) => {
                self.youtube_name = youtube.unwrap_or_else(|error| {
                    self.error = Some(error);
                    None
                });
                self.tiktok_name = tiktok.unwrap_or_else(|error| {
                    self.error = Some(error);
                    None
                });
                self.google_ready = google_ready.unwrap_or(false);
            }
            Ok(Finished::Connected(Provider::YouTube, name)) => self.youtube_name = Some(name),
            Ok(Finished::Connected(Provider::TikTok, name)) => self.tiktok_name = Some(name),
            Ok(Finished::Disconnected(Provider::YouTube)) => self.youtube_name = None,
            Ok(Finished::Disconnected(Provider::TikTok)) => self.tiktok_name = None,
            Ok(Finished::Published(video, outcomes)) => {
                for outcome in outcomes {
                    self.receipts.retain(|receipt| {
                        receipt.video != video
                            || receipt.outcome.provider != outcome.provider
                            || receipt.outcome.account != outcome.account
                    });
                    self.receipts.push(Receipt {
                        video: video.clone(),
                        outcome,
                    });
                }
            }
            Err(error) => self.error = Some(error),
        }
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    fn name(&self, provider: Provider) -> Option<&str> {
        match provider {
            Provider::YouTube => self.youtube_name.as_deref(),
            Provider::TikTok => self.tiktok_name.as_deref(),
        }
    }

    pub fn reviewing(&self) -> bool {
        self.review.is_some()
    }

    fn eligible_account(&self, video: &Path, provider: Provider) -> platform::Result<&str> {
        let account = self.name(provider).ok_or("Connect an account.")?;
        if self.receipts.iter().any(|receipt| {
            receipt.video == video
                && receipt.outcome.provider == provider
                && receipt.outcome.account == account
                && receipt.outcome.result.is_ok()
        }) {
            return Err("This video was already sent to this account.".into());
        }
        Ok(account)
    }

    pub fn publish_controls(&mut self, ui: &mut Ui, draft: &mut Draft) {
        let Some(video) = &draft.video else {
            ui.weak("Choose a video to continue.");
            return;
        };
        let mut settings = draft.publish_settings();
        let before = settings.clone();
        ui.add_enabled_ui(
            !self.busy() && self.dialog.is_none() && !self.reviewing(),
            |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut settings.schedule, false, "Upload now");
                    ui.selectable_value(&mut settings.schedule, true, "Schedule");
                });
                if settings.schedule {
                    ui.add_space(6.0);
                    let label = ui.label("Publish time (local time)");
                    ui.add(
                        egui::TextEdit::singleline(&mut settings.local_time)
                            .hint_text("YYYY-MM-DD HH:MM")
                            .desired_width(200.0)
                            .margin(Margin::symmetric(9, 7)),
                    )
                    .labelled_by(label.id);
                    ui.weak("YouTube uploads now and keeps the video private until this time.");
                }
                ui.add_space(8.0);
                let plan = Plan::new(
                    video,
                    draft,
                    &settings,
                    Provider::ALL.map(|provider| self.eligible_account(video, provider)),
                );
                plan.show_destinations(ui);
                if settings.schedule {
                    ui.hyperlink_to("Open TikTok Studio", tiktok::STUDIO);
                }
                ui.add_space(9.0);
                let label = if settings.schedule {
                    "Review schedule"
                } else {
                    "Review upload"
                };
                if theme::primary(ui, label, plan.ready(), [133.0, 36.0]).clicked() {
                    self.error = None;
                    self.review = Some(plan);
                }
            },
        );
        if settings != before {
            draft.publish = Some(settings);
        }

        for receipt in self
            .receipts
            .iter()
            .filter(|receipt| receipt.video == *video)
        {
            let outcome = &receipt.outcome;
            ui.separator();
            ui.label(theme::heading(
                &format!("{} · {}", outcome.provider.title(), outcome.account),
                14.0,
            ));
            match &outcome.result {
                Ok((message, link)) => {
                    ui.colored_label(ACCENT, message);
                    if let Some(link) = link {
                        ui.hyperlink_to("Open in YouTube Studio", link);
                    }
                }
                Err(error) => {
                    ui.colored_label(ERROR, error);
                }
            }
        }
        if self.dialog.is_none()
            && let Some(error) = &self.error
        {
            ui.colored_label(ERROR, error);
        }
    }

    pub fn review(&mut self, ctx: &egui::Context) -> bool {
        let Some(confirm) = self.review.as_ref().and_then(|plan| plan.review(ctx)) else {
            return false;
        };
        let plan = self.review.take().expect("the review is open");
        if !confirm {
            return false;
        }
        let label = if plan.schedule {
            "Uploading and scheduling…"
        } else {
            "Uploading video…"
        };
        self.start(ctx, label, move || {
            let (video, results) = plan.send();
            Ok(Finished::Published(video, results))
        });
        true
    }

    fn connect(&mut self, ctx: &egui::Context, provider: Provider) {
        self.start(ctx, "Complete sign-in in your browser…", move || {
            let name = match provider {
                Provider::YouTube => youtube::connect()?.name,
                Provider::TikTok => tiktok::connect()?.name,
            };
            Ok(Finished::Connected(provider, name))
        });
    }

    pub fn cards(&mut self, ui: &mut Ui, has_video: bool) {
        if self.dialog.is_none()
            && let Some(job) = &self.job
        {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(job.label);
            });
        }
        let heading = if has_video {
            "Publish to"
        } else {
            "Platform accounts"
        };
        ui.label(theme::heading(heading, 17.0));
        ui.add_space(5.0);
        ui.columns(2, |columns| {
            for (column, provider) in columns.iter_mut().zip(Provider::ALL) {
                theme::card(12).show(column, |ui| {
                    ui.set_min_width(ui.available_width());
                    let ((), clicked) = egui::Sides::new().height(34.0).show(
                        ui,
                        |ui| {
                            icon(ui, provider);
                            ui.vertical(|ui| {
                                ui.label(theme::heading(provider.title(), 14.0));
                                let name = self.name(provider).unwrap_or("Not connected");
                                ui.add(
                                    egui::Label::new(RichText::new(name).color(MUTED).size(12.0))
                                        .truncate(),
                                )
                                .on_hover_text(name);
                            });
                        },
                        |ui| {
                            let action = if self.name(provider).is_none() {
                                "Connect"
                            } else if has_video {
                                "Post settings"
                            } else {
                                "Manage"
                            };
                            ui.add_enabled(
                                !self.busy(),
                                egui::Button::new(action).min_size(egui::vec2(74.0, 32.0)),
                            )
                            .clicked()
                        },
                    );
                    if clicked {
                        self.dialog = Some(provider);
                        self.error = None;
                        if self.name(provider).is_none()
                            && (provider == Provider::TikTok || self.google_ready)
                        {
                            self.connect(ui.ctx(), provider);
                        }
                    }
                });
            }
        });
    }

    pub fn dialog(&mut self, ctx: &egui::Context, draft: &mut Draft, show_post: bool) -> bool {
        let Some(provider) = self.dialog else {
            return false;
        };
        let mut open = true;
        let mut save = false;
        egui::Window::new(theme::heading(provider.title(), 19.0))
            .id(egui::Id::unique("platform-options"))
            .default_size([
                535.0,
                (ctx.content_rect().height() - 125.0).clamp(320.0, 510.0),
            ])
            .max_height((ctx.content_rect().height() - 90.0).max(310.0))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .collapsible(false)
            .open(&mut open)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if let Some(job) = &self.job {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(job.label);
                            });
                        }
                        if let Some(error) = &self.error {
                            ui.colored_label(ERROR, error);
                        }
                        if let Some(name) = self.name(provider) {
                            ui.label(format!("Connected as {name}"));
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .add_enabled(!self.busy(), egui::Button::new("Reconnect"))
                                    .clicked()
                                {
                                    self.connect(ctx, provider);
                                }
                                if ui
                                    .add_enabled(!self.busy(), egui::Button::new("Disconnect"))
                                    .clicked()
                                {
                                    self.start(ctx, "Disconnecting account…", move || {
                                        match provider {
                                            Provider::YouTube => youtube::disconnect()?,
                                            Provider::TikTok => tiktok::disconnect()?,
                                        }
                                        Ok(Finished::Disconnected(provider))
                                    });
                                }
                                if self.error.is_some()
                                    && ui
                                        .add_enabled(
                                            !self.busy(),
                                            egui::Button::new("Forget on this device"),
                                        )
                                        .clicked()
                                {
                                    self.start(ctx, "Removing the local sign-in…", move || {
                                        match provider {
                                            Provider::YouTube => youtube::forget_account()?,
                                            Provider::TikTok => tiktok::forget_account()?,
                                        }
                                        Ok(Finished::Disconnected(provider))
                                    });
                                }
                            });
                        } else {
                            self.sign_in(ui, provider);
                        }

                        if show_post && let Some(video) = draft.video.clone() {
                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(6.0);
                            if let Some(account) = self.name(provider).map(str::to_owned)
                                && let Some(index) = self.receipts.iter().position(|receipt| {
                                    receipt.video == video
                                        && receipt.outcome.provider == provider
                                        && receipt.outcome.account == account
                                        && receipt.outcome.result.is_ok()
                                })
                                && ui
                                    .add_enabled(
                                        !self.busy(),
                                        egui::Button::new("Prepare another upload of this video"),
                                    )
                                    .clicked()
                            {
                                self.receipts.remove(index);
                            }
                            ui.add_enabled_ui(!self.busy(), |ui| {
                                match provider {
                                    Provider::YouTube => {
                                        let options =
                                            draft.youtube.get_or_insert_with(|| youtube::Options {
                                                title: draft.title.clone(),
                                                description: draft.caption.clone(),
                                                ..Default::default()
                                            });
                                        youtube_fields(ui, options);
                                    }
                                    Provider::TikTok => {
                                        let options =
                                            draft.tiktok.get_or_insert_with(|| tiktok::Options {
                                                caption: draft.caption.clone(),
                                                ..Default::default()
                                            });
                                        tiktok_fields(ui, options);
                                        ui.horizontal_wrapped(|ui| {
                                            if ui.button("Copy caption").clicked() {
                                                ctx.copy_text(options.caption.clone());
                                            }
                                            if ui.button("Copy video path").clicked() {
                                                ctx.copy_text(video.display().to_string());
                                            }
                                            if ui.button("Open TikTok Studio").clicked() {
                                                self.error = platform::open(tiktok::STUDIO).err();
                                            }
                                        });
                                    }
                                }
                                save =
                                    theme::primary(ui, "Save post settings", true, [138.0, 36.0])
                                        .clicked();
                            });
                        }
                    });
            });
        if !open || save {
            self.dialog = None;
        }
        save
    }

    fn sign_in(&mut self, ui: &mut Ui, provider: Provider) {
        let ctx = ui.ctx().clone();
        match provider {
            Provider::YouTube => {
                if self.google_ready {
                    if theme::primary(ui, "Connect YouTube", !self.busy(), [126.0, 36.0]).clicked()
                    {
                        self.connect(&ctx, provider);
                    }
                } else {
                    ui.label(
                        "Set up a Google OAuth Desktop app client with YouTube Data API enabled.",
                    );
                    ui.hyperlink_to(
                        "Google Cloud credentials",
                        "https://console.cloud.google.com/apis/credentials",
                    );
                }
                if ui
                    .add_enabled(!self.busy(), egui::Button::new("Import Google OAuth JSON…"))
                    .clicked()
                    && let Some(path) = FileDialog::new()
                        .add_filter("Google OAuth JSON", &["json"])
                        .pick_file()
                {
                    match youtube::import_client(&path) {
                        Ok(()) => {
                            self.google_ready = true;
                            self.connect(&ctx, provider);
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
            }
            Provider::TikTok => {
                ui.label("In-app sign-in uses the SyncLoad TikTok connector. You can also finish a post in TikTok Studio.");
                ui.horizontal_wrapped(|ui| {
                    if theme::primary(ui, "Connect TikTok", !self.busy(), [126.0, 36.0]).clicked() {
                        self.connect(&ctx, provider);
                    }
                    if ui.button("Open TikTok Studio").clicked() {
                        self.error = platform::open(tiktok::STUDIO).err();
                    }
                });
            }
        }
    }
}

fn field(ui: &mut Ui, label: &str, value: &mut String, rows: usize) {
    let label = ui.label(label);
    let edit = if rows > 1 {
        egui::TextEdit::multiline(value).desired_rows(rows)
    } else {
        egui::TextEdit::singleline(value)
    };
    ui.add(
        edit.desired_width(f32::INFINITY)
            .margin(Margin::symmetric(9, 7)),
    )
    .labelled_by(label.id);
    ui.add_space(5.0);
}

fn youtube_fields(ui: &mut Ui, options: &mut youtube::Options) {
    field(ui, "Title", &mut options.title, 1);
    field(ui, "Description", &mut options.description, 4);
    field(ui, "Tags (comma-separated)", &mut options.tags, 1);
    let categories = [
        ("22", "People & Blogs"),
        ("1", "Film & Animation"),
        ("2", "Autos & Vehicles"),
        ("10", "Music"),
        ("15", "Pets & Animals"),
        ("17", "Sports"),
        ("19", "Travel & Events"),
        ("20", "Gaming"),
        ("23", "Comedy"),
        ("24", "Entertainment"),
        ("25", "News & Politics"),
        ("26", "Howto & Style"),
        ("27", "Education"),
        ("28", "Science & Technology"),
        ("29", "Nonprofits & Activism"),
    ];
    if options.category.is_empty() {
        options.category = "22".into();
    }
    let category = categories
        .iter()
        .find(|(id, _)| *id == options.category)
        .map_or("People & Blogs", |(_, label)| *label);
    ui.horizontal_wrapped(|ui| {
        ui.label("Category");
        egui::ComboBox::from_id_salt("youtube-category")
            .selected_text(category)
            .show_ui(ui, |ui| {
                for (id, label) in categories {
                    ui.selectable_value(&mut options.category, id.to_owned(), label);
                }
            });
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Made for kids?");
        ui.radio_value(&mut options.audience, Some(true), "Yes");
        ui.radio_value(&mut options.audience, Some(false), "No");
    });
    ui.horizontal_wrapped(|ui| {
        if ui.button("Choose thumbnail…").clicked()
            && let Some(path) = FileDialog::new()
                .add_filter("Thumbnail image", &["jpg", "jpeg", "png"])
                .pick_file()
        {
            options.thumbnail = Some(path);
        }
        if let Some(path) = &options.thumbnail {
            ui.label(
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy(),
            );
            if ui.button("Remove").clicked() {
                options.thumbnail = None;
            }
        }
    });
    ui.checkbox(&mut options.paid_promotion, "Contains paid promotion");
    ui.checkbox(
        &mut options.synthetic_media,
        "Contains altered or synthetic content",
    );
    ui.horizontal_wrapped(|ui| {
        ui.label("Visibility for Upload now");
        for visibility in [
            youtube::Visibility::Private,
            youtube::Visibility::Unlisted,
            youtube::Visibility::Public,
        ] {
            ui.radio_value(&mut options.visibility, visibility, visibility.label());
        }
    });
    ui.add_space(8.0);
}

fn tiktok_fields(ui: &mut Ui, options: &mut tiktok::Options) {
    field(ui, "TikTok caption", &mut options.caption, 4);
    ui.checkbox(
        &mut options.include_without_caption,
        "Include if the caption is empty",
    );
    field(
        ui,
        "Cover timestamp note (for example 0:03)",
        &mut options.cover_time,
        1,
    );
    field(
        ui,
        "Planned publish time (optional)",
        &mut options.preferred_time,
        1,
    );
    ui.weak("Inbox sends the video. Add the caption, choose a cover, and publish or schedule in TikTok.");
    ui.add_space(8.0);
}

fn icon(ui: &mut Ui, provider: Provider) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::hover());
    let painter = ui.painter();
    let center = rect.center();
    match provider {
        Provider::YouTube => {
            painter.rect_filled(
                Rect::from_center_size(center, egui::vec2(28.0, 20.0)),
                6,
                Color32::from_rgb(232, 31, 48),
            );
            painter.add(Shape::convex_polygon(
                vec![
                    center + egui::vec2(-3.5, -4.5),
                    center + egui::vec2(5.5, 0.0),
                    center + egui::vec2(-3.5, 4.5),
                ],
                Color32::WHITE,
                Stroke::NONE,
            ));
        }
        Provider::TikTok => {
            painter.rect_filled(rect, 8, Color32::from_rgb(11, 15, 17));
            let note = |offset: Pos2, color| {
                painter.circle_filled(offset + egui::vec2(-4.0, 5.0), 3.4, color);
                painter.add(Shape::line(
                    vec![
                        offset + egui::vec2(-0.8, 5.0),
                        offset + egui::vec2(-0.8, -7.0),
                        offset + egui::vec2(2.4, -3.1),
                        offset + egui::vec2(6.8, -2.4),
                    ],
                    Stroke::new(2.6, color),
                ));
            };
            note(
                center + egui::vec2(-1.1, -0.7),
                Color32::from_rgb(37, 244, 238),
            );
            note(
                center + egui::vec2(1.1, 0.7),
                Color32::from_rgb(254, 44, 85),
            );
            note(center, Color32::WHITE);
        }
    }
}
