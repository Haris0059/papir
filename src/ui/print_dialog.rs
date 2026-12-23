//! The print dialog. The print system is only ever called on worker threads.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use egui::{Button, ComboBox, Key, Modifiers, RichText, TextEdit};

use super::{Lang, style, text};
use crate::print::{self, Duplex, Error, Job, Pdf, Printer, Progress};

const WIDTH: f32 = 380.0;
const FIELD: f32 = WIDTH - 90.0 - 16.0;
const BUTTON: f32 = 104.0;
const MARGIN: i8 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pages {
    All,
    Current,
    Range,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RangeError {
    Empty,
    Invalid,
    Reversed,
    Outside,
}

/// "1-5,9", "5-" (to the end), "-5" (from the start) into the ascending,
/// non-overlapping ranges a [`Job`] wants.
fn parse_ranges(input: &str, pages: u32) -> Result<Vec<(u32, u32)>, RangeError> {
    let number = |s: &str| {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(RangeError::Invalid);
        }
        match s.parse() {
            Ok(n) if (1..=pages).contains(&n) => Ok(n),
            _ => Err(RangeError::Outside),
        }
    };
    let mut ranges = Vec::new();
    for part in input.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (first, last) = match part.split_once('-') {
            None => (number(part)?, number(part)?),
            Some((a, b)) => match (a.trim(), b.trim()) {
                ("", "") => return Err(RangeError::Invalid),
                ("", b) => (1, number(b)?),
                (a, "") => (number(a)?, pages),
                (a, b) => (number(a)?, number(b)?),
            },
        };
        if first > last {
            return Err(RangeError::Reversed);
        }
        ranges.push((first, last));
    }
    ranges.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::new();
    for (first, last) in ranges {
        match merged.last_mut() {
            Some(previous) if first <= previous.1.saturating_add(1) => {
                previous.1 = previous.1.max(last);
            }
            _ => merged.push((first, last)),
        }
    }
    if merged.is_empty() {
        return Err(RangeError::Empty);
    }
    Ok(merged)
}

fn parse_copies(input: &str) -> Option<u32> {
    input.parse().ok().filter(|n| (1..=999).contains(n))
}

/// Plain words for the reasons `print` gives. They start with fixed texts, some
/// followed by what CUPS said.
fn explain(reason: &str) -> fn(Lang) -> &'static str {
    let is = |starts: &[&str]| starts.iter().any(|start| reason.starts_with(start));
    if is(&["CUPS is not installed"]) {
        text::cups_missing
    } else if is(&["cannot connect to CUPS"]) {
        text::cups_unreachable
    } else if is(&["cannot list printers"]) {
        text::no_printer_list
    } else if is(&["CUPS refused", "CUPS did not accept"]) {
        text::job_refused
    } else if is(&["CUPS aborted", "CUPS stopped"]) {
        text::job_aborted
    } else if is(&["the job was canceled in CUPS"]) {
        text::job_removed
    } else if is(&[
        "cannot open the printer",
        "printer settings unavailable",
        "printer refused the settings",
        "printer reports no resolution",
    ]) {
        text::printer_unusable
    } else {
        text::check_printer
    }
}

/// Runs a blocking print system call; a panic becomes an ordinary error.
fn guarded<T>(work: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    catch_unwind(AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err(Error::Failed("internal error".into())))
}

/// The panic hook in `main` lets a thread of this name fail without ending the
/// program. If none can be started, the dropped channel reports the failure.
fn worker(work: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name("print".into()).spawn(work);
}

enum Message {
    Progress(Progress),
    Done(Result<(), Error>),
}

enum State {
    Loading(Receiver<Result<Vec<Printer>, Error>>),
    Setup,
    Printing {
        messages: Receiver<Message>,
        cancel: Arc<AtomicBool>,
        progress: Option<Progress>,
        /// The "stop printing?" question is open.
        asking: bool,
    },
    /// Something to tell the user before the dialog goes away.
    Failed(Error),
    /// Cancel was asked for after the job was complete.
    TooLate,
    Closed,
}

pub struct PrintDialog {
    pdf: Pdf,
    page_count: u32,
    current_page: u32,
    lang: Lang,
    state: State,
    printers: Vec<Printer>,
    printer: usize,
    pages: Pages,
    range: String,
    copies: String,
    duplex: Duplex,
    /// Set by `request_close`, handled once in the next `show`.
    close_requested: bool,
    /// Give the keyboard to the default button when it is next drawn.
    focus_default: bool,
    /// The button on which Enter must do what the button says.
    cancel_id: Option<egui::Id>,
    ctx: egui::Context,
}

impl PrintDialog {
    pub fn new(
        pdf: Pdf,
        page_count: u32,
        current_page: u32,
        lang: Lang,
        ctx: &egui::Context,
    ) -> Self {
        let (sender, receiver) = channel();
        let repaint = ctx.clone();
        worker(move || {
            let _ = sender.send(guarded(print::printers));
            repaint.request_repaint();
        });
        Self::with_state(
            pdf,
            page_count,
            current_page,
            lang,
            ctx,
            State::Loading(receiver),
        )
    }

    fn with_state(
        pdf: Pdf,
        page_count: u32,
        current_page: u32,
        lang: Lang,
        ctx: &egui::Context,
        state: State,
    ) -> Self {
        Self {
            pdf,
            page_count,
            current_page,
            lang,
            state,
            printers: Vec::new(),
            printer: 0,
            pages: Pages::All,
            range: String::new(),
            copies: "1".into(),
            duplex: Duplex::PrinterDefault,
            close_requested: false,
            focus_default: false,
            cancel_id: None,
            ctx: ctx.clone(),
        }
    }

    /// The job has not been handed to the print system yet.
    pub fn is_printing(&self) -> bool {
        matches!(&self.state, State::Printing { progress, .. } if *progress != Some(Progress::Processing))
    }

    /// Esc or window close: close, or ask whether to cancel the running job.
    pub fn request_close(&mut self) {
        self.close_requested = true;
        self.ctx.request_repaint();
    }

    fn close_now(&mut self) {
        let printing = self.is_printing();
        match &mut self.state {
            // A second Esc answers the question with its default, No.
            State::Printing { asking, .. } if printing => {
                *asking = !*asking;
                self.focus_default = *asking;
            }
            _ => self.state = State::Closed,
        }
    }

    fn printers_loaded(&mut self, result: Result<Vec<Printer>, Error>) {
        match result {
            Ok(printers) if printers.is_empty() => self.state = State::Failed(Error::NoPrinter),
            Ok(printers) => {
                self.printer = printers.iter().position(|p| p.is_default).unwrap_or(0);
                self.printers = printers;
                self.state = State::Setup;
            }
            Err(error) => self.state = State::Failed(error),
        }
        self.focus_default = true;
    }

    fn finished(&mut self, result: Result<(), Error>) {
        let cancelled =
            matches!(&self.state, State::Printing { cancel, .. } if cancel.load(Ordering::Relaxed));
        self.state = match result {
            // Like other readers, say nothing when it simply worked.
            Ok(()) if !cancelled => State::Closed,
            Ok(()) => State::TooLate,
            Err(error) => State::Failed(error),
        };
        self.focus_default = true;
    }

    /// Takes over what the workers have sent since the last frame.
    fn receive(&mut self) {
        let lost = || Error::Failed("internal error".into());
        match &mut self.state {
            State::Loading(receiver) => match receiver.try_recv() {
                Ok(result) => self.printers_loaded(result),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.printers_loaded(Err(lost()));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            },
            State::Printing {
                messages, progress, ..
            } => loop {
                match messages.try_recv() {
                    Ok(Message::Progress(new)) => *progress = Some(new),
                    Ok(Message::Done(result)) => return self.finished(result),
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        return self.finished(Err(lost()));
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => return,
                }
            },
            _ => {}
        }
    }

    /// `None` while a field is wrong.
    fn job(&self) -> Option<Job> {
        let ranges = match self.pages {
            Pages::All => vec![(1, self.page_count)],
            Pages::Current => vec![(self.current_page, self.current_page)],
            Pages::Range => parse_ranges(&self.range, self.page_count).ok()?,
        };
        Some(Job {
            printer: self.printers.get(self.printer)?.id.clone(),
            ranges,
            copies: parse_copies(&self.copies)?,
            duplex: self.duplex,
            output: None,
        })
    }

    fn start(&mut self) {
        let Some(job) = self.job() else { return };
        let (sender, messages): (Sender<Message>, _) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (pdf, flag, repaint) = (self.pdf.clone(), cancel.clone(), self.ctx.clone());
        worker(move || {
            let result = guarded(|| {
                let mut report = |progress| {
                    let _ = sender.send(Message::Progress(progress));
                    repaint.request_repaint();
                };
                print::print(pdf, &job, &mut report, &flag)
            });
            let _ = sender.send(Message::Done(result));
            repaint.request_repaint();
        });
        self.state = State::Printing {
            messages,
            cancel,
            progress: None,
            asking: false,
        };
    }

    /// False when the dialog is finished and must be dropped.
    pub fn show(&mut self, ctx: &egui::Context) -> bool {
        self.receive();

        // Esc and Enter are ours, unless an open list wants them.
        let popup = egui::Popup::is_any_open(ctx);
        let escape = !popup && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        if std::mem::take(&mut self.close_requested) | escape {
            self.close_now();
        }
        // Enter prints from every field; taken before the widgets can use it.
        let enter = !popup
            && matches!(self.state, State::Setup)
            && ctx.memory(|m| m.focused()) != self.cancel_id
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));

        if matches!(self.state, State::Closed) {
            return false;
        }
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(MARGIN);
        egui::Modal::new(egui::Id::unique("print"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(WIDTH);
                // Ids per screen, or the focus on Print would move to the button
                // that takes its place and a second Enter would cancel.
                ui.push_id(std::mem::discriminant(&self.state), |ui| match self.state {
                    State::Loading(_) | State::Setup => self.setup(ui),
                    State::Printing { .. } => self.printing(ui),
                    State::Failed(_) | State::TooLate => self.message(ui),
                    State::Closed => {}
                });
            });
        if enter {
            self.start();
            ctx.request_repaint();
        }
        !matches!(self.state, State::Closed)
    }

    fn setup(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let loading = matches!(self.state, State::Loading(_));
        heading(ui, text::print(lang));
        egui::Grid::new("print fields")
            .num_columns(2)
            .spacing([16.0, style::GAP + 4.0])
            .min_col_width(90.0)
            .min_row_height(style::CONTROL_HEIGHT)
            .show(ui, |ui| {
                let label = ui.label(text::printer(lang)).id;
                if loading {
                    ui.weak(text::loading_printers(lang));
                } else {
                    let names: Vec<String> = self
                        .printers
                        .iter()
                        .map(|p| match p.is_default {
                            true => format!("{} ({})", p.label, text::default_printer(lang)),
                            false => p.label.clone(),
                        })
                        .collect();
                    choice(ui, label, &mut self.printer, &names);
                }
                ui.end_row();
                if !loading && !self.printers.iter().any(|p| p.is_default) {
                    ui.label("");
                    note(ui, text::no_default_printer(lang));
                    ui.end_row();
                }

                let label = ui.label(text::pages(lang)).id;
                let mut index = self.pages as usize;
                let names = [
                    format!("{} ({})", text::all_pages(lang), self.page_count),
                    format!("{} ({})", text::current_page(lang), self.current_page),
                    text::page_range(lang).to_owned(),
                ];
                choice(ui, label, &mut index, &names);
                self.pages = [Pages::All, Pages::Current, Pages::Range][index];
                ui.end_row();

                let ranged = self.pages == Pages::Range;
                ui.label("");
                ui.add_enabled(
                    ranged,
                    TextEdit::singleline(&mut self.range)
                        .hint_text(text::range_hint(lang))
                        .desired_width(FIELD)
                        .min_size(egui::vec2(0.0, style::CONTROL_HEIGHT))
                        .align(egui::Align2::LEFT_CENTER),
                )
                .labelled_by(label);
                ui.end_row();
                if ranged && let Err(error) = parse_ranges(&self.range, self.page_count) {
                    ui.label("");
                    let message = match error {
                        RangeError::Empty => text::range_empty(lang).to_owned(),
                        RangeError::Invalid => text::range_invalid(lang).to_owned(),
                        RangeError::Reversed => text::range_reversed(lang).to_owned(),
                        RangeError::Outside => text::range_outside(lang, self.page_count),
                    };
                    if error == RangeError::Empty {
                        note(ui, &message);
                    } else {
                        error_note(ui, &message);
                    }
                    ui.end_row();
                }

                let label = ui.label(text::copies(lang)).id;
                self.copies_field(ui, label);
                ui.end_row();
                if parse_copies(&self.copies).is_none() {
                    ui.label("");
                    error_note(ui, text::copies_invalid(lang));
                    ui.end_row();
                }

                let label = ui.label(text::two_sided(lang)).id;
                const SIDES: [Duplex; 4] = [
                    Duplex::PrinterDefault,
                    Duplex::Off,
                    Duplex::LongEdge,
                    Duplex::ShortEdge,
                ];
                let mut index = SIDES.iter().position(|&d| d == self.duplex).unwrap_or(0);
                let names = SIDES.map(|d| text::duplex(lang, d).to_owned());
                choice(ui, label, &mut index, &names);
                self.duplex = SIDES[index];
                ui.end_row();
            });

        ui.add_space(style::GAP);
        note(ui, text::real_size(lang));
        ui.add_space(style::GAP);
        let ready = self.job().is_some();
        let (print, cancel) = buttons(ui, |ui| {
            let print = ui.add_enabled_ui(ready, |ui| style::primary_button(ui, text::print(lang)));
            let cancel = flat(ui, text::cancel(lang));
            (print.inner, cancel)
        });
        if ready && self.focus_default {
            print.request_focus();
            self.focus_default = false;
        }
        self.cancel_id = Some(cancel.id);
        if print.clicked() {
            self.start();
        } else if cancel.clicked() {
            self.state = State::Closed;
        }
    }

    fn copies_field(&mut self, ui: &mut egui::Ui, label: egui::Id) {
        let lang = self.lang;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let mut step = 0;
            if style::flat_button(ui, style::Icon::Minus, "", text::fewer(lang)).clicked() {
                step = -1;
            }
            let field = ui
                .add(
                    TextEdit::singleline(&mut self.copies)
                        .char_limit(3)
                        .desired_width(36.0)
                        .align(egui::Align2::CENTER_CENTER)
                        .min_size(egui::vec2(0.0, style::CONTROL_HEIGHT)),
                )
                .labelled_by(label);
            if style::flat_button(ui, style::Icon::Plus, "", text::more(lang)).clicked() {
                step = 1;
            }
            if field.has_focus() {
                lock_keys(ui, field.id, true, false);
                step += ui.input(|i| {
                    i.num_presses(Key::ArrowUp) as i32 - i.num_presses(Key::ArrowDown) as i32
                });
            }
            self.copies.retain(|c| c.is_ascii_digit());
            if step != 0 {
                let copies: i32 = self.copies.parse().unwrap_or(1);
                self.copies = (copies + step).clamp(1, 999).to_string();
            }
        });
    }

    fn printing(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let State::Printing {
            cancel,
            progress,
            asking,
            ..
        } = &mut self.state
        else {
            return;
        };
        let cancelling = cancel.load(Ordering::Relaxed);
        if *asking && !cancelling {
            heading(ui, text::stop_question(lang));
            let (no, yes) = buttons(ui, |ui| {
                (
                    style::primary_button(ui, text::no(lang)),
                    flat(ui, text::yes(lang)),
                )
            });
            if std::mem::take(&mut self.focus_default) {
                no.request_focus();
            }
            if yes.clicked() {
                cancel.store(true, Ordering::Relaxed);
                *asking = false;
            } else if no.clicked() {
                *asking = false;
            }
            return;
        }

        heading(ui, text::printing(lang));
        let (status, fraction) = match *progress {
            None => (text::preparing(lang).to_owned(), 0.0),
            Some(Progress::Pages { done, total }) => (
                text::page_of(lang, done, total),
                done as f32 / total.max(1) as f32,
            ),
            Some(Progress::Bytes { done, total }) => {
                let fraction = done as f32 / total.max(1) as f32;
                (text::sending(lang, (fraction * 100.0) as u32), fraction)
            }
            Some(Progress::Processing) => (text::processing(lang).to_owned(), 1.0),
        };
        ui.label(if cancelling {
            text::cancelling(lang)
        } else {
            &status
        });
        let accent = style::colors(ui.visuals().dark_mode).accent;
        ui.add(
            egui::ProgressBar::new(fraction)
                .desired_height(8.0)
                .corner_radius(4)
                .fill(accent),
        );
        ui.add_space(style::GAP);
        let stop = buttons(ui, |ui| {
            ui.add_enabled_ui(!cancelling, |ui| flat(ui, text::cancel(lang)))
                .inner
        });
        self.cancel_id = Some(stop.id);
        if stop.clicked() {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    fn message(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let (title, detail, reason) = match &self.state {
            State::TooLate => (text::too_late(lang), "", ""),
            State::Failed(Error::NoPrinter) => {
                (text::no_printer(lang), text::no_printer_help(lang), "")
            }
            State::Failed(Error::PrinterNotFound) => {
                (text::not_found(lang), text::not_found_help(lang), "")
            }
            State::Failed(Error::Cancelled) => (text::cancelled(lang), "", ""),
            State::Failed(Error::Failed(reason)) => {
                (text::failed(lang), explain(reason)(lang), reason.as_str())
            }
            State::Failed(Error::Held(_)) => (text::held(lang), text::held_help(lang), ""),
            _ => return,
        };
        heading(ui, title);
        if !detail.is_empty() {
            ui.label(detail);
        }
        if !reason.is_empty() {
            let weak = ui.visuals().weak_text_color();
            ui.add(egui::Label::new(RichText::new(reason).small().color(weak)).wrap());
        }
        ui.add_space(style::GAP);
        let close = buttons(ui, |ui| style::primary_button(ui, text::close(lang)));
        if std::mem::take(&mut self.focus_default) {
            close.request_focus();
        }
        if close.clicked() {
            self.state = State::Closed;
        }
    }
}

fn heading(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title).size(17.0).strong());
    ui.add_space(style::GAP);
}

fn note(ui: &mut egui::Ui, message: &str) {
    let weak = ui.visuals().weak_text_color();
    ui.add(egui::Label::new(RichText::new(message).color(weak)).wrap());
}

fn error_note(ui: &mut egui::Ui, message: &str) {
    let error = ui.visuals().error_fg_color;
    ui.add(egui::Label::new(RichText::new(message).color(error)).wrap());
}

fn flat(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        Button::new(label)
            .frame_when_inactive(false)
            .min_size(egui::vec2(BUTTON, style::CONTROL_HEIGHT)),
    )
}

/// The buttons of a dialog, at the bottom right. Add the accent one first: it
/// is then also first in the Tab order.
fn buttons<T>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> T) -> T {
    let id = ui.scope_id().with("buttons");
    let width: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().button_padding.x = 24.0;
        ui.add_space((ui.available_width() - width).max(0.0));
        let start = ui.cursor().left();
        let result = add(ui);
        let used = ui.min_rect().right() - start;
        if used != width {
            ui.data_mut(|d| d.insert_temp(id, used));
            ui.ctx().request_discard("dialog buttons");
        }
        result
    })
    .inner
}

/// Keeps the arrow keys, and for a list also Esc, from moving the focus away.
fn lock_keys(ui: &egui::Ui, id: egui::Id, arrows: bool, escape: bool) {
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            egui::EventFilter {
                vertical_arrows: arrows,
                horizontal_arrows: arrows,
                tab: false,
                escape,
            },
        );
    });
}

/// A drop-down that the arrow keys change directly while it has the keyboard.
fn choice(ui: &mut egui::Ui, label: egui::Id, index: &mut usize, names: &[String]) {
    let response = ComboBox::from_id_salt(label)
        .width(FIELD)
        .truncate()
        .selected_text(names[*index].as_str())
        .show_ui(ui, |ui| {
            for (i, name) in names.iter().enumerate() {
                ui.selectable_value(index, i, name);
            }
        })
        .response
        .labelled_by(label);
    if response.has_focus() {
        let closed = !egui::Popup::is_any_open(ui.ctx());
        // Esc must not drop the focus: it may only be closing the open list.
        lock_keys(ui, response.id, closed, true);
        if closed {
            let (up, down) = ui.input(|i| {
                (
                    i.num_presses(Key::ArrowUp) + i.num_presses(Key::ArrowLeft),
                    i.num_presses(Key::ArrowDown) + i.num_presses(Key::ArrowRight),
                )
            });
            *index = (*index + down).saturating_sub(up).min(names.len() - 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dialog(state: State) -> PrintDialog {
        PrintDialog::with_state(
            Vec::new().into(),
            109,
            12,
            Lang::Bs,
            &egui::Context::default(),
            state,
        )
    }

    fn printing(progress: Option<Progress>) -> PrintDialog {
        dialog(State::Printing {
            messages: channel().1,
            cancel: Arc::default(),
            progress,
            asking: false,
        })
    }

    fn printer(id: &str, is_default: bool) -> Printer {
        Printer {
            id: id.into(),
            label: id.into(),
            is_default,
        }
    }

    #[test]
    fn ranges_are_sorted_and_merged() {
        let ok = |input| parse_ranges(input, 109).unwrap();
        assert_eq!(ok("1-5,9"), [(1, 5), (9, 9)]);
        assert_eq!(ok(" 9 , 1 - 5 "), [(1, 5), (9, 9)]);
        assert_eq!(ok("105-"), [(105, 109)]);
        assert_eq!(ok("-5"), [(1, 5)]);
        assert_eq!(ok("3-7,1-4,8,8,"), [(1, 8)]);
        assert_eq!(ok("1-109,5"), [(1, 109)]);
    }

    #[test]
    fn bad_ranges_are_rejected() {
        use RangeError::{Empty, Invalid, Outside, Reversed};
        for (input, error) in [
            ("", Empty),
            (" , ", Empty),
            ("-", Invalid),
            ("a", Invalid),
            ("+5", Invalid),
            ("1 2", Invalid),
            ("1-2-3", Invalid),
            ("1;2", Invalid),
            ("5-1", Reversed),
            ("0", Outside),
            ("110", Outside),
            ("200-", Outside),
            ("99999999999", Outside),
        ] {
            assert_eq!(parse_ranges(input, 109), Err(error), "{input:?}");
        }
    }

    #[test]
    fn the_job_follows_the_fields() {
        let mut d = dialog(State::Setup);
        assert!(d.job().is_none(), "no printer yet");
        d.printers_loaded(Ok(vec![printer("a", false), printer("b", true)]));
        let job = d.job().unwrap();
        assert_eq!((job.printer.as_str(), job.copies), ("b", 1));
        assert_eq!(job.ranges, [(1, 109)]);
        assert!(job.output.is_none());
        d.pages = Pages::Current;
        assert_eq!(d.job().unwrap().ranges, [(12, 12)]);
        d.pages = Pages::Range;
        assert!(d.job().is_none());
        d.range = "2-3".into();
        assert_eq!(d.job().unwrap().ranges, [(2, 3)]);
        for copies in ["", "0", "1000"] {
            d.copies = copies.into();
            assert!(d.job().is_none(), "{copies:?}");
        }
    }

    #[test]
    fn without_a_default_the_first_printer_is_chosen() {
        let mut d = dialog(State::Setup);
        d.printers_loaded(Ok(vec![printer("a", false), printer("b", false)]));
        assert_eq!(d.job().unwrap().printer, "a");
        d.printers_loaded(Ok(Vec::new()));
        assert!(matches!(d.state, State::Failed(Error::NoPrinter)));
    }

    #[test]
    fn closing_while_printing_asks_and_a_second_esc_says_no() {
        let mut d = printing(None);
        d.close_now();
        assert!(matches!(d.state, State::Printing { asking: true, .. }));
        d.close_now();
        assert!(matches!(d.state, State::Printing { asking: false, .. }));
        assert!(d.is_printing());
    }

    #[test]
    fn closing_otherwise_closes() {
        for mut d in [
            dialog(State::Setup),
            dialog(State::Failed(Error::Cancelled)),
            printing(Some(Progress::Processing)),
        ] {
            assert!(!d.is_printing());
            d.close_now();
            assert!(matches!(d.state, State::Closed));
        }
    }

    #[test]
    fn results() {
        let mut d = printing(None);
        d.finished(Ok(()));
        assert!(matches!(d.state, State::Closed));

        let mut d = printing(None);
        if let State::Printing { cancel, .. } = &d.state {
            cancel.store(true, Ordering::Relaxed);
        }
        d.finished(Ok(()));
        assert!(matches!(d.state, State::TooLate));

        // The worker is gone without a result.
        let mut d = printing(None);
        d.receive();
        assert!(matches!(d.state, State::Failed(Error::Failed(_))));
    }

    #[test]
    fn known_failures_are_explained() {
        let of = |reason| explain(reason)(Lang::En);
        assert_eq!(
            of("CUPS refused the job: not accepting jobs"),
            text::job_refused(Lang::En)
        );
        assert_eq!(
            of("CUPS stopped the job (none)"),
            text::job_aborted(Lang::En)
        );
        assert_eq!(
            of("cannot connect to CUPS; is the service running?"),
            text::cups_unreachable(Lang::En)
        );
        assert_eq!(of("something new"), text::check_printer(Lang::En));
    }

    #[test]
    fn a_panic_in_a_worker_is_an_error() {
        let result: Result<(), Error> = guarded(|| panic!("test"));
        assert_eq!(result, Err(Error::Failed("internal error".into())));
    }
}
