//! PDFium loading and opening documents from memory.
//!
//! Threads: PDFium is not thread-safe. The `thread_safe` feature of pdfium-render
//! only puts a mutex around each single FFI call; it does not make a sequence of
//! calls atomic (page load + render, or a failed load + `FPDF_GetLastError`).
//! So every thread holds [`lock`] while it uses PDFium, including while it drops
//! documents and pages, and releases it between pages so others can run.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use pdfium_render::prelude::{PdfDocument, Pdfium};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The PDFium library is missing or cannot be loaded.
    Library(String),
    /// The bytes are not a PDF we can read (damaged, encrypted, ...).
    NotPdf,
}

static PDFIUM: OnceLock<Pdfium> = OnceLock::new();

pub fn lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Loads the PDFium library found in `dir`. The first successful load wins.
/// The shipped program never calls this; development tools do.
pub fn bind(dir: &Path) -> Result<&'static Pdfium, Error> {
    static BINDING: Mutex<()> = Mutex::new(());
    let _guard = BINDING.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(pdfium) = PDFIUM.get() {
        return Ok(pdfium);
    }
    // Always a full path: a bare file name would search the system (DLL planting).
    let dir = std::path::absolute(dir).map_err(|e| Error::Library(e.to_string()))?;
    let path = Pdfium::pdfium_platform_library_name_at_path(&dir);
    let bindings = Pdfium::bind_to_library(path).map_err(|e| Error::Library(e.to_string()))?;
    Ok(PDFIUM.get_or_init(|| Pdfium::new(bindings)))
}

/// The library next to the executable. Debug builds (tests, examples) also look
/// in `PAPIR_PDFIUM_DIR` and in the repository's `./pdfium/`.
pub fn pdfium() -> Result<&'static Pdfium, Error> {
    if let Some(pdfium) = PDFIUM.get() {
        return Ok(pdfium);
    }
    let exe = std::env::current_exe().map_err(|e| Error::Library(e.to_string()))?;
    let beside_exe: PathBuf = exe.parent().unwrap_or(Path::new("/")).into();
    let result = bind(&beside_exe);
    #[cfg(debug_assertions)]
    let result = result.or_else(|_| {
        let dir = std::env::var_os("PAPIR_PDFIUM_DIR").map_or_else(
            || {
                let platform = if cfg!(windows) {
                    "win-x64/bin"
                } else {
                    "linux-x64/lib"
                };
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("pdfium")
                    .join(platform)
            },
            PathBuf::from,
        );
        bind(&dir)
    });
    result
}

/// Opens a document held in memory; no copy of `bytes` is made. Hold [`lock`].
pub fn open(bytes: &[u8]) -> Result<PdfDocument<'_>, Error> {
    pdfium()?
        .load_pdf_from_byte_slice(bytes, None)
        .map_err(|_| Error::NotPdf)
}
