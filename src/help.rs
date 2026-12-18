use eframe::egui::{self, Ui};

use crate::theme;

pub fn show(ctx: &egui::Context) -> bool {
    let response = theme::dialog(ctx, "setup-guide", "Help", 470.0, |ui| {
        theme::dialog_body(ui, |ui| {
            step(
                ui,
                "Connect your accounts",
                "Choose Connect for YouTube or TikTok. Instagram and Facebook accept a Meta Page token for direct publishing and also offer a browser upload.",
            );
            step(
                ui,
                "Choose a video",
                "Drop in a video or use Browse files. Open Post settings on each connected platform to add its title or caption and set its publishing options.",
            );
            step(
                ui,
                "Review and send",
                "Use Publish video to review the destinations before confirming. Schedule YouTube and Facebook from SyncLoad. For TikTok, choose Direct Post or send a draft to your inbox.",
            );
        });
        theme::dialog_actions(ui, |ui| {
            theme::primary(ui, "Done", true, [86.0, 38.0]).clicked()
        })
    });

    response.inner || response.should_close()
}

fn step(ui: &mut Ui, heading: &str, instructions: &str) {
    ui.label(theme::heading(heading, 16.0));
    ui.label(instructions);
    ui.add_space(10.0);
}
