//! Printing: one interface, one implementation per operating system.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{print, printers};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{print, printers};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Printer {
    /// Name passed back in [`Job::printer`].
    pub id: String,
    /// Name shown to the user.
    pub label: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Duplex {
    /// Leave the choice to the printer's own settings.
    #[default]
    PrinterDefault,
    Off,
    LongEdge,
    ShortEdge,
}

#[derive(Debug, Clone)]
pub struct Job {
    pub printer: String,
    /// Inclusive, 1-based, ascending, not overlapping, inside the document.
    pub ranges: Vec<(u32, u32)>,
    pub copies: u32,
    pub duplex: Duplex,
    /// Windows only: write the printer output here (used by the tests with
    /// "Microsoft Print to PDF", which would otherwise ask for a file name).
    pub output: Option<PathBuf>,
}

/// Progress reports. `done` and `total` count what the caller can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// Windows: pages handed to the print system.
    Pages { done: u32, total: u32 },
    /// Linux: bytes handed to CUPS.
    Bytes { done: u64, total: u64 },
    /// Linux: CUPS has the whole job and is processing it.
    Processing,
}

/// Messages must never contain file names or document contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NoPrinter,
    PrinterNotFound,
    Cancelled,
    /// The print system refused or aborted the job; short technical reason.
    Failed(String),
    /// Linux: CUPS has the whole job, but the printer is unavailable. The job
    /// stays queued and prints later, so the user must not send it again.
    Held(String),
}

/// Shared input of every `print` implementation:
/// `print(pdf, &job, &mut on_progress, &cancel)`, blocking, called on a worker
/// thread. Returns `Ok` only when the print system accepted every page.
pub type Pdf = Arc<[u8]>;
pub type OnProgress<'a> = &'a mut dyn FnMut(Progress);
pub type Cancel = AtomicBool;
