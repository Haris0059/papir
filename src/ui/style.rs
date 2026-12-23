//! Colours, spacing and control style shared by the whole window.

use egui::{Color32, CornerRadius, Stroke, Theme as EguiTheme};

use super::Theme;

/// Space between controls and around the content of panels.
pub const GAP: f32 = 8.0;
pub const RADIUS: u8 = 6;
pub const CONTROL_HEIGHT: f32 = 28.0;

pub struct Colors {
    /// Behind the pages.
    pub backdrop: Color32,
    /// Bar and dialogs.
    pub surface: Color32,
    /// Text fields.
    pub field: Color32,
    pub hover: Color32,
    pub pressed: Color32,
    /// Separators and page edges.
    pub border: Color32,
    /// Outline of an input.
    pub outline: Color32,
    pub text: Color32,
    pub weak: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub error: Color32,
}

const LIGHT: Colors = Colors {
    backdrop: Color32::from_rgb(228, 230, 233),
    surface: Color32::from_rgb(249, 250, 251),
    field: Color32::from_rgb(255, 255, 255),
    hover: Color32::from_rgb(234, 236, 239),
    pressed: Color32::from_rgb(222, 224, 228),
    border: Color32::from_rgb(211, 214, 219),
    outline: Color32::from_rgb(134, 138, 146),
    text: Color32::from_rgb(31, 33, 36),
    weak: Color32::from_rgb(90, 94, 102),
    accent: Color32::from_rgb(180, 65, 14),
    on_accent: Color32::from_rgb(255, 255, 255),
    error: Color32::from_rgb(176, 32, 48),
};

const DARK: Colors = Colors {
    backdrop: Color32::from_rgb(28, 29, 31),
    surface: Color32::from_rgb(43, 44, 47),
    field: Color32::from_rgb(32, 33, 36),
    hover: Color32::from_rgb(58, 60, 64),
    pressed: Color32::from_rgb(70, 72, 77),
    border: Color32::from_rgb(63, 65, 70),
    outline: Color32::from_rgb(122, 125, 132),
    text: Color32::from_rgb(230, 231, 233),
    weak: Color32::from_rgb(171, 174, 181),
    accent: Color32::from_rgb(240, 144, 92),
    on_accent: Color32::from_rgb(28, 18, 12),
    error: Color32::from_rgb(242, 139, 150),
};

pub fn colors(dark: bool) -> &'static Colors {
    if dark { &DARK } else { &LIGHT }
}

pub fn apply(ctx: &egui::Context, theme: Theme) {
    let theme = match theme {
        Theme::Light => EguiTheme::Light,
        Theme::Dark => EguiTheme::Dark,
    };
    ctx.set_theme(theme);
    let c = colors(theme == EguiTheme::Dark);
    ctx.all_styles_mut(|style| {
        style.animation_time = 0.0;
        style.scroll_animation = egui::style::ScrollAnimation::none();
        style.spacing.item_spacing = egui::vec2(GAP, GAP);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
        style.spacing.interact_size.y = CONTROL_HEIGHT;
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        style.spacing.scroll.fade.strength = 0.0;
        // No coasting or bouncing after a drag.
        style.spacing.scroll.kinetic.decay_time = 0.0;
        style.spacing.scroll.kinetic.rubber_band = false;
        style.interaction.selectable_labels = false;

        let v = &mut style.visuals;
        v.panel_fill = c.surface;
        v.window_fill = c.surface;
        v.window_stroke = Stroke::new(1.0, c.border);
        v.window_corner_radius = CornerRadius::same(RADIUS);
        v.menu_corner_radius = CornerRadius::same(RADIUS);
        v.window_shadow = egui::Shadow::NONE;
        v.popup_shadow = egui::Shadow::NONE;
        v.extreme_bg_color = c.backdrop;
        v.text_edit_bg_color = Some(c.field);
        v.error_fg_color = c.error;
        v.weak_text_color = Some(c.weak);
        v.selection.bg_fill = c.accent.gamma_multiply(0.3);
        v.selection.stroke = Stroke::new(1.0, c.text);

        let w = &mut v.widgets;
        // egui draws a widget with keyboard focus as `active`.
        for (widget, fill, stroke) in [
            (&mut w.noninteractive, c.surface, Stroke::new(1.0, c.border)),
            (&mut w.inactive, c.field, Stroke::new(1.0, c.outline)),
            (&mut w.hovered, c.hover, Stroke::new(1.0, c.outline)),
            (&mut w.active, c.pressed, Stroke::new(2.0, c.accent)),
            (&mut w.open, c.hover, Stroke::new(1.0, c.outline)),
        ] {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.bg_stroke = stroke;
            widget.fg_stroke = Stroke::new(1.0, c.text);
            widget.corner_radius = CornerRadius::same(RADIUS);
            widget.expansion = 0.0;
        }
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Print,
    Save,
    Previous,
    Next,
    Minus,
    Plus,
    Down,
    Help,
}

const ICON: f32 = 16.0;

/// Our own line icons, one stroke weight, on a 16 x 16 grid.
pub fn icon(painter: &egui::Painter, center: egui::Pos2, icon: Icon, color: Color32) {
    let at = |x: f32, y: f32| center + egui::vec2(x - 8.0, y - 8.0);
    let stroke = Stroke::new(1.3, color);
    let line = |points: &[(f32, f32)]| {
        let points = points.iter().map(|&(x, y)| at(x, y)).collect();
        painter.add(egui::Shape::line(points, stroke));
    };
    match icon {
        Icon::Print => {
            line(&[(4.5, 6.0), (4.5, 2.0), (11.5, 2.0), (11.5, 6.0)]);
            line(&[
                (4.5, 12.0),
                (2.0, 12.0),
                (2.0, 6.0),
                (14.0, 6.0),
                (14.0, 12.0),
                (11.5, 12.0),
            ]);
            line(&[
                (4.5, 9.5),
                (11.5, 9.5),
                (11.5, 14.0),
                (4.5, 14.0),
                (4.5, 9.5),
            ]);
        }
        Icon::Save => {
            line(&[(8.0, 2.0), (8.0, 10.0)]);
            line(&[(4.5, 6.5), (8.0, 10.0), (11.5, 6.5)]);
            line(&[(2.5, 11.0), (2.5, 14.0), (13.5, 14.0), (13.5, 11.0)]);
        }
        Icon::Previous => line(&[(10.0, 3.5), (5.5, 8.0), (10.0, 12.5)]),
        Icon::Next => line(&[(6.0, 3.5), (10.5, 8.0), (6.0, 12.5)]),
        Icon::Minus => line(&[(3.0, 8.0), (13.0, 8.0)]),
        Icon::Plus => {
            line(&[(3.0, 8.0), (13.0, 8.0)]);
            line(&[(8.0, 3.0), (8.0, 13.0)]);
        }
        Icon::Down => line(&[(5.0, 6.5), (8.0, 9.5), (11.0, 6.5)]),
        Icon::Help => {
            painter.circle_stroke(at(8.0, 8.0), 6.5, stroke);
            line(&[
                (6.0, 6.4),
                (6.6, 4.9),
                (8.0, 4.4),
                (9.4, 4.9),
                (10.0, 6.3),
                (9.3, 7.5),
                (8.0, 8.4),
                (8.0, 9.6),
            ]);
            painter.circle_filled(at(8.0, 11.6), 0.9, color);
        }
    }
}

/// A flat button: no border or fill until hovered or focused. Shows the icon,
/// then `text` if not empty. `name` is what a screen reader says.
pub fn flat_button(ui: &mut egui::Ui, kind: Icon, text: &str, name: &str) -> egui::Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = (!text.is_empty()).then(|| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER)
    });
    let width = match &galley {
        Some(galley) => 8.0 + ICON + 6.0 + galley.size().x + 10.0,
        None => CONTROL_HEIGHT,
    };
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, CONTROL_HEIGHT), egui::Sense::click());
    let enabled = ui.is_enabled();
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name.to_owned()));
    let visuals = *ui.style().interact(&response);
    if response.hovered() || response.has_focus() || response.is_pointer_button_down_on() {
        let stroke = if response.has_focus() {
            visuals.bg_stroke
        } else {
            Stroke::NONE
        };
        ui.painter().rect(
            rect,
            visuals.corner_radius,
            visuals.weak_bg_fill,
            stroke,
            egui::StrokeKind::Inside,
        );
    }
    let color = if enabled {
        visuals.fg_stroke.color
    } else {
        colors(ui.visuals().dark_mode).weak.gamma_multiply(0.6)
    };
    let x = match &galley {
        Some(_) => rect.left() + 8.0 + ICON / 2.0,
        None => rect.center().x,
    };
    icon(ui.painter(), egui::pos2(x, rect.center().y), kind, color);
    if let Some(galley) = galley {
        let pos = egui::pos2(
            x + ICON / 2.0 + 6.0,
            rect.center().y - galley.size().y / 2.0,
        );
        ui.painter().galley(pos, galley, color);
    }
    response
}

/// The one button a dialog is about, filled with the accent colour.
pub fn primary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let c = colors(ui.visuals().dark_mode);
    let response = ui.add(
        egui::Button::new(egui::RichText::new(label).color(c.on_accent))
            .fill(c.accent)
            .stroke(Stroke::NONE),
    );
    // Its own ring: an accent outline would vanish into the accent fill.
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(3.0),
            CornerRadius::same(RADIUS + 2),
            Stroke::new(2.0, c.accent),
            egui::StrokeKind::Middle,
        );
    }
    response
}

/// A flat button showing `text` and a small arrow, for opening a menu.
pub fn menu_button(ui: &mut egui::Ui, text: &str, name: &str, width: f32) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, CONTROL_HEIGHT), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name} {text}"))
    });
    let visuals = *ui.style().interact(&response);
    if response.hovered() || response.has_focus() || response.is_pointer_button_down_on() {
        let stroke = if response.has_focus() {
            visuals.bg_stroke
        } else {
            Stroke::NONE
        };
        ui.painter().rect(
            rect,
            visuals.corner_radius,
            visuals.weak_bg_fill,
            stroke,
            egui::StrokeKind::Inside,
        );
    }
    let color = visuals.fg_stroke.color;
    ui.painter().text(
        rect.center() - egui::vec2(6.0, 0.0),
        egui::Align2::CENTER_CENTER,
        text,
        egui::TextStyle::Button.resolve(ui.style()),
        color,
    );
    icon(
        ui.painter(),
        egui::pos2(rect.right() - 11.0, rect.center().y),
        Icon::Down,
        color,
    );
    response
}
