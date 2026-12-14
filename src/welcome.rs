use eframe::egui::{self, Align, Color32, Frame, Margin, RichText, Shape, Stroke, Ui};
use egui::epaint::Shadow;

use crate::theme::{self, ACCENT, BORDER, ERROR, INPUT, MUTED};

pub enum Action {
    Browse,
    Resume,
}

pub fn show(
    ui: &mut Ui,
    has_draft: bool,
    has_video: bool,
    can_browse: bool,
    error: Option<&str>,
    accounts: impl FnOnce(&mut Ui),
) -> Option<Action> {
    theme::backdrop(ui, true);
    let mut action = None;

    Frame::new()
        .inner_margin(Margin::symmetric(34, 22))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let (_, resume) = egui::Sides::new().height(40.0).show(ui, brand, |ui| {
                        has_draft && ui.button("Continue draft").clicked()
                    });
                    if resume {
                        action = Some(Action::Resume);
                    }
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(26.0);
                    ui.spacing_mut().item_spacing.x = 24.0;
                    ui.columns(2, |columns| {
                        hero(&mut columns[0]);
                        if drop_zone(&mut columns[1], has_video, can_browse) {
                            action = Some(Action::Browse);
                        }
                        if let Some(error) = error {
                            columns[1].colored_label(ERROR, error);
                        }
                    });
                    ui.add_space(25.0);
                    theme::card(14).show(ui, accounts);
                });
        });

    action
}

pub fn brand(ui: &mut Ui) {
    ui.horizontal_centered(|ui| {
        theme::upload_mark(ui, 31.0);
        ui.label(theme::heading("SyncLoad", 18.0));
    });
}

fn hero(ui: &mut Ui) {
    let headline_size = (ui.available_width() / 8.5).clamp(31.0, 53.0);
    ui.add_space(31.0);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.label(theme::heading("Your next video", headline_size));
        ui.label(theme::heading("starts here.", headline_size).color(ACCENT));
    });
    ui.add_space(14.0);
    ui.label(
        RichText::new("Prepare your video for YouTube and TikTok in one place.")
            .color(MUTED)
            .size(16.0),
    );
}

fn drop_zone(ui: &mut Ui, has_video: bool, can_browse: bool) -> bool {
    let hovering = can_browse && ui.input(|input| !input.raw.hovered_files.is_empty());
    let border = if hovering {
        ACCENT
    } else {
        Color32::from_rgb(43, 99, 74)
    };
    let fill = if hovering {
        Color32::from_rgb(13, 35, 26)
    } else {
        INPUT
    };

    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(18)
        .inner_margin(Margin::same(14))
        .shadow(Shadow {
            offset: [0, 4],
            blur: 28,
            spread: 3,
            color: Color32::from_rgba_unmultiplied(18, 207, 120, if hovering { 80 } else { 40 }),
        })
        .show(ui, |ui| {
            let area = ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 221.0),
                egui::Layout::top_down(Align::Center),
                |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.add_space(17.0);
                    theme::upload_mark(ui, 45.0);
                    ui.add_space(7.0);
                    let prompt = if has_video {
                        "Drop a replacement video"
                    } else {
                        "Drop a video here"
                    };
                    ui.label(theme::heading(prompt, 18.0));
                    ui.label(
                        RichText::new("MP4, MOV, M4V, WebM, MKV, AVI")
                            .color(MUTED)
                            .size(12.0),
                    );
                    ui.add_space(7.0);
                    let clicked =
                        theme::primary(ui, "Browse files…", can_browse, [136.0, 39.0]).clicked();
                    ui.add_space(15.0);
                    clicked
                },
            );

            let rect = area.response.rect.shrink(1.0);
            let outline = [
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
                rect.left_top(),
            ];
            ui.painter().extend(Shape::dashed_line(
                &outline,
                Stroke::new(1.0, if hovering { ACCENT } else { BORDER }),
                5.0,
                5.0,
            ));
            area.inner
        })
        .inner
}
