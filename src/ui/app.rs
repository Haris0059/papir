//! The window: one bar, the pages, and the small dialogs.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};

use egui::{Event, Key, Modifiers, MouseWheelUnit, Rect, UiBuilder, Vec2, ViewportCommand, vec2};

use super::print_dialog::PrintDialog;
use super::style::{self, Icon};
use super::view::{self, Canvas, Zoom};
use super::{Config, Lang, text, window};
use crate::print::Pdf;

const BAR: f32 = 40.0;
/// Below this width the bar shows icons only.
const NARROW: f32 = 640.0;
const ARROW_STEP: f32 = 40.0;
const ZOOM_WIDTH: f32 = 66.0;
const FIELD_WIDTH: f32 = 52.0;

pub fn run(config: Config) -> eframe::Result {
    if log::set_logger(&RfdErrors).is_ok() {
        log::set_max_level(log::LevelFilter::Error);
    }
    let title = config.title.clone().unwrap_or_else(|| "Papir".to_owned());
    // No persistence feature: nothing about the window or the file is stored.
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_app_id("papir")
            .with_icon(window_icon())
            .with_inner_size([920.0, 900.0])
            .with_min_inner_size([420.0, 320.0])
            .with_active(true),
        centered: true,
        // Not past the taskbar on a small or scaled screen.
        window_builder: Some(Box::new(window::fit_to_screen)),
        ..Default::default()
    };
    eframe::run_native(
        "papir",
        options,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            style::apply(ctx, config.theme);
            // Ctrl + and - zoom the pages, not the interface.
            ctx.options_mut(|o| o.zoom_with_keyboard = false);
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            Ok(Box::new(App::new(config, ctx)))
        }),
    )
}

/// A white sheet with a few lines of text.
fn window_icon() -> egui::IconData {
    let mut rgba = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32u32 {
        for x in 0..32u32 {
            let inside = (6..26).contains(&x) && (3..29).contains(&y);
            let edge = inside && (x == 6 || x == 25 || y == 3 || y == 28);
            let line = (10..22).contains(&x) && [9, 10, 15, 16, 21, 22].contains(&y);
            let pixel: [u8; 4] = match (inside, edge || line) {
                (_, true) => [90, 94, 102, 255],
                (true, false) => [255, 255, 255, 255],
                _ => [0, 0, 0, 0],
            };
            rgba.extend(pixel);
        }
    }
    egui::IconData {
        rgba,
        width: 32,
        height: 32,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
    Previous,
    Next,
    First,
    Last,
    Scroll(Vec2),
    ZoomIn,
    ZoomOut,
    Print,
    Save,
    Help,
    Escape,
}

fn action_for(key: Key, modifiers: Modifiers, typing: bool) -> Option<Action> {
    // AltGr is Ctrl+Alt on Windows; never a shortcut.
    if modifiers.alt {
        return None;
    }
    let global = match key {
        Key::F1 => Some(Action::Help),
        Key::F10 => Some(Action::Print),
        Key::P if modifiers.command => Some(Action::Print),
        Key::S if modifiers.command => Some(Action::Save),
        _ => None,
    };
    if global.is_some() || typing {
        return global;
    }
    Some(match key {
        Key::PageUp => Action::Previous,
        Key::PageDown => Action::Next,
        Key::Home => Action::First,
        Key::End => Action::Last,
        Key::ArrowUp => Action::Scroll(vec2(0.0, -ARROW_STEP)),
        Key::ArrowDown => Action::Scroll(vec2(0.0, ARROW_STEP)),
        Key::ArrowLeft => Action::Scroll(vec2(-ARROW_STEP, 0.0)),
        Key::ArrowRight => Action::Scroll(vec2(ARROW_STEP, 0.0)),
        Key::Plus | Key::Equals => Action::ZoomIn,
        Key::Minus => Action::ZoomOut,
        Key::Escape => Action::Escape,
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialog {
    Keys,
    SaveFailed,
    NoSaver,
}

/// Set when rfd reports that neither the portal nor zenity could be used.
static NO_SAVE_DIALOG: AtomicBool = AtomicBool::new(false);

/// rfd returns `None` both for "cancelled" and for "nothing to show a dialog
/// with"; only its log tells them apart. Nothing is ever printed.
struct RfdErrors;

impl log::Log for RfdErrors {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.target().starts_with("rfd") && metadata.level() == log::Level::Error
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) && record.args().to_string().contains("zenity") {
            NO_SAVE_DIALOG.store(true, Ordering::SeqCst);
        }
    }

    fn flush(&self) {}
}

struct App {
    lang: Lang,
    pdf: Pdf,
    file_name: String,
    canvas: Canvas,
    print: Option<PrintDialog>,
    dialog: Option<Dialog>,
    actions: Vec<Action>,
    /// What is typed in the page field.
    page: String,
    typing: bool,
    saving: Option<Receiver<Option<Dialog>>>,
    /// The chosen file is being written: closing has to wait.
    writing: Arc<AtomicBool>,
    close_after_save: bool,
}

impl App {
    fn new(config: Config, ctx: &egui::Context) -> Self {
        Self {
            lang: config.lang,
            file_name: file_name(config.title.as_deref()),
            canvas: Canvas::new(config.pdf.clone(), ctx),
            pdf: config.pdf,
            print: None,
            dialog: None,
            actions: Vec::new(),
            page: String::new(),
            typing: false,
            saving: None,
            writing: Arc::default(),
            close_after_save: false,
        }
    }

    fn act(&mut self, action: Action, ctx: &egui::Context, frame: &eframe::Frame) {
        let current = self.canvas.current();
        match action {
            Action::Previous => self.canvas.jump(current.saturating_sub(1)),
            Action::Next => self.canvas.jump(current + 1),
            Action::First => self.canvas.jump(0),
            Action::Last => self.canvas.jump(usize::MAX),
            Action::Scroll(by) => self.canvas.scroll(by),
            Action::ZoomIn | Action::ZoomOut => {
                let zoom = view::step(self.canvas.zoom, action == Action::ZoomIn);
                self.canvas.set_zoom(Zoom::Fixed(zoom), None);
            }
            Action::Print => {
                let pages = self.canvas.page_count() as u32;
                if pages > 0 {
                    self.dialog = None;
                    self.print = Some(PrintDialog::new(
                        self.pdf.clone(),
                        pages,
                        current as u32 + 1,
                        self.lang,
                        ctx,
                    ));
                }
            }
            Action::Save => self.save(ctx, frame),
            Action::Help => {
                self.dialog = match self.dialog {
                    Some(Dialog::Keys) => None,
                    _ => Some(Dialog::Keys),
                };
            }
            Action::Escape => {
                if self.dialog.take().is_none() {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
    }

    /// Asks for a target and writes the original bytes there, off the UI thread.
    fn save(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.saving.is_some() {
            return;
        }
        let dialog = rfd::FileDialog::new()
            .set_parent(frame)
            .set_title(text::save(self.lang))
            .set_file_name(&self.file_name)
            .add_filter("PDF", &["pdf"]);
        let (sender, receiver) = channel();
        let (pdf, writing, ctx) = (self.pdf.clone(), self.writing.clone(), ctx.clone());
        std::thread::spawn(move || {
            NO_SAVE_DIALOG.store(false, Ordering::SeqCst);
            let failure = match dialog.save_file() {
                Some(path) => {
                    writing.store(true, Ordering::SeqCst);
                    let saved = write_whole(&path, &pdf).is_ok();
                    writing.store(false, Ordering::SeqCst);
                    (!saved).then_some(Dialog::SaveFailed)
                }
                None => NO_SAVE_DIALOG
                    .load(Ordering::SeqCst)
                    .then_some(Dialog::NoSaver),
            };
            let _ = sender.send(failure);
            ctx.request_repaint();
        });
        self.saving = Some(receiver);
    }

    fn bar(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        let lang = self.lang;
        let ctx = ui.ctx().clone();
        let area = ui.max_rect();
        let narrow = area.width() < NARROW;
        let row = |left: f32, width: f32| {
            UiBuilder::new()
                .max_rect(Rect::from_min_size(
                    egui::pos2(left, area.center().y - style::CONTROL_HEIGHT / 2.0),
                    vec2(width, style::CONTROL_HEIGHT),
                ))
                .layout(egui::Layout::left_to_right(egui::Align::Center))
        };
        let mut actions = Vec::new();

        let left = ui.scope_builder(row(area.left() + style::GAP, area.width()), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (icon, name, shortcut, action) in [
                (Icon::Print, text::print(lang), "F10, Ctrl+P", Action::Print),
                (Icon::Save, text::save(lang), "Ctrl+S", Action::Save),
            ] {
                let label = if narrow { "" } else { name };
                if style::flat_button(ui, icon, label, name)
                    .on_hover_text(format!("{name} ({shortcut})"))
                    .clicked()
                {
                    actions.push(action);
                }
            }
        });
        let left_end = left.response.rect.right();

        // Right group: minus, zoom, plus, help.
        let right_width = 3.0 * style::CONTROL_HEIGHT + ZOOM_WIDTH + 4.0;
        let right = area.right() - style::GAP - right_width;

        // Middle group, centred in the window unless the sides need the room.
        let count = self.canvas.page_count();
        let current = self.canvas.current();
        let total = format!("/ {count}");
        let font = egui::TextStyle::Body.resolve(ui.style());
        let total_width = ui
            .painter()
            .layout_no_wrap(total.clone(), font, egui::Color32::PLACEHOLDER)
            .size()
            .x;
        let width = 2.0 * style::CONTROL_HEIGHT + FIELD_WIDTH + total_width + 3.0 * 4.0;
        let middle = (area.center().x - width / 2.0)
            .min(right - width - 4.0)
            .max(left_end + 4.0);
        ui.scope_builder(row(middle, width), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let mut arrow = |ui: &mut egui::Ui, enabled, icon, name, shortcut, action| {
                ui.add_enabled_ui(enabled, |ui| {
                    if style::flat_button(ui, icon, "", name)
                        .on_hover_text(format!("{name} ({shortcut})"))
                        .clicked()
                    {
                        actions.push(action);
                    }
                });
            };
            arrow(
                ui,
                current > 0,
                Icon::Previous,
                text::previous(lang),
                "PgUp",
                Action::Previous,
            );
            self.page_field(ui);
            ui.label(egui::RichText::new(total).weak());
            arrow(
                ui,
                current + 1 < count,
                Icon::Next,
                text::next(lang),
                "PgDn",
                Action::Next,
            );
        });

        ui.scope_builder(row(right, right_width), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let name = text::zoom_out(lang);
            if style::flat_button(ui, Icon::Minus, "", name)
                .on_hover_text(format!("{name} (-)"))
                .clicked()
            {
                actions.push(Action::ZoomOut);
            }
            self.zoom_menu(ui);
            let name = text::zoom_in(lang);
            if style::flat_button(ui, Icon::Plus, "", name)
                .on_hover_text(format!("{name} (+)"))
                .clicked()
            {
                actions.push(Action::ZoomIn);
            }
            ui.add_space(4.0);
            let name = text::keys(lang);
            if style::flat_button(ui, Icon::Help, "", name)
                .on_hover_text(format!("{name} (F1)"))
                .clicked()
            {
                actions.push(Action::Help);
            }
        });

        for action in actions {
            self.act(action, &ctx, frame);
        }
    }

    fn page_field(&mut self, ui: &mut egui::Ui) {
        if !self.typing {
            self.page = (self.canvas.current() + 1).to_string();
        }
        let mut output = egui::TextEdit::singleline(&mut self.page)
            .id_salt("page")
            .char_limit(6)
            .align(egui::Align2::CENTER_CENTER)
            .desired_width(FIELD_WIDTH - 8.0)
            .min_size(vec2(FIELD_WIDTH, style::CONTROL_HEIGHT))
            .show(ui);
        let response = output.response.response;
        let name = text::page_number(self.lang);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::TextInput, true, name.to_owned())
        });
        if response.gained_focus() {
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(self.page.chars().count()),
            );
            output.state.cursor.set_char_range(Some(all));
            output.state.store(ui.ctx(), response.id);
        }
        if response.lost_focus()
            && ui.input(|i| i.key_pressed(Key::Enter))
            && let Ok(page) = self.page.trim().parse::<usize>()
        {
            self.canvas.jump(page.saturating_sub(1));
        }
        self.typing = response.has_focus();
    }

    fn zoom_menu(&mut self, ui: &mut egui::Ui) {
        let label = format!("{:.0}%", self.canvas.zoom * 100.0);
        let response = style::menu_button(ui, &label, text::zoom(self.lang), ZOOM_WIDTH)
            .on_hover_text(text::zoom(self.lang));
        egui::Popup::menu(&response).show(|ui| {
            ui.set_min_width(150.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            let current = self.canvas.current();
            let mut item = |ui: &mut egui::Ui, mode: Zoom, label: &str| {
                let chosen = match (self.canvas.mode, mode) {
                    (Zoom::FitWidth(_), Zoom::FitWidth(_)) => true,
                    (Zoom::FitPage(_), Zoom::FitPage(_)) => true,
                    (now, mode) => now == mode,
                };
                if ui.add(egui::Button::selectable(chosen, label)).clicked() {
                    self.canvas.set_zoom(mode, None);
                }
            };
            item(ui, Zoom::FitWidth(current), text::fit_width(self.lang));
            item(ui, Zoom::FitPage(current), text::fit_page(self.lang));
            ui.separator();
            for percent in [50u16, 75, 100, 125, 150, 200, 400] {
                let mode = Zoom::Fixed(f32::from(percent) / 100.0);
                item(ui, mode, &format!("{percent}%"));
            }
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(print) = &mut self.print
            && !print.show(ctx)
        {
            self.print = None;
        }
        let Some(dialog) = self.dialog else { return };
        let lang = self.lang;
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(20);
        egui::Modal::new(egui::Id::unique("dialog"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(360.0);
                match dialog {
                    Dialog::Keys => keys(ui, lang),
                    Dialog::SaveFailed => {
                        ui.label(text::save_failed(lang));
                    }
                    Dialog::NoSaver => {
                        ui.label(text::no_save_dialog(lang));
                    }
                }
                ui.add_space(style::GAP);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close = style::primary_button(ui, text::close(lang));
                        if ui.memory(|m| m.focused().is_none()) {
                            close.request_focus();
                        }
                        if close.clicked() {
                            self.dialog = None;
                        }
                    });
                });
            });
    }
}

fn keys(ui: &mut egui::Ui, lang: Lang) {
    ui.label(egui::RichText::new(text::keys(lang)).heading());
    ui.add_space(style::GAP);
    egui::Grid::new("keys")
        .num_columns(2)
        .spacing([24.0, 6.0])
        .show(ui, |ui| {
            for (key, what) in [
                ("PgUp, PgDn", text::key_pages(lang)),
                ("Home, End", text::key_ends(lang)),
                (text::key_arrows(lang), text::key_scroll(lang)),
                ("+, -", text::zoom(lang)),
                (text::key_wheel(lang), text::zoom(lang)),
                ("F10, Ctrl+P", text::print(lang)),
                ("Ctrl+S", text::save(lang)),
                ("F1", text::key_help(lang)),
                ("Esc", text::key_escape(lang)),
            ] {
                ui.label(egui::RichText::new(key).strong());
                ui.label(what);
                ui.end_row();
            }
        });
}

impl eframe::App for App {
    /// Our keys and the wheel over the pages are taken before egui sees them:
    /// arrows must not move the focus, and the wheel must not be smoothed.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // The print dialog and an open menu get everything.
        if self.print.is_some() || egui::Popup::is_any_open(ctx) {
            return;
        }
        let over_pages = self.dialog.is_none()
            && ctx.input(|i| {
                i.pointer
                    .latest_pos()
                    .is_some_and(|p| self.canvas.rect.contains(p))
            });
        let line = ctx.options(|o| o.input_options.line_scroll_speed);
        raw.events.retain(|event| match *event {
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                let action = action_for(key, modifiers, self.typing).filter(|a| {
                    self.dialog.is_none() || matches!(a, Action::Help | Action::Escape)
                });
                self.actions.extend(action);
                action.is_none()
            }
            Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } if over_pages => {
                let mut delta = delta
                    * match unit {
                        MouseWheelUnit::Point => 1.0,
                        MouseWheelUnit::Line => line,
                        MouseWheelUnit::Page => self.canvas.rect.height(),
                    };
                if modifiers.command {
                    let zoom = self.canvas.zoom * (delta.y / 200.0).exp();
                    let zoom = zoom.clamp(view::ZOOM_MIN, view::ZOOM_MAX);
                    let pointer = ctx.input(|i| i.pointer.latest_pos());
                    self.canvas.set_zoom(Zoom::Fixed(zoom), pointer);
                    // So that several notches in one frame add up.
                    self.canvas.zoom = zoom;
                } else {
                    if modifiers.shift && delta.x == 0.0 {
                        delta = vec2(delta.y, 0.0);
                    }
                    self.canvas.scroll(-delta);
                }
                false
            }
            _ => true,
        });
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        for action in std::mem::take(&mut self.actions) {
            self.act(action, &ctx, frame);
        }
        if let Some(failure) = self.saving.as_ref().and_then(|r| r.try_recv().ok()) {
            self.saving = None;
            if failure.is_some() {
                self.dialog = failure;
                self.close_after_save = false;
            } else if self.close_after_save {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if let Some(print) = self.print.as_mut().filter(|p| p.is_printing()) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                print.request_close();
            } else if self.writing.load(Ordering::SeqCst) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.close_after_save = true;
            }
        }

        egui::Panel::top("bar")
            .exact_size(BAR)
            .frame(egui::Frame::NONE.fill(ui.visuals().panel_fill))
            .show(ui, |ui| self.bar(ui, frame));
        let backdrop = style::colors(ui.visuals().dark_mode).backdrop;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(backdrop))
            .show(ui, |ui| self.canvas.show(ui));
        self.dialogs(&ctx);
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }
}

/// The suggested name for Save: the title made safe on both systems.
fn file_name(title: Option<&str>) -> String {
    let cleaned: String = title
        .unwrap_or_default()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .take(80)
        .collect();
    let cleaned = cleaned.trim_matches([' ', '.']);
    let cleaned = if cleaned.to_ascii_lowercase().ends_with(".pdf") {
        &cleaned[..cleaned.len() - 4]
    } else {
        cleaned
    };
    let stem = cleaned.split('.').next().unwrap_or_default().trim();
    // Names Windows keeps for devices, with any extension.
    let reserved = matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
    ) || (stem.len() == 4
        && (stem[..3].eq_ignore_ascii_case("COM") || stem[..3].eq_ignore_ascii_case("LPT"))
        && stem.ends_with(|c: char| c.is_ascii_digit()));
    match cleaned {
        "" => "Papir.pdf".to_owned(),
        name if reserved => format!("_{name}.pdf"),
        name => format!("{name}.pdf"),
    }
}

/// Writes beside the target and renames, so that a failed save never leaves a
/// broken file, nor damages one that was there.
fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temporary = path.with_file_name(format!(".papir-{}.tmp", std::process::id()));
    let result = std::fs::File::create_new(&temporary)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&temporary, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggested_names() {
        assert_eq!(file_name(Some("Računi 12.2026")), "Računi 12.2026.pdf");
        assert_eq!(file_name(Some("a/b: c?.pdf")), "a_b_ c_.pdf");
        assert_eq!(file_name(Some(" .. ")), "Papir.pdf");
        assert_eq!(file_name(Some("con")), "_con.pdf");
        assert_eq!(file_name(Some("Com1.x")), "_Com1.x.pdf");
        assert_eq!(file_name(None), "Papir.pdf");
    }

    #[test]
    fn keys_while_typing() {
        assert_eq!(action_for(Key::Minus, Modifiers::NONE, true), None);
        assert_eq!(action_for(Key::Escape, Modifiers::NONE, true), None);
        assert_eq!(
            action_for(Key::F1, Modifiers::NONE, true),
            Some(Action::Help)
        );
        assert_eq!(action_for(Key::S, Modifiers::NONE, false), None);
    }

    #[test]
    fn save_replaces_or_leaves_nothing() {
        let dir = std::env::temp_dir().join(format!("papir-save-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        let target = dir.join("a.pdf");
        std::fs::write(&target, b"old").unwrap();
        write_whole(&target, b"new").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        // A folder cannot be replaced by a file.
        assert!(write_whole(&dir.join("folder"), b"x").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
