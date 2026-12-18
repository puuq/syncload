mod destinations;
mod draft;
mod help;
mod meta;
mod platform;
mod publish;
mod theme;
mod tiktok;
mod tiktok_direct;
mod welcome;
mod youtube;

use std::path::PathBuf;

use eframe::egui::{self, Align, Frame, RichText};
use rfd::FileDialog;
use theme::{CANVAS, ERROR};

use draft::Draft;

const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mov", "m4v", "webm", "mkv", "avi"];

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SyncLoad")
            .with_inner_size([1040.0, 700.0])
            .with_min_inner_size([440.0, 420.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "syncload",
        options,
        Box::new(|context| Ok(Box::new(SyncLoad::new(&context.egui_ctx)))),
    )
}

#[derive(Clone, Copy)]
enum Screen {
    Welcome,
    Draft,
}

struct SyncLoad {
    destinations: destinations::Destinations,
    help_open: bool,
    settings_open: bool,
    screen: Screen,
    draft: Draft,
    video_error: Option<&'static str>,
    saved: Option<Draft>,
    draft_path: Option<PathBuf>,
    error: Option<String>,
}

impl SyncLoad {
    fn new(context: &egui::Context) -> Self {
        theme::apply(context);

        match draft::storage_path().and_then(|path| Ok((draft::load(&path)?, path))) {
            Ok((saved, draft_path)) => Self {
                destinations: destinations::Destinations::new(context),
                help_open: false,
                settings_open: false,
                screen: Screen::Welcome,
                draft: saved.clone().unwrap_or_default(),
                video_error: None,
                saved,
                draft_path: Some(draft_path),
                error: None,
            },
            Err(error) => Self {
                destinations: destinations::Destinations::new(context),
                help_open: false,
                settings_open: false,
                screen: Screen::Welcome,
                draft: Draft::default(),
                video_error: None,
                saved: None,
                draft_path: None,
                error: Some(format!("Could not open the local draft. {error}")),
            },
        }
    }

    fn choose_video(&mut self) {
        if self.destinations.busy() {
            return;
        }
        if let Some(path) = FileDialog::new()
            .set_title("Choose a video")
            .add_filter("Video files", VIDEO_EXTENSIONS)
            .pick_file()
        {
            self.select_video(path);
        }
    }

    fn select_video(&mut self, path: PathBuf) {
        let supported = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                VIDEO_EXTENSIONS
                    .iter()
                    .any(|supported| extension.eq_ignore_ascii_case(supported))
            });
        if supported && path.is_file() {
            self.draft.video = Some(path);
            self.video_error = None;
            self.screen = Screen::Draft;
        } else {
            self.video_error = Some("Choose a video in MP4, MOV, M4V, WebM, MKV, or AVI.");
        }
    }

    fn handle_drop(&mut self, ui: &egui::Ui) {
        let files = ui.input_mut(|input| std::mem::take(&mut input.raw.dropped_files));
        match files.as_slice() {
            [] => {}
            [file] => self.select_video(file.path().to_path_buf()),
            _ => self.video_error = Some("Drop one video at a time."),
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let enabled = !self.destinations.busy();
        let is_draft = matches!(self.screen, Screen::Draft);
        let inline_back = ui.available_width() >= 392.0;
        ui.add_space(12.0);
        egui::Sides::new()
            .height(38.0)
            .show(ui, welcome::brand, |ui| {
                if ui
                    .add_enabled(enabled, egui::Button::new("Settings"))
                    .clicked()
                {
                    self.settings_open = true;
                }
                if ui.button("Help").clicked() {
                    self.help_open = true;
                }
                if is_draft
                    && inline_back
                    && ui
                        .add_enabled(enabled, egui::Button::new("Back to home"))
                        .clicked()
                {
                    self.screen = Screen::Welcome;
                }
            });
        if is_draft
            && !inline_back
            && ui
                .add_enabled(enabled, egui::Button::new("Back to home"))
                .clicked()
        {
            self.screen = Screen::Welcome;
        }
        ui.add_space(6.0);
        ui.separator();
    }

    fn video_card(&mut self, ui: &mut egui::Ui) {
        theme::card(18).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(theme::heading("Video file", 17.0));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                theme::upload_mark(ui, 36.0);
                if let Some(path) = &self.draft.video {
                    let filename = path.file_name().unwrap_or(path.as_os_str());
                    ui.add(egui::Label::new(filename.to_string_lossy()).truncate())
                        .on_hover_text(path.display().to_string());
                } else {
                    ui.weak("No video selected");
                }
            });
            ui.add_space(4.0);
            let label = if self.draft.video.is_some() {
                "Change video…"
            } else {
                "Choose video…"
            };
            if ui
                .add_enabled(!self.destinations.busy(), egui::Button::new(label))
                .clicked()
            {
                self.choose_video();
            }
            if let Some(error) = self.video_error {
                ui.colored_label(ERROR, error);
            }
        });
    }

    fn publish_card(&mut self, ui: &mut egui::Ui) {
        theme::card(18).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(theme::heading("Publish video", 17.0));
            ui.add_space(4.0);
            self.destinations.publish_controls(ui, &mut self.draft);
        });
    }

    fn draft_editor(&mut self, ui: &mut egui::Ui) {
        let dirty = self
            .saved
            .as_ref()
            .map_or_else(|| !self.draft.is_empty(), |saved| saved != &self.draft);
        let status = if dirty {
            "Unsaved changes"
        } else if self.saved.is_some() {
            "Saved on this device"
        } else {
            ""
        };
        let ((), save_clicked) = egui::Sides::new().height(46.0).show(
            ui,
            |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(theme::heading("Video draft", 29.0));
                    if self.error.is_none() && !status.is_empty() {
                        ui.weak(status);
                    }
                });
            },
            |ui| {
                ui.add_enabled(
                    dirty && self.draft_path.is_some(),
                    egui::Button::new("Save draft"),
                )
                .clicked()
            },
        );
        if save_clicked {
            self.save();
            ui.ctx().request_repaint();
        }
        if let Some(error) = &self.error {
            ui.colored_label(ERROR, error);
        }
        ui.add_space(12.0);

        let sources = |app: &mut Self, ui: &mut egui::Ui| {
            app.video_card(ui);
            ui.add_space(12.0);
            app.destinations.cards(ui, app.draft.video.is_some());
        };
        if ui.available_width() >= 770.0 {
            ui.spacing_mut().item_spacing.x = 20.0;
            ui.columns(2, |columns| {
                columns[0].with_layout(egui::Layout::top_down(Align::LEFT), |ui| sources(self, ui));
                columns[1].with_layout(egui::Layout::top_down(Align::LEFT), |ui| {
                    self.publish_card(ui)
                });
            });
        } else {
            sources(self, ui);
            ui.add_space(12.0);
            self.publish_card(ui);
        }
    }

    fn settings(&self, ctx: &egui::Context) -> bool {
        let response = theme::dialog(ctx, "app-settings", "Settings", 460.0, |ui| {
            theme::dialog_body(ui, |ui| {
                ui.label(theme::heading("Local draft storage", 16.0));
                if let Some(folder) = self.draft_path.as_deref().and_then(std::path::Path::parent) {
                    let folder = folder.to_string_lossy();
                    ui.add(egui::Label::new(RichText::new(folder.as_ref()).monospace()).wrap());
                    if ui.button("Copy folder path").clicked() {
                        ctx.copy_text(folder.into_owned());
                    }
                } else {
                    ui.weak("The draft folder is unavailable.");
                }
            });
            theme::dialog_actions(ui, |ui| ui.button("Done").clicked())
        });
        response.inner || response.should_close()
    }

    fn save(&mut self) {
        if let Some(path) = &self.draft_path {
            match draft::save(path, &self.draft) {
                Ok(()) => {
                    self.saved = Some(self.draft.clone());
                    self.error = None;
                }
                Err(error) => self.error = Some(format!("Could not save the draft. {error}")),
            }
        }
    }
}

impl eframe::App for SyncLoad {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.destinations.poll();
        if self.destinations.busy()
            || self.destinations.modal_open()
            || self.help_open
            || self.settings_open
        {
            ui.input_mut(|input| input.raw.dropped_files.clear());
        } else {
            self.handle_drop(ui);
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(CANVAS))
            .show(ui, |ui| {
                theme::backdrop(ui, matches!(self.screen, Screen::Welcome));
                let rect = ui.available_rect_before_wrap();
                let padding = if rect.width() < 620.0 { 16.0 } else { 26.0 };
                let gutter = ((rect.width() - 1120.0) * 0.5)
                    .max(padding)
                    .min(rect.width() * 0.25);
                let content = rect.shrink2(egui::vec2(gutter, 0.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
                    self.toolbar(ui);

                    let screen_id = match self.screen {
                        Screen::Welcome => "home",
                        Screen::Draft => "draft",
                    };
                    egui::ScrollArea::vertical()
                        .id_salt(screen_id)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add_space(16.0);
                            match self.screen {
                                Screen::Welcome => {
                                    let action = welcome::show(
                                        ui,
                                        !self.draft.is_empty(),
                                        !self.destinations.busy(),
                                        self.video_error.or(self.error.as_deref()),
                                        |ui| self.destinations.cards(ui, false),
                                    );
                                    match action {
                                        Some(welcome::Action::Browse) => self.choose_video(),
                                        Some(welcome::Action::Resume) => {
                                            self.screen = Screen::Draft
                                        }
                                        None => {}
                                    }
                                    if action.is_some() {
                                        ui.ctx().request_repaint();
                                    }
                                }
                                Screen::Draft => self.draft_editor(ui),
                            }
                            ui.add_space(20.0);
                        });
                });
            });
        if self.destinations.dialog(
            ui.ctx(),
            &mut self.draft,
            matches!(self.screen, Screen::Draft),
        ) || self.destinations.review(ui.ctx())
        {
            self.save();
        }
        self.destinations.show_connection_setup(ui.ctx());
        if self.settings_open && self.settings(ui.ctx()) {
            self.settings_open = false;
            ui.ctx().request_repaint();
        }
        if self.help_open && help::show(ui.ctx()) {
            self.help_open = false;
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::path::Path;
    use std::sync::Arc;

    use super::*;

    #[derive(Debug)]
    struct TestDrop(PathBuf);

    impl egui::DroppedFile for TestDrop {
        fn path(&self) -> &Path {
            &self.0
        }

        fn bytes(&self) -> Result<Vec<u8>, String> {
            fs::read(&self.0).map_err(|error| error.to_string())
        }
    }

    #[test]
    fn dropping_a_video_opens_the_draft() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let video = temp.path().join("sample.MP4");
        fs::write(&video, [])?;
        let mut app = SyncLoad {
            destinations: destinations::Destinations::new(&egui::Context::default()),
            help_open: false,
            settings_open: false,
            screen: Screen::Welcome,
            draft: Draft::default(),
            video_error: None,
            saved: None,
            draft_path: Some(temp.path().join("draft.json")),
            error: None,
        };

        let input = egui::RawInput {
            dropped_files: vec![Arc::new(TestDrop(video.clone()))],
            ..Default::default()
        };
        let mut output = egui::Context::default().run_ui(input, |ui| app.handle_drop(ui));
        output.textures_delta.clear();

        assert!(matches!(app.screen, Screen::Draft));
        assert_eq!(app.draft.video.as_deref(), Some(video.as_path()));
        Ok(())
    }
}
