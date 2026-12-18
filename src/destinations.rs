use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use directories::UserDirs;
use eframe::egui::{self, Align, Color32, Layout, Margin, Rect, RichText, Shape, Stroke, Ui};
use rfd::FileDialog;

use crate::draft::Draft;
use crate::publish::{Outcome, Plan, Provider};
use crate::theme::{self, ACCENT, BORDER, ERROR, INPUT, TEXT};
use crate::{meta, platform, tiktok, youtube};

enum Finished {
    Accounts {
        youtube: platform::Result<Option<String>>,
        tiktok: platform::Result<Option<String>>,
        google_ready: platform::Result<bool>,
        meta_profiles: [platform::Result<Option<meta::Profile>>; 2],
    },
    Connected(Provider, String),
    MetaConnected(meta::Service, meta::Profile),
    Disconnected(Provider),
    Prepared(Plan),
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
    tiktok_icon: egui::TextureHandle,
    google_ready: bool,
    meta_profiles: [Option<meta::Profile>; 2],
    meta_id: String,
    meta_token: String,
    connection_setup: Option<Provider>,
    dialog: Option<Provider>,
    job: Option<Job>,
    error: Option<String>,
    review: Option<Plan>,
    receipts: Vec<Receipt>,
}

impl Destinations {
    pub fn new(ctx: &egui::Context) -> Self {
        // Black square icon from TikTok's official developer asset pack.
        let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/tiktok-icon.png"))
            .expect("the bundled TikTok icon must be a valid PNG");
        let tiktok_icon = ctx.load_texture(
            "tiktok-icon",
            egui::ColorImage::from_rgba_unmultiplied(
                [icon.width as usize, icon.height as usize],
                &icon.rgba,
            ),
            egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
        );
        let mut state = Self {
            youtube_name: None,
            tiktok_name: None,
            tiktok_icon,
            google_ready: false,
            meta_profiles: [None, None],
            meta_id: String::new(),
            meta_token: String::new(),
            connection_setup: None,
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
                meta_profiles: meta::Service::ALL.map(meta::profile),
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
                meta_profiles,
            }) => {
                self.youtube_name = youtube.unwrap_or_else(|error| {
                    self.error = Some(error);
                    None
                });
                self.tiktok_name = tiktok.unwrap_or_else(|error| {
                    self.error = Some(error);
                    None
                });
                self.google_ready = google_ready.unwrap_or_else(|error| {
                    self.error = Some(error);
                    false
                });
                self.meta_profiles = meta_profiles.map(|profile| {
                    profile.unwrap_or_else(|error| {
                        self.error = Some(error);
                        None
                    })
                });
            }
            Ok(Finished::Connected(provider, name)) => {
                match provider {
                    Provider::YouTube => self.youtube_name = Some(name),
                    Provider::TikTok => self.tiktok_name = Some(name),
                    Provider::Meta(_) => unreachable!("Meta connections have account IDs"),
                }
                self.connection_setup = None;
            }
            Ok(Finished::MetaConnected(service, profile)) => {
                self.meta_id = profile.id.clone();
                self.meta_profiles[service.index()] = Some(profile);
            }
            Ok(Finished::Disconnected(provider)) => {
                match provider {
                    Provider::YouTube => self.youtube_name = None,
                    Provider::TikTok => self.tiktok_name = None,
                    Provider::Meta(service) => self.meta_profiles[service.index()] = None,
                }
                self.dialog = None;
            }
            Ok(Finished::Prepared(plan)) => self.review = Some(plan),
            Ok(Finished::Published(video, outcomes)) => {
                for outcome in outcomes {
                    self.receipts.retain(|receipt| {
                        receipt.video != video
                            || receipt.outcome.provider != outcome.provider
                            || match &outcome.account_id {
                                Some(id) => receipt.outcome.account_id.as_ref() != Some(id),
                                None => receipt.outcome.account != outcome.account,
                            }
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
            Provider::Meta(service) => self.meta_profiles[service.index()]
                .as_ref()
                .map(|profile| profile.name.as_str()),
        }
    }

    pub fn modal_open(&self) -> bool {
        self.review.is_some() || self.connection_setup.is_some() || self.dialog.is_some()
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

    fn eligible_meta_profile(
        &self,
        video: &Path,
        service: meta::Service,
    ) -> platform::Result<&meta::Profile> {
        let profile = self.meta_profiles[service.index()]
            .as_ref()
            .ok_or("Connect a Meta account for direct publishing.")?;
        if self.receipts.iter().any(|receipt| {
            receipt.video == video
                && receipt.outcome.provider == Provider::Meta(service)
                && receipt.outcome.account_id.as_ref() == Some(&profile.id)
                && receipt.outcome.result.is_ok()
        }) {
            return Err("This video was already sent to this destination.".into());
        }
        Ok(profile)
    }

    pub fn publish_controls(&mut self, ui: &mut Ui, draft: &mut Draft) {
        let Some(video) = &draft.video else {
            ui.weak("Choose a video to continue.");
            return;
        };
        let mut settings = draft.publish_settings();
        let before = settings.clone();
        ui.add_enabled_ui(!self.busy() && !self.modal_open(), |ui| {
            ui.horizontal_wrapped(|ui| {
                for (schedule, label) in [(false, "Upload now"), (true, "Schedule")] {
                    if ui
                        .add(egui::Button::new(label).selected(settings.schedule == schedule))
                        .clicked()
                    {
                        settings.schedule = schedule;
                    }
                }
            });
            if settings.schedule {
                ui.add_space(4.0);
                let label = ui.label("Publish time (local time)");
                ui.add(
                    egui::TextEdit::singleline(&mut settings.local_time)
                        .hint_text("YYYY-MM-DD HH:MM")
                        .desired_width(216.0)
                        .margin(Margin::symmetric(11, 9)),
                )
                .labelled_by(label.id);
                ui.weak("YouTube uploads now and keeps the video private until this time.");
            }
            ui.add_space(5.0);
            ui.separator();
            ui.add_space(4.0);
            let plan = Plan::new(
                video,
                draft,
                &settings,
                [Provider::YouTube, Provider::TikTok]
                    .map(|provider| self.eligible_account(video, provider)),
                meta::Service::ALL.map(|service| self.eligible_meta_profile(video, service)),
            );
            let label = if settings.schedule {
                "Review schedule"
            } else {
                "Review upload"
            };
            plan.show_destinations(ui);
            if settings.schedule {
                ui.horizontal_wrapped(|ui| {
                    ui.hyperlink_to("TikTok Studio", tiktok::STUDIO);
                    ui.hyperlink_to("Meta Business Suite", meta::BUSINESS_SUITE);
                });
            }
            ui.add_space(6.0);
            if theme::primary(ui, label, plan.ready(), [147.0, 40.0]).clicked() {
                self.error = None;
                if plan.needs_tiktok_review() {
                    let ctx = ui.ctx().clone();
                    self.start(ui.ctx(), "Preparing TikTok post preview…", move || {
                        plan.prepare(&ctx).map(Finished::Prepared)
                    });
                } else {
                    self.review = Some(plan);
                }
            }
        });
        if settings != before {
            draft.publish = Some(settings);
        }

        let mut status_check = None;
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
                    if let Some(ticket) = &outcome.pending
                        && ui
                            .add_enabled(
                                !self.busy() && !self.modal_open(),
                                egui::Button::new("Check TikTok status"),
                            )
                            .clicked()
                    {
                        status_check = Some((outcome.account.clone(), ticket.clone()));
                    }
                }
                Err(error) => {
                    ui.colored_label(ERROR, error);
                }
            }
        }
        if let Some((account, ticket)) = status_check {
            let video = video.clone();
            self.start(ui.ctx(), "Checking TikTok post status…", move || {
                Ok(Finished::Published(
                    video,
                    vec![Outcome::check_tiktok(account, ticket)],
                ))
            });
        }
    }

    pub fn review(&mut self, ctx: &egui::Context) -> bool {
        let Some(confirm) = self.review.as_mut().and_then(|plan| plan.review(ctx)) else {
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
        if let Provider::Meta(service) = provider {
            self.meta_id = self.meta_profiles[service.index()]
                .as_ref()
                .map_or_else(String::new, |profile| profile.id.clone());
            self.meta_token.clear();
            self.dialog = Some(provider);
            self.error = None;
            return;
        }
        self.dialog = None;
        self.error = None;
        let needs_setup = match provider {
            Provider::YouTube => {
                !self.google_ready
                    || (!youtube::distributed_client() && self.youtube_name.is_none())
            }
            Provider::TikTok => !tiktok::uses_hosted_connector() && self.tiktok_name.is_none(),
            Provider::Meta(_) => unreachable!("handled in the Meta settings dialog"),
        };
        if needs_setup {
            self.connection_setup = Some(provider);
        } else {
            self.sign_in(ctx, provider);
        }
    }

    fn sign_in(&mut self, ctx: &egui::Context, provider: Provider) {
        let label = match provider {
            Provider::YouTube => "Complete YouTube sign-in in your browser…",
            Provider::TikTok => "Connecting to TikTok. Continue in your browser when it opens…",
            Provider::Meta(_) => return,
        };
        self.start(ctx, label, move || {
            let name = match provider {
                Provider::YouTube => youtube::connect()?.name,
                Provider::TikTok => tiktok::connect()?.name,
                Provider::Meta(_) => unreachable!("handled in the Meta settings dialog"),
            };
            Ok(Finished::Connected(provider, name))
        });
    }

    pub fn cards(&mut self, ui: &mut Ui, has_video: bool) {
        ui.label(theme::heading(
            if has_video {
                "Destinations"
            } else {
                "Platform accounts"
            },
            17.0,
        ));
        if ui.available_width() >= 650.0 {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                for pair in Provider::ALL.chunks_exact(2) {
                    ui.columns(2, |columns| {
                        for (column, &provider) in columns.iter_mut().zip(pair) {
                            self.account_card(column, provider, has_video);
                        }
                    });
                }
            });
        } else {
            for provider in Provider::ALL {
                self.account_card(ui, provider, has_video);
            }
        }
        if self.dialog.is_none() && self.connection_setup.is_none() {
            self.show_feedback(ui);
        }
    }

    fn account_card(&mut self, ui: &mut Ui, provider: Provider, has_video: bool) {
        let name = self.name(provider);
        let connected = name.is_some();
        let action = if has_video && matches!(provider, Provider::Meta(_)) {
            "Post settings"
        } else if !connected {
            "Connect"
        } else if has_video {
            "Post settings"
        } else {
            "Manage"
        };
        let clicked = theme::card(14)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let ((), clicked) = egui::Sides::new()
                    .shrink_left()
                    .truncate()
                    .spacing(12.0)
                    .height(46.0)
                    .show(
                        ui,
                        |ui| {
                            icon(ui, provider, &self.tiktok_icon);
                            account_label(ui, provider, name);
                        },
                        |ui| {
                            ui.add_enabled(
                                !self.busy(),
                                egui::Button::new(action).min_size(egui::vec2(88.0, 36.0)),
                            )
                            .clicked()
                        },
                    );
                clicked
            })
            .inner;
        if clicked {
            if matches!(provider, Provider::Meta(_)) {
                self.connect(ui.ctx(), provider);
            } else if connected {
                self.dialog = Some(provider);
                self.error = None;
            } else {
                self.connect(ui.ctx(), provider);
            }
        }
    }

    pub fn show_connection_setup(&mut self, ctx: &egui::Context) {
        let Some(provider) = self.connection_setup else {
            return;
        };
        let title = format!("Connect {}", provider.title());
        let response = theme::dialog(ctx, "connection-setup", &title, 480.0, |ui| {
            let (label, ready) = theme::dialog_body(ui, |ui| {
                self.show_feedback(ui);
                let options = match provider {
                    Provider::YouTube => {
                        self.youtube_setup(ui);
                        ("Continue with Google", self.google_ready)
                    }
                    Provider::TikTok => {
                        ui.label(theme::heading("1. Start the TikTok connector", 16.0));
                        ui.label("Register a TikTok Desktop app with Login Kit and inbox upload access. Follow the setup instructions to start the connector on this computer.");
                        ui.hyperlink_to(
                            "TikTok developer registration",
                            "https://developers.tiktok.com/docs/en/getting-started-create-an-app",
                        );
                        ui.hyperlink_to(
                            "SyncLoad connector setup",
                            "https://github.com/puuq/syncload#tiktok",
                        );
                        ui.label(
                            RichText::new("cargo run --locked --bin tiktok-connector").monospace(),
                        );
                        ("Continue with TikTok", true)
                    }
                    Provider::Meta(_) => unreachable!("handled in the Meta settings dialog"),
                };
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);
                ui.label(theme::heading("2. Sign in to your account", 16.0));
                ui.label("Approve access in your browser. SyncLoad will show the connected account when sign-in finishes.");
                if provider == Provider::TikTok {
                    ui.hyperlink_to("Open TikTok Studio", tiktok::STUDIO);
                }
                options
            });

            theme::dialog_actions(ui, |ui| {
                if theme::primary(ui, label, ready && !self.busy(), [158.0, 38.0]).clicked() {
                    self.sign_in(ctx, provider);
                }
                ui.button("Close").clicked()
            })
        });
        if response.inner || response.should_close() {
            self.connection_setup = None;
            self.error = None;
            ctx.request_repaint();
        }
    }

    fn show_feedback(&self, ui: &mut Ui) {
        if let Some(job) = &self.job {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label(job.label);
            });
        }
        if let Some(error) = &self.error {
            ui.colored_label(ERROR, error);
        }
    }

    fn youtube_setup(&mut self, ui: &mut Ui) {
        ui.label(theme::heading("1. Set up your Google OAuth client", 16.0));
        let import_label = if self.google_ready {
            ui.colored_label(ACCENT, "Google OAuth client imported.");
            "Replace Google OAuth JSON…"
        } else {
            ui.label("Use the same Google Cloud project for both links.");
            ui.hyperlink_to(
                "Enable YouTube Data API v3",
                "https://console.cloud.google.com/apis/library/youtube.googleapis.com",
            );
            ui.hyperlink_to(
                "Open Google Auth Platform",
                "https://console.cloud.google.com/auth/overview",
            );
            ui.weak("Create a Desktop app OAuth client and select its JSON from Downloads or wherever you saved it. If the project is in Testing, add your Google account as a test user.");
            "Import Google OAuth JSON…"
        };
        if ui
            .add_enabled(!self.busy(), egui::Button::new(import_label))
            .clicked()
        {
            let mut picker = FileDialog::new()
                .set_title("Select Google OAuth JSON")
                .add_filter("Google OAuth JSON", &["json"]);
            if let Some(user_dirs) = UserDirs::new() {
                let initial_folder = user_dirs
                    .download_dir()
                    .filter(|folder| folder.is_dir())
                    .unwrap_or_else(|| user_dirs.home_dir());
                picker = picker.set_directory(initial_folder);
            }
            let Some(path) = picker.pick_file() else {
                return;
            };
            match youtube::import_client(&path) {
                Ok(()) => {
                    self.google_ready = true;
                    self.error = None;
                }
                Err(error) => self.error = Some(error),
            }
            ui.ctx().request_repaint();
        }
    }

    pub fn dialog(&mut self, ctx: &egui::Context, draft: &mut Draft, show_post: bool) -> bool {
        let Some(provider) = self.dialog else {
            return false;
        };
        if let Provider::Meta(service) = provider {
            return self.meta_dialog(ctx, draft, show_post, service);
        }
        let video = show_post.then(|| draft.video.clone()).flatten();
        let title = if video.is_some() {
            format!("{} post settings", provider.title())
        } else {
            format!("{} account", provider.title())
        };
        let response = theme::dialog(ctx, "platform-options", &title, 520.0, |ui| {
            theme::dialog_body(ui, |ui| {
                self.show_feedback(ui);
                if let Some(name) = self.name(provider) {
                    connected_status(ui);
                    ui.add(egui::Label::new(name).truncate())
                        .on_hover_text(name);
                    if video.is_some() {
                        egui::CollapsingHeader::new("Manage account")
                            .show(ui, |ui| self.account_actions(ui, provider));
                    } else {
                        self.account_actions(ui, provider);
                    }
                }

                if let Some(video) = &video {
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);
                    if let Some(account) = self.name(provider).map(str::to_owned)
                        && let Some(index) = self.receipts.iter().position(|receipt| {
                            receipt.video.as_path() == video.as_path()
                                && receipt.outcome.provider == provider
                                && receipt.outcome.account == account
                                && receipt.outcome.result.is_ok()
                                && receipt.outcome.pending.is_none()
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
                    ui.add_enabled_ui(!self.busy(), |ui| match provider {
                        Provider::YouTube => {
                            let options = draft.youtube.get_or_insert_with(|| youtube::Options {
                                title: draft.title.clone(),
                                description: draft.caption.clone(),
                                ..Default::default()
                            });
                            youtube_fields(ui, options);
                        }
                        Provider::TikTok => {
                            let options = draft.tiktok.get_or_insert_with(|| tiktok::Options {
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
                        Provider::Meta(_) => unreachable!("handled in the Meta settings dialog"),
                    });
                }
            });
            theme::dialog_actions(ui, |ui| {
                let save = video.is_some()
                    && theme::primary(ui, "Save post settings", !self.busy(), [154.0, 38.0])
                        .clicked();
                let close = ui.button("Close").clicked();
                (close, save)
            })
        });
        let (close, save) = response.inner;
        if close || save || response.should_close() {
            self.dialog = None;
        }
        save
    }

    fn meta_dialog(
        &mut self,
        ctx: &egui::Context,
        draft: &mut Draft,
        show_post: bool,
        service: meta::Service,
    ) -> bool {
        let provider = Provider::Meta(service);
        let video = show_post.then(|| draft.video.clone()).flatten();
        let response = theme::dialog(ctx, provider.title(), provider.title(), 520.0, |ui| {
            theme::dialog_body(ui, |ui| {
                self.show_feedback(ui);
                if let Some(video) = &video {
                    let options = match service {
                        meta::Service::Instagram => &mut draft.instagram,
                        meta::Service::Facebook => &mut draft.facebook,
                    };
                    let options = options.get_or_insert_with(|| meta::Options {
                        caption: draft.caption.clone(),
                        ..Default::default()
                    });
                    field(ui, "Reel caption", &mut options.caption, 4);
                    ui.checkbox(&mut options.ai_generated, "Label as AI-generated");
                    ui.checkbox(&mut options.include, "Include in SyncLoad upload review");
                    if service == meta::Service::Facebook {
                        ui.weak("Reels published to a Facebook Page are public.");
                    } else {
                        ui.weak("To schedule an Instagram Reel, use Meta Business Suite.");
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Copy caption").clicked() {
                            ctx.copy_text(options.caption.clone());
                        }
                        if ui.button("Copy video path").clicked() {
                            ctx.copy_text(video.display().to_string());
                        }
                    });
                    if let Some(profile) = &self.meta_profiles[service.index()]
                        && let Some(index) = self.receipts.iter().position(|receipt| {
                            receipt.video == *video
                                && receipt.outcome.provider == provider
                                && receipt.outcome.account_id.as_ref() == Some(&profile.id)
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
                }

                ui.horizontal_wrapped(|ui| {
                    ui.hyperlink_to(format!("Open {}", provider.title()), service.website());
                    ui.hyperlink_to("Meta Business Suite", meta::BUSINESS_SUITE);
                });
                ui.separator();
                ui.label(theme::heading("Connect for direct publishing", 16.0));
                if let Some(name) = self.name(provider) {
                    ui.label(format!("Connected · {name}"));
                }
                ui.add_enabled_ui(!self.busy(), |ui| {
                    let instructions = match service {
                        meta::Service::Instagram => "Use a professional Instagram account linked to a Facebook Page. Enter the Instagram account ID and a Page token with Instagram publishing access.",
                        meta::Service::Facebook => "Enter your Facebook Page ID and a Page token with permission to publish.",
                    };
                    ui.label(instructions);
                    ui.hyperlink_to("Meta Graph API Explorer", meta::EXPLORER);
                    let label = match service {
                        meta::Service::Instagram => "Instagram account ID",
                        meta::Service::Facebook => "Facebook Page ID",
                    };
                    field(ui, label, &mut self.meta_id, 1);
                    let label = ui.label("Facebook Page access token");
                    ui.add(egui::TextEdit::singleline(&mut self.meta_token).password(true)
                        .desired_width(f32::INFINITY).margin(Margin::symmetric(11, 9)))
                        .labelled_by(label.id);
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(
                            !self.meta_id.trim().is_empty() && !self.meta_token.trim().is_empty(),
                            egui::Button::new("Verify and connect"),
                        ).clicked() {
                            let id = self.meta_id.clone();
                            let token = std::mem::take(&mut self.meta_token);
                            self.start(ctx, "Verifying Meta destination…", move || {
                                meta::connect(service, id, token)
                                    .map(|profile| Finished::MetaConnected(service, profile))
                            });
                        }
                        if self.name(provider).is_some() && ui.button("Disconnect").clicked() {
                            self.start(ctx, "Removing the saved Meta token…", move || {
                                meta::disconnect(service)?;
                                Ok(Finished::Disconnected(provider))
                            });
                        }
                    });
                });
            });
            theme::dialog_actions(ui, |ui| {
                let save = video.is_some()
                    && theme::primary(ui, "Save post settings", !self.busy(), [154.0, 38.0])
                        .clicked();
                (ui.button("Close").clicked(), save)
            })
        });
        let (close, save) = response.inner;
        if close || save || response.should_close() {
            self.dialog = None;
            self.meta_token.clear();
        }
        save
    }

    fn account_actions(&mut self, ui: &mut Ui, provider: Provider) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!self.busy(), egui::Button::new("Reconnect"))
                .clicked()
            {
                self.connect(ui.ctx(), provider);
            }
            if ui
                .add_enabled(!self.busy(), egui::Button::new("Disconnect"))
                .clicked()
            {
                self.start(ui.ctx(), "Disconnecting account…", move || {
                    match provider {
                        Provider::YouTube => youtube::disconnect()?,
                        Provider::TikTok => tiktok::disconnect()?,
                        Provider::Meta(service) => meta::disconnect(service)?,
                    }
                    Ok(Finished::Disconnected(provider))
                });
            }
            if self.error.is_some()
                && ui
                    .add_enabled(!self.busy(), egui::Button::new("Forget on this device"))
                    .clicked()
            {
                self.start(ui.ctx(), "Removing the local sign-in…", move || {
                    match provider {
                        Provider::YouTube => youtube::forget_account()?,
                        Provider::TikTok => tiktok::forget_account()?,
                        Provider::Meta(service) => meta::disconnect(service)?,
                    }
                    Ok(Finished::Disconnected(provider))
                });
            }
        });
    }
}

fn account_label(ui: &mut Ui, provider: Provider, name: Option<&str>) {
    let secondary = match name {
        Some(name) => format!("Connected · {name}"),
        None => String::from("Not connected"),
    };
    let width = ui.available_width().max(0.0);
    let options = Some(egui::TextWrapMode::Truncate);
    let title = egui::WidgetText::from(theme::heading(provider.title(), 14.0)).into_galley(
        ui,
        options,
        width,
        egui::TextStyle::Body,
    );
    let mark_width = if name.is_some() { 16.0 } else { 0.0 };
    let status = egui::WidgetText::from(RichText::new(secondary).weak().size(12.0)).into_galley(
        ui,
        options,
        (width - mark_width).max(0.0),
        egui::TextStyle::Body,
    );
    let status_height = status.size().y.max(12.0);
    let gap = 3.0;

    ui.allocate_ui_with_layout(
        egui::vec2(width, title.size().y + gap + status_height),
        Layout::top_down(Align::LEFT),
        |ui| {
            ui.spacing_mut().item_spacing.y = gap;
            ui.add(egui::Label::new(title));
            ui.allocate_ui_with_layout(
                egui::vec2(width, status_height),
                Layout::left_to_right(Align::Center),
                |ui| {
                    if name.is_some() {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        connected_mark(ui);
                    }
                    ui.add(egui::Label::new(status));
                },
            );
        },
    );
}

fn connected_status(ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        connected_mark(ui);
        ui.label(RichText::new("Connected").color(ACCENT).size(12.0));
    });
}

fn connected_mark(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
    let center = rect.center();
    ui.painter().add(Shape::line(
        vec![
            center + egui::vec2(-4.0, 0.0),
            center + egui::vec2(-1.2, 2.8),
            center + egui::vec2(4.2, -2.8),
        ],
        Stroke::new(1.5, ACCENT),
    ));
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
            .margin(Margin::symmetric(11, 9)),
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
    ui.label("Thumbnail");
    ui.horizontal_wrapped(|ui| {
        if ui.button("Choose image…").clicked()
            && let Some(path) = FileDialog::new()
                .add_filter("Thumbnail image", &["jpg", "jpeg", "png"])
                .pick_file()
        {
            options.thumbnail = Some(path);
        }
        if options.thumbnail.is_some() && ui.button("Remove").clicked() {
            options.thumbnail = None;
        }
    });
    if let Some(path) = &options.thumbnail {
        let filename = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        ui.add(egui::Label::new(RichText::new(filename).weak()).truncate())
            .on_hover_text(path.display().to_string());
    }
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
    ui.label("Delivery");
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut options.direct, false, "Send to inbox");
        ui.selectable_value(&mut options.direct, true, "Direct Post");
    });
    field(ui, "TikTok caption", &mut options.caption, 4);
    ui.checkbox(
        &mut options.include_without_caption,
        "Include if the caption is empty",
    );
    if options.direct {
        ui.weak("Choose an audience and confirm the TikTok post in Review upload.");
        return;
    }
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

fn icon(ui: &mut Ui, provider: Provider, tiktok_icon: &egui::TextureHandle) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(38.0, 38.0), egui::Sense::hover());
    let painter = ui.painter();
    let center = rect.center();
    painter.rect_filled(rect, 9, INPUT);
    painter.rect_stroke(rect, 9, Stroke::new(1.0, BORDER), egui::StrokeKind::Inside);

    if let Provider::Meta(service) = provider {
        match service {
            meta::Service::Instagram => {
                let pink = Color32::from_rgb(240, 127, 177);
                let camera = Rect::from_center_size(center, egui::Vec2::splat(22.0));
                painter.rect_stroke(camera, 6, Stroke::new(1.8, pink), egui::StrokeKind::Inside);
                painter.circle_stroke(center, 4.8, Stroke::new(1.7, pink));
                painter.circle_filled(center + egui::vec2(6.0, -6.0), 1.2, pink);
            }
            meta::Service::Facebook => {
                painter.text(
                    center,
                    egui::Align2::CENTER_CENTER,
                    "f",
                    egui::FontId::proportional(26.0),
                    Color32::from_rgb(100, 176, 255),
                );
            }
        }
        return;
    }

    if matches!(provider, Provider::TikTok) {
        painter.image(
            tiktok_icon.id(),
            Rect::from_center_size(center, egui::Vec2::splat(30.0)),
            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        return;
    }

    painter.rect_filled(
        Rect::from_center_size(center, egui::vec2(26.0, 18.0)),
        5,
        Color32::from_rgb(232, 31, 48),
    );
    painter.add(Shape::convex_polygon(
        vec![
            center + egui::vec2(-2.5, -4.0),
            center + egui::vec2(4.5, 0.0),
            center + egui::vec2(-2.5, 4.0),
        ],
        TEXT,
        Stroke::NONE,
    ));
}
