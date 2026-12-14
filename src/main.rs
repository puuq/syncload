mod destinations;
mod draft;
mod platform;
mod publish;
mod theme;
mod tiktok;
mod welcome;
mod youtube;

use std::path::PathBuf;

use eframe::egui::{self, Frame, Margin, RichText, Stroke};
use rfd::FileDialog;
use theme::{BORDER, CANVAS, ERROR, INPUT, MUTED};

use draft::Draft;

const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mov", "m4v", "webm", "mkv", "avi"];

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SyncLoad")
            .with_inner_size([1040.0, 630.0])
            .with_min_inner_size([740.0, 550.0])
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
                screen: Screen::Welcome,
                draft: saved.clone().unwrap_or_default(),
                video_error: None,
                saved,
                draft_path: Some(draft_path),
                error: None,
            },
            Err(error) => Self {
                destinations: destinations::Destinations::new(context),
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

    fn video_card(&mut self, ui: &mut egui::Ui) {
        theme::card(16).show(ui, |ui| {
            ui.set_min_size(egui::vec2(ui.available_width(), 268.0));
            ui.label(theme::heading("Video file", 17.0));
            ui.add_space(12.0);

            Frame::new()
                .fill(INPUT)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(12)
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        ui.add_space(15.0);
                        theme::upload_mark(ui, 44.0);
                        ui.add_space(12.0);
                        if let Some(path) = &self.draft.video {
                            let filename = path.file_name().unwrap_or(path.as_os_str());
                            ui.add(egui::Label::new(filename.to_string_lossy()).truncate())
                                .on_hover_text(path.display().to_string());
                        } else {
                            ui.label("No video selected");
                        }
                        ui.add_space(15.0);
                    });
                });

            ui.add_space(14.0);
            let button_label = if self.draft.video.is_some() {
                "Change video…"
            } else {
                "Choose video…"
            };
            if ui
                .add_enabled(
                    !self.destinations.busy(),
                    egui::Button::new(button_label).min_size(egui::vec2(116.0, 36.0)),
                )
                .clicked()
            {
                self.choose_video();
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new("MP4, MOV, M4V, WebM, MKV, AVI")
                    .color(MUTED)
                    .size(12.0),
            );
            if let Some(error) = self.video_error {
                ui.label(RichText::new(error).color(ERROR));
            }
        });
    }

    fn publish_card(&mut self, ui: &mut egui::Ui) {
        theme::card(16).show(ui, |ui| {
            ui.set_min_size(egui::vec2(ui.available_width(), 268.0));
            ui.label(theme::heading("Publish video", 17.0));
            ui.add_space(10.0);
            self.destinations.publish_controls(ui, &mut self.draft);
            ui.add_space(12.0);
            ui.separator();
            ui.add_space(6.0);

            let dirty = self
                .saved
                .as_ref()
                .map_or_else(|| !self.draft.is_empty(), |saved| saved != &self.draft);

            let status = if self.saved.as_ref() == Some(&self.draft) {
                "Saved on this device"
            } else if dirty {
                "Unsaved changes"
            } else {
                "Drafts stay on this device"
            };
            let (_, save_clicked) = egui::Sides::new().height(36.0).show(
                ui,
                |ui| {
                    if self.error.is_none() {
                        ui.label(RichText::new(status).size(12.0).color(MUTED));
                    }
                },
                |ui| {
                    ui.add_enabled(
                        dirty && self.draft_path.is_some(),
                        egui::Button::new("Save draft").min_size(egui::vec2(92.0, 32.0)),
                    )
                    .clicked()
                },
            );
            if save_clicked {
                self.save();
                ui.ctx().request_repaint();
            }

            if let Some(error) = &self.error {
                ui.add_space(8.0);
                ui.label(RichText::new(error).color(ERROR));
            }
        });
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
        if self.destinations.busy() || self.destinations.reviewing() {
            ui.input_mut(|input| input.raw.dropped_files.clear());
        } else {
            self.handle_drop(ui);
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(CANVAS))
            .show(ui, |ui| match self.screen {
                Screen::Welcome => {
                    match welcome::show(
                        ui,
                        !self.draft.is_empty(),
                        self.draft.video.is_some(),
                        !self.destinations.busy(),
                        self.video_error.or(self.error.as_deref()),
                        |ui| self.destinations.cards(ui, false),
                    ) {
                        Some(welcome::Action::Browse) => self.choose_video(),
                        Some(welcome::Action::Resume) => self.screen = Screen::Draft,
                        None => return,
                    }
                    ui.ctx().request_repaint();
                }
                Screen::Draft => {
                    theme::backdrop(ui, false);
                    Frame::new()
                        .inner_margin(Margin::symmetric(34, 22))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    let (_, back) = egui::Sides::new().height(40.0).show(
                                        ui,
                                        welcome::brand,
                                        |ui| {
                                            ui.add_enabled(
                                                !self.destinations.busy(),
                                                egui::Button::new("Back to home"),
                                            )
                                            .clicked()
                                        },
                                    );
                                    if back {
                                        self.screen = Screen::Welcome;
                                        ui.ctx().request_repaint();
                                    }
                                    ui.add_space(8.0);
                                    ui.separator();
                                    ui.add_space(16.0);
                                    ui.label(theme::heading("Video draft", 34.0));
                                    ui.add_space(10.0);
                                    self.destinations.cards(ui, self.draft.video.is_some());
                                    ui.add_space(12.0);
                                    ui.spacing_mut().item_spacing.x = 16.0;
                                    ui.columns(2, |columns| {
                                        self.video_card(&mut columns[0]);
                                        self.publish_card(&mut columns[1]);
                                    });
                                });
                        });
                }
            });
        if self.destinations.dialog(
            ui.ctx(),
            &mut self.draft,
            matches!(self.screen, Screen::Draft),
        ) || self.destinations.review(ui.ctx())
        {
            self.save();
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
