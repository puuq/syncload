use eframe::egui::{self, Align, Color32, Frame, Margin, RichText, Stroke, Ui};
use egui::epaint::Shadow;

use crate::theme::{self, ACCENT, ERROR, INPUT, MUTED};

pub enum Action {
    Browse,
    Resume,
}

pub fn show(
    ui: &mut Ui,
    has_draft: bool,
    can_browse: bool,
    error: Option<&str>,
    accounts: impl FnOnce(&mut Ui),
) -> Option<Action> {
    let wide = ui.available_width() >= 720.0;
    let hero = |ui: &mut Ui| intro(ui, wide, has_draft, can_browse);
    let choose = |ui: &mut Ui| {
        let browse = drop_zone(ui, can_browse);
        if let Some(error) = error {
            ui.colored_label(ERROR, error);
        }
        browse
    };
    let (resume, browse) = if wide {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 28.0;
            ui.columns(2, |columns| {
                let resume = columns[0]
                    .with_layout(egui::Layout::top_down(Align::LEFT), hero)
                    .inner;
                (resume, choose(&mut columns[1]))
            })
        })
        .inner
    } else {
        let resume = hero(ui);
        ui.add_space(12.0);
        (resume, choose(ui))
    };

    ui.add_space(16.0);
    accounts(ui);

    if browse {
        Some(Action::Browse)
    } else if resume {
        Some(Action::Resume)
    } else {
        None
    }
}

pub fn brand(ui: &mut Ui) {
    theme::upload_mark(ui, 32.0);
    ui.label(theme::heading("SyncLoad", 18.0));
}

fn intro(ui: &mut Ui, wide: bool, has_draft: bool, enabled: bool) -> bool {
    if wide {
        ui.add_space(10.0);
    }
    let headline_size = (ui.available_width() / 10.0).clamp(29.0, 48.0);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.label(theme::heading("Your next video", headline_size));
        ui.label(theme::heading("starts here.", headline_size).color(ACCENT));
    });
    ui.add_space(4.0);
    ui.label(
        RichText::new("Prepare videos for YouTube, TikTok, Instagram, and Facebook.")
            .color(MUTED)
            .size(15.0),
    );
    if has_draft {
        ui.add_space(6.0);
        return ui
            .add_enabled(enabled, egui::Button::new("Continue draft"))
            .clicked();
    }
    false
}

fn drop_zone(ui: &mut Ui, can_browse: bool) -> bool {
    let hovering = can_browse && ui.input(|input| !input.raw.hovered_files.is_empty());
    let (border, fill) = if hovering {
        (ACCENT, Color32::from_rgb(13, 35, 26))
    } else {
        (Color32::from_rgb(45, 105, 78), INPUT)
    };

    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(18)
        .inner_margin(Margin::symmetric(20, 24))
        .shadow(Shadow {
            offset: [0, 5],
            blur: 22,
            spread: 1,
            color: Color32::from_rgba_unmultiplied(18, 207, 120, if hovering { 72 } else { 30 }),
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.with_layout(egui::Layout::top_down(Align::Center), |ui| {
                theme::upload_mark(ui, 44.0);
                ui.add_space(3.0);
                ui.label(theme::heading("Drop a video here", 18.0));
                ui.weak("MP4, MOV, M4V, WebM, MKV, AVI");
                ui.add_space(5.0);
                theme::primary(ui, "Browse files…", can_browse, [136.0, 40.0]).clicked()
            })
            .inner
        })
        .inner
}
