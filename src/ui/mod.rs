//! The window. Everything is drawn by egui, so it looks the same on Windows
//! and Linux. The UI thread never calls PDFium or the print system itself.

mod app;
mod print_dialog;
mod style;
mod text;
mod view;
mod window;

pub use app::run;

use crate::print::Pdf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    Bs,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

/// What the command line asked for, with the file already in memory.
pub struct Config {
    pub title: Option<String>,
    pub lang: Lang,
    pub theme: Theme,
    pub pdf: Pdf,
}
