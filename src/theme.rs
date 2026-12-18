use std::sync::Arc;

use eframe::egui::{
    self, Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin, Pos2,
    Rect, Response, RichText, Shape, Stroke, StrokeKind, TextStyle, Ui, Vec2,
};
use egui::epaint::Shadow;

pub const CANVAS: Color32 = Color32::from_rgb(7, 9, 10);
pub const SURFACE: Color32 = Color32::from_rgb(16, 20, 21);
pub const INPUT: Color32 = Color32::from_rgb(10, 14, 15);
pub const BORDER: Color32 = Color32::from_rgb(43, 55, 51);
pub const TEXT: Color32 = Color32::from_rgb(244, 247, 247);
pub const MUTED: Color32 = Color32::from_rgb(164, 177, 171);
pub const ACCENT: Color32 = Color32::from_rgb(105, 248, 181);
pub const ERROR: Color32 = Color32::from_rgb(255, 154, 145);

const INK: Color32 = Color32::from_rgb(2, 28, 17);
const SEMIBOLD: &str = "Inter Semibold";

pub fn apply(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "Inter".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        SEMIBOLD.into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-SemiBold.ttf"
        ))),
    );
    let regular = fonts.families.entry(FontFamily::Proportional).or_default();
    regular.insert(0, "Inter".into());
    let mut semibold = regular.clone();
    semibold.insert(0, SEMIBOLD.into());
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), semibold);
    ctx.set_fonts(fonts);

    let mut style = egui::Style::default();
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(14.0));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(13.0));
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(21.0, FontFamily::Name(SEMIBOLD.into())),
    );
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.interact_size.y = 36.0;
    style.spacing.button_padding = egui::vec2(13.0, 7.0);
    style.spacing.window_margin = Margin::same(19);

    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.weak_text_color = Some(MUTED);
    visuals.hyperlink_color = ACCENT;
    visuals.panel_fill = CANVAS;
    visuals.window_fill = SURFACE;
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.window_corner_radius = 16.into();
    visuals.menu_corner_radius = 10.into();
    visuals.faint_bg_color = SURFACE;
    visuals.extreme_bg_color = INPUT;
    visuals.text_edit_bg_color = Some(INPUT);
    visuals.selection.bg_fill = Color32::from_rgb(22, 80, 56);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.window_shadow = Shadow {
        offset: [0, 10],
        blur: 30,
        spread: 8,
        color: Color32::from_black_alpha(190),
    };

    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    for (widget, fill, border) in [
        (&mut widgets.inactive, Color32::from_rgb(22, 28, 28), BORDER),
        (
            &mut widgets.hovered,
            Color32::from_rgb(25, 42, 35),
            Color32::from_rgb(71, 134, 104),
        ),
        (&mut widgets.active, Color32::from_rgb(25, 56, 42), ACCENT),
        (&mut widgets.open, Color32::from_rgb(21, 33, 30), BORDER),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1.0, border);
        widget.corner_radius = 8.into();
        widget.expansion = 0.0;
    }
    style.visuals = visuals;
    ctx.set_global_style(style);
}

pub fn heading(text: &str, size: f32) -> RichText {
    RichText::new(text).font(FontId::new(size, FontFamily::Name(SEMIBOLD.into())))
}

pub fn card(margin: i8) -> Frame {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(15)
        .inner_margin(Margin::same(margin))
}

pub fn dialog<T>(
    ctx: &Context,
    id: &'static str,
    title: &str,
    max_width: f32,
    contents: impl FnOnce(&mut Ui) -> T,
) -> egui::ModalResponse<T> {
    egui::Modal::new(egui::Id::new(id))
        .frame(card(20).shadow(ctx.global_style().visuals.window_shadow))
        .show(ctx, |ui| {
            ui.set_width(max_width.min((ctx.content_rect().width() - 76.0).max(0.0)));
            ui.label(heading(title, 23.0));
            ui.add_space(6.0);
            contents(ui)
        })
}

pub fn dialog_body<T>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> T) -> T {
    let max_height = (ui.ctx().content_rect().height() - 170.0).max(80.0);
    let inner = egui::ScrollArea::vertical()
        .max_height(max_height)
        .auto_shrink([false, true])
        .show(ui, contents)
        .inner;
    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);
    inner
}

pub fn dialog_actions<T>(ui: &mut Ui, actions: impl FnOnce(&mut Ui) -> T) -> T {
    egui::Sides::new().height(40.0).show(ui, |_| {}, actions).1
}

pub fn primary(ui: &mut Ui, label: &str, enabled: bool, size: [f32; 2]) -> Response {
    let background = ui.painter().add(Shape::Noop);
    let outline = ui.painter().add(Shape::Noop);
    let button = egui::Button::new(heading(label, 13.0).color(if enabled { INK } else { MUTED }))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .min_size(Vec2::from(size));
    let response = ui.add_enabled(enabled, button);
    if !enabled {
        ui.painter()
            .set(background, Shape::rect_filled(response.rect, 10, INPUT));
        ui.painter().set(
            outline,
            Shape::rect_stroke(
                response.rect,
                10,
                Stroke::new(1.0, BORDER),
                StrokeKind::Inside,
            ),
        );
        return response;
    }

    let focused = response.hovered() || response.has_focus();
    let (left, right) = if response.is_pointer_button_down_on() {
        (
            Color32::from_rgb(10, 163, 94),
            Color32::from_rgb(80, 221, 151),
        )
    } else if focused {
        (
            Color32::from_rgb(15, 218, 127),
            Color32::from_rgb(142, 255, 199),
        )
    } else {
        (
            Color32::from_rgb(12, 192, 108),
            Color32::from_rgb(117, 246, 177),
        )
    };
    let glow = Shadow {
        offset: [0, 2],
        blur: 17,
        spread: 2,
        color: Color32::from_rgba_unmultiplied(24, 239, 133, if focused { 82 } else { 43 }),
    };
    ui.painter().set(
        background,
        Shape::Vec(vec![
            glow.as_shape(response.rect, 10_u8).into(),
            rounded_gradient(response.rect, 10.0, left, right),
        ]),
    );
    if response.has_focus() {
        ui.painter().set(
            outline,
            Shape::rect_stroke(
                response.rect.expand(2.0),
                12,
                Stroke::new(1.5, ACCENT),
                StrokeKind::Outside,
            ),
        );
    }
    response
}

fn rounded_gradient(rect: Rect, radius: f32, left: Color32, right: Color32) -> Shape {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.center(), left.lerp_to_gamma(right, 0.5));
    let corners = [
        rect.right_bottom() - Vec2::splat(radius),
        rect.left_bottom() + egui::vec2(radius, -radius),
        rect.left_top() + Vec2::splat(radius),
        rect.right_top() + egui::vec2(-radius, radius),
    ];
    for (corner, center) in corners.into_iter().enumerate() {
        for step in 0..=6 {
            let angle = (corner as f32 + step as f32 / 6.0) * std::f32::consts::FRAC_PI_2;
            let point = center + egui::vec2(angle.cos(), angle.sin()) * radius;
            mesh.colored_vertex(
                point,
                left.lerp_to_gamma(right, (point.x - rect.left()) / rect.width()),
            );
        }
    }
    for vertex in 1..=28 {
        mesh.add_triangle(0, vertex, vertex % 28 + 1);
    }
    Shape::mesh(mesh)
}

pub fn backdrop(ui: &Ui, welcome: bool) {
    let rect = ui.max_rect();
    let painter = ui.painter().with_clip_rect(rect);
    let mut mesh = egui::Mesh::default();
    let columns = 64;
    let rows = 36;
    for row in 0..=rows {
        for column in 0..=columns {
            let x = column as f32 / columns as f32;
            let y = row as f32 / rows as f32;
            let line = (x - 0.82 + 0.15 * (y - 0.42)) / 0.013;
            let beam = (-line * line).exp() * (-((y - 0.38) / 0.37).powi(2)).exp();
            let glow = (-(((x - 0.73) / 0.31).powi(2) + ((y - 0.59) / 0.43).powi(2))).exp();
            let corner = (-(x * x * 38.0 + y * y * 15.0)).exp();
            let intensity = if welcome { 1.0 } else { 0.36 };
            let shade = intensity * (0.63 * glow + 0.32 * corner + 0.50 * beam).min(1.0);
            mesh.colored_vertex(
                rect.lerp_inside(egui::vec2(x, y)),
                CANVAS.lerp_to_gamma(Color32::from_rgb(9, 56, 39), shade),
            );
        }
    }
    for row in 0..rows {
        for column in 0..columns {
            let top = row * (columns + 1) + column;
            let bottom = top + columns + 1;
            mesh.add_triangle(top, top + 1, bottom);
            mesh.add_triangle(top + 1, bottom + 1, bottom);
        }
    }
    painter.add(Shape::mesh(mesh));

    if welcome {
        let upper_right = rect.lerp_inside(egui::vec2(0.93, 0.07));
        for row in 0..20 {
            for column in 0..27 {
                let alpha = (42.0 * (1.0 - row as f32 / 20.0) * (1.0 - column as f32 / 27.0)) as u8;
                let point = upper_right + egui::vec2(-column as f32 * 10.0, row as f32 * 10.0);
                painter.circle_filled(
                    point,
                    1.1,
                    Color32::from_rgba_unmultiplied(112, 252, 183, alpha),
                );
            }
        }
    }
}

pub fn upload_mark(ui: &mut Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    let painter = ui.painter();
    painter.add(rounded_gradient(
        rect,
        9.0,
        Color32::from_rgb(5, 57, 39),
        Color32::from_rgb(18, 88, 61),
    ));
    painter.rect_stroke(
        rect,
        9,
        Stroke::new(1.0, Color32::from_rgb(54, 122, 92)),
        StrokeKind::Inside,
    );

    let center = rect.center();
    let unit = size / 32.0;
    let at = |x: f32, y: f32| -> Pos2 { center + egui::vec2(x, y) * unit };
    let line = Stroke::new(1.7 * unit, ACCENT);
    painter.line_segment([at(0.0, -7.0), at(0.0, 3.0)], line);
    painter.add(Shape::line(
        vec![at(-5.0, -2.0), at(0.0, -7.0), at(5.0, -2.0)],
        line,
    ));
    painter.add(Shape::line(
        vec![at(-8.0, 3.0), at(-8.0, 8.0), at(8.0, 8.0), at(8.0, 3.0)],
        line,
    ));
}
