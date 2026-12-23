//! The print dialog. Stub: to be written.

use super::Lang;
use crate::print::Pdf;

pub struct PrintDialog;

impl PrintDialog {
    pub fn new(
        _pdf: Pdf,
        _page_count: u32,
        _current_page: u32,
        _lang: Lang,
        _ctx: &egui::Context,
    ) -> Self {
        Self
    }

    /// False when the dialog is finished and must be dropped.
    pub fn show(&mut self, _ctx: &egui::Context) -> bool {
        false
    }

    /// The job has not been handed to the print system yet.
    pub fn is_printing(&self) -> bool {
        false
    }

    /// Esc or window close: close, or ask whether to cancel the running job.
    pub fn request_close(&mut self) {}
}
