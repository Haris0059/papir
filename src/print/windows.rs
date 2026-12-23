//! Printing through GDI: one spool job, one page at a time.
//!
//! Plain pages go to the printer DC as vectors (`FPDF_RenderPage`). PDFium
//! silently renders a *whole* page into one or two 32-bit bitmaps at device
//! resolution (about 280 MB for A4 at 600 dpi, four times that at 1200) when it
//! has soft masks or blend modes, image masks or large shadings. Those pages,
//! and pages with plain alpha, are rendered here instead, in horizontal bands
//! through one small reused buffer.
//!
//! `FPDF_PRINTMODE_EMF_IMAGE_MASKS` alone is not enough for masks: it still
//! renders the full page to a bitmap to cut the masks out of it, and falls back
//! to the two-bitmap path above 100 masks. It stays set only as a backstop for a
//! mask that [`Document::needs_raster`] does not see.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::Ordering;

use pdfium_render::prelude::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Printing::*;
use windows::Win32::Storage::Xps::*;
use windows::core::{HSTRING, PCWSTR, PWSTR};

use super::{Cancel, Duplex, Error, Job, OnProgress, Pdf, Printer, Progress};
use crate::pdf;

const MAX_RASTER_DPI: i32 = 600;
const BAND_BYTES: usize = 24 << 20;
/// Paper sizes match within 1 mm (drivers report tenths of a millimetre).
const PAPER_TOLERANCE: i32 = 10;

// From fpdfview.h, fpdf_edit.h and fpdf_flatten.h.
const RENDER_FLAGS: i32 = 0x01 | 0x200 | 0x800; // ANNOT | LIMITEDIMAGECACHE | PRINTING
const PRINTMODE_EMF_IMAGE_MASKS: i32 = 6;
const BITMAP_BGR: i32 = 2;
const PAGEOBJ_IMAGE: i32 = 3;
const PAGEOBJ_SHADING: i32 = 4;
const PAGEOBJ_FORM: i32 = 5;
const FLAT_PRINT: i32 = 1;
const FLATTEN_FAIL: i32 = 0;
const FLATTEN_SUCCESS: i32 = 1;

fn failed(reason: &str) -> Error {
    Error::Failed(reason.into())
}

fn check_cancel(cancel: &Cancel) -> Result<(), Error> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::Cancelled);
    }
    Ok(())
}

// ---- pure logic -----------------------------------------------------------

/// Pages (1-based) of one copy, in print order.
fn expand(ranges: &[(u32, u32)]) -> Vec<u32> {
    ranges.iter().flat_map(|&(a, b)| a..=b).collect()
}

/// The whole job when the driver cannot collate: complete sets one after
/// another. `None` is a blank page, so that in duplex the next set starts on a
/// new sheet.
fn sequence(pages: &[u32], copies: u32, duplex: bool) -> Vec<Option<u32>> {
    let pad = duplex && pages.len() % 2 == 1;
    let mut all = Vec::new();
    for copy in 0..copies {
        if pad && copy > 0 {
            all.push(None);
        }
        all.extend(pages.iter().copied().map(Some));
    }
    all
}

/// Device units covered by a length in points, at 100%.
fn units(points: f32, dpi: i32) -> i32 {
    (f64::from(points) * f64::from(dpi) / 72.0).round() as i32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Layout {
    /// `None`: the printer's default paper.
    paper: Option<u16>,
    landscape: bool,
}

/// `papers` holds (id, width, height) in tenths of a millimetre, as the driver
/// lists them for portrait orientation.
fn layout(papers: &[(u16, i32, i32)], default: Option<u16>, w_pt: f32, h_pt: f32) -> Layout {
    let tenths = |pt: f32| (f64::from(pt) * 254.0 / 72.0).round() as i32;
    let (w, h) = (tenths(w_pt), tenths(h_pt));
    let find = |w: i32, h: i32| {
        let mut fits = papers
            .iter()
            .filter(|p| (p.1 - w).abs() <= PAPER_TOLERANCE && (p.2 - h).abs() <= PAPER_TOLERANCE);
        // The user's own paper if it fits, else the lowest (standard) id.
        fits.clone()
            .find(|p| Some(p.0) == default)
            .or_else(|| fits.by_ref().min_by_key(|p| p.0))
            .map(|p| p.0)
    };
    if let Some(id) = find(w, h) {
        Layout {
            paper: Some(id),
            landscape: false,
        }
    } else if let Some(id) = find(h, w) {
        Layout {
            paper: Some(id),
            landscape: true,
        }
    } else {
        Layout {
            paper: None,
            landscape: w > h,
        }
    }
}

/// (first row, row count) of each band of a `height` rows tall page.
fn bands(height: i32, stride: usize) -> impl Iterator<Item = (i32, i32)> {
    let rows = (BAND_BYTES / stride).clamp(1, i32::MAX as usize) as i32;
    (0..height)
        .step_by(rows as usize)
        .map(move |top| (top, rows.min(height - top)))
}

/// Device row where raster row `row` starts. Adjacent bands share it, so there
/// is no gap or overlap even when the scale is not a whole number.
fn scale_row(row: i32, device: i32, raster: i32) -> i32 {
    (i64::from(row) * i64::from(device) / i64::from(raster)) as i32
}

// ---- printers -------------------------------------------------------------

pub fn printers() -> Result<Vec<Printer>, Error> {
    let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
    // u64 for the alignment of PRINTER_INFO_4W.
    let mut buffer: Vec<u64> = Vec::new();
    let mut count = 0;
    // The list can grow between the size query and the read.
    for _ in 0..4 {
        let mut needed = 0;
        // SAFETY: the byte slice covers exactly the u64 buffer.
        let result = unsafe {
            let bytes =
                std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast::<u8>(), buffer.len() * 8);
            EnumPrintersW(
                flags,
                PCWSTR::null(),
                4,
                Some(bytes),
                &mut needed,
                &mut count,
            )
        };
        match result {
            Ok(()) => {
                let default = default_printer();
                // SAFETY: on success the buffer starts with `count` entries whose
                // strings point into the same buffer.
                let infos = unsafe {
                    std::slice::from_raw_parts(
                        buffer.as_ptr().cast::<PRINTER_INFO_4W>(),
                        if buffer.is_empty() { 0 } else { count as usize },
                    )
                };
                return Ok(infos
                    .iter()
                    .filter_map(|info| {
                        // SAFETY: a NUL-terminated string inside `buffer`.
                        let name = unsafe { info.pPrinterName.to_string() }.ok()?;
                        Some(Printer {
                            is_default: default.as_ref() == Some(&name),
                            label: name.clone(),
                            id: name,
                        })
                    })
                    .collect());
            }
            Err(_) if needed as usize > buffer.len() * 8 => {
                buffer = vec![0; (needed as usize).div_ceil(8)];
            }
            Err(_) => break,
        }
    }
    Err(failed("cannot list printers"))
}

fn default_printer() -> Option<String> {
    let mut len = 0;
    // SAFETY: size query, then a buffer of that size.
    unsafe {
        let _ = GetDefaultPrinterW(None, &mut len);
        let mut name = vec![0u16; len as usize];
        if len == 0 || !GetDefaultPrinterW(Some(PWSTR(name.as_mut_ptr())), &mut len).as_bool() {
            return None;
        }
        PWSTR(name.as_mut_ptr()).to_string().ok()
    }
}

struct PrinterHandle {
    handle: PRINTER_HANDLE,
    name: HSTRING,
}

impl Drop for PrinterHandle {
    fn drop(&mut self) {
        // SAFETY: opened by `open` and closed once.
        let _ = unsafe { ClosePrinter(self.handle) };
    }
}

impl PrinterHandle {
    fn open(id: &str) -> Result<Self, Error> {
        let name = HSTRING::from(id);
        let mut handle = PRINTER_HANDLE::default();
        // SAFETY: `name` is NUL-terminated, `handle` receives the result.
        // An empty name would open the print server itself.
        if id.is_empty() || unsafe { OpenPrinterW(&name, &mut handle, None) }.is_err() {
            return Err(if printers()?.is_empty() {
                Error::NoPrinter
            } else {
                Error::PrinterNotFound
            });
        }
        Ok(Self { handle, name })
    }

    fn capability(&self, capability: PRINTER_DEVICE_CAPABILITIES, out: Option<PWSTR>) -> i32 {
        // SAFETY: `out` is null or large enough, see `papers`.
        unsafe { DeviceCapabilitiesW(&self.name, PCWSTR::null(), capability, out, None) }
    }

    /// (id, width, height) of the supported papers; empty if unknown.
    fn papers(&self) -> Vec<(u16, i32, i32)> {
        let count = self.capability(DC_PAPERS, None);
        if count <= 0 || self.capability(DC_PAPERSIZE, None) != count {
            return Vec::new();
        }
        let mut ids = vec![0u16; count as usize];
        let mut sizes = vec![[0i32; 2]; count as usize]; // POINT
        if self.capability(DC_PAPERS, Some(PWSTR(ids.as_mut_ptr()))) != count
            || self.capability(DC_PAPERSIZE, Some(PWSTR(sizes.as_mut_ptr().cast()))) != count
        {
            return Vec::new();
        }
        ids.iter()
            .zip(sizes)
            .map(|(&id, [w, h])| (id, w, h))
            .collect()
    }
}

// ---- DEVMODE --------------------------------------------------------------

/// A DEVMODE with the driver's private data behind it.
#[derive(Clone)]
struct DevMode(Vec<u64>);

impl DevMode {
    /// The user's defaults for this printer.
    fn default_of(printer: &PrinterHandle) -> Result<Self, Error> {
        // SAFETY: a zero mode only asks for the size.
        let size =
            unsafe { DocumentPropertiesW(None, printer.handle, &printer.name, None, None, 0) };
        let size = usize::try_from(size).map_err(|_| failed("printer settings unavailable"))?;
        let mut mode = Self(vec![0; size.max(size_of::<DEVMODEW>()).div_ceil(8)]);
        // SAFETY: the buffer has the size the driver asked for.
        let result = unsafe {
            DocumentPropertiesW(
                None,
                printer.handle,
                &printer.name,
                Some(mode.0.as_mut_ptr().cast()),
                None,
                DM_OUT_BUFFER.0,
            )
        };
        if result < 0 {
            return Err(failed("printer settings unavailable"));
        }
        Ok(mode)
    }

    /// Lets the driver merge and correct the changes made to `self`.
    fn validated(&self, printer: &PrinterHandle) -> Result<Self, Error> {
        let mut out = self.clone();
        // SAFETY: both buffers have the driver's size.
        let result = unsafe {
            DocumentPropertiesW(
                None,
                printer.handle,
                &printer.name,
                Some(out.0.as_mut_ptr().cast()),
                Some(self.as_ptr()),
                (DM_IN_BUFFER | DM_OUT_BUFFER).0,
            )
        };
        if result < 0 {
            return Err(failed("printer refused the settings"));
        }
        Ok(out)
    }

    fn as_ptr(&self) -> *const DEVMODEW {
        self.0.as_ptr().cast()
    }

    fn get(&self) -> &DEVMODEW {
        // SAFETY: aligned and at least as large as DEVMODEW.
        unsafe { &*self.as_ptr() }
    }

    fn get_mut(&mut self) -> &mut DEVMODEW {
        // SAFETY: as in `get`.
        unsafe { &mut *self.0.as_mut_ptr().cast() }
    }

    fn has(&self, field: DEVMODE_FIELD_FLAGS) -> bool {
        self.get().dmFields.contains(field)
    }

    fn default_paper(&self) -> Option<u16> {
        // SAFETY: printer DEVMODEs use the first union member.
        let id = unsafe { self.get().Anonymous1.Anonymous1.dmPaperSize };
        self.has(DM_PAPERSIZE).then_some(id as u16)
    }

    fn copies(&self) -> i16 {
        // SAFETY: as in `default_paper`.
        unsafe { self.get().Anonymous1.Anonymous1.dmCopies }
    }

    fn set_copies(&mut self, copies: i16, collate: bool) {
        if self.has(DM_COPIES) {
            // Writing a field of a Copy union member is safe.
            self.get_mut().Anonymous1.Anonymous1.dmCopies = copies;
        }
        if self.has(DM_COLLATE) && collate {
            self.get_mut().dmCollate = DMCOLLATE_TRUE;
        }
    }

    /// These settings for one kind of page, checked by the driver. Always built
    /// from the unchanged settings, so an unmatched size gets the default paper.
    fn for_layout(&self, printer: &PrinterHandle, layout: Layout) -> Result<Self, Error> {
        let mut mode = self.clone();
        mode.set_layout(layout);
        mode.validated(printer)
    }

    fn set_layout(&mut self, layout: Layout) {
        let dm = self.get_mut();
        dm.Anonymous1.Anonymous1.dmOrientation = if layout.landscape {
            DMORIENT_LANDSCAPE as i16
        } else {
            DMORIENT_PORTRAIT as i16
        };
        dm.dmFields |= DM_ORIENTATION;
        if let Some(id) = layout.paper {
            dm.Anonymous1.Anonymous1.dmPaperSize = id as i16;
            // Each of these would override dmPaperSize.
            dm.dmFields.0 &= !(DM_PAPERLENGTH | DM_PAPERWIDTH | DM_FORMNAME).0;
            dm.dmFields |= DM_PAPERSIZE;
        }
    }
}

// ---- device context -------------------------------------------------------

struct Dc {
    hdc: HDC,
    /// Set between StartDoc and EndDoc; dropping the DC then aborts the job.
    in_job: bool,
}

impl Drop for Dc {
    fn drop(&mut self) {
        // SAFETY: our own DC, deleted once.
        unsafe {
            if self.in_job {
                AbortDoc(self.hdc);
            }
            let _ = DeleteDC(self.hdc);
        }
    }
}

impl Dc {
    fn cap(&self, index: GET_DEVICE_CAPS_INDEX) -> i32 {
        // SAFETY: valid DC.
        unsafe { GetDeviceCaps(Some(self.hdc), index) }
    }
}

// ---- PDFium ---------------------------------------------------------------

/// Our own instance of the document: flattening changes only this one, never
/// the caller's bytes. All methods take [`pdf::lock`] themselves or say so.
struct Document {
    fz: &'static dyn PdfiumLibraryBindings,
    doc: FPDF_DOCUMENT,
    form: FPDF_FORMHANDLE,
    // PDFium keeps pointers to both until the drop.
    _info: Box<FPDF_FORMFILLINFO>,
    _bytes: Pdf,
}

impl Drop for Document {
    fn drop(&mut self) {
        let _guard = pdf::lock();
        // SAFETY: handles from `open`, closed once, form first.
        unsafe {
            if !self.form.is_null() {
                self.fz.FPDFDOC_ExitFormFillEnvironment(self.form);
            }
            self.fz.FPDF_CloseDocument(self.doc);
        }
    }
}

struct Page<'a> {
    doc: &'a Document,
    handle: FPDF_PAGE,
}

impl Drop for Page<'_> {
    fn drop(&mut self) {
        let _guard = pdf::lock();
        // SAFETY: a loaded page, closed once.
        unsafe { self.doc.fz.FPDF_ClosePage(self.handle) };
    }
}

impl Document {
    fn open(bytes: Pdf) -> Result<Self, Error> {
        let pdfium = pdf::pdfium().map_err(|_| failed("PDF engine unavailable"))?;
        let fz = pdfium.bindings();
        let _guard = pdf::lock();
        // SAFETY: `bytes` lives as long as the document; a zeroed form info
        // means "no callbacks".
        unsafe {
            let doc = fz.FPDF_LoadMemDocument64(&bytes, None);
            if doc.is_null() {
                return Err(failed("cannot read the document"));
            }
            let mut info: Box<FPDF_FORMFILLINFO> = Box::new(std::mem::zeroed());
            info.version = 2;
            let form = fz.FPDFDOC_InitFormFillEnvironment(doc, &mut *info);
            fz.FPDF_SetPrintMode(PRINTMODE_EMF_IMAGE_MASKS);
            Ok(Self {
                fz,
                doc,
                form,
                _info: info,
                _bytes: bytes,
            })
        }
    }

    /// Size in points as displayed, that is with /Rotate applied.
    fn page_size(&self, number: u32) -> Result<(f32, f32), Error> {
        let _guard = pdf::lock();
        let mut size = FS_SIZEF {
            width: 0.0,
            height: 0.0,
        };
        // SAFETY: valid document and out pointer.
        let ok = unsafe {
            self.fz
                .FPDF_GetPageSizeByIndexF(self.doc, number as i32 - 1, &mut size)
        };
        if ok == 0 || size.width <= 0.0 || size.height <= 0.0 {
            return Err(failed("cannot read a page"));
        }
        Ok((size.width, size.height))
    }

    /// Caller holds the lock.
    fn load(&self, number: u32) -> Result<FPDF_PAGE, Error> {
        // SAFETY: valid document; a bad index gives null.
        let page = unsafe { self.fz.FPDF_LoadPage(self.doc, number as i32 - 1) };
        if page.is_null() {
            return Err(failed("cannot load a page"));
        }
        Ok(page)
    }

    /// Loads a page with form fields and annotations merged into its content.
    fn page(&self, number: u32) -> Result<(Page<'_>, bool), Error> {
        let guard = pdf::lock();
        let mut handle = self.load(number)?;
        // SAFETY: `handle` is a loaded page of this document; it is closed
        // either here or by `Page`.
        unsafe {
            if !self.form.is_null() {
                // Builds missing field appearances, which flattening needs.
                self.fz.FORM_OnAfterLoadPage(handle, self.form);
                self.fz.FORM_OnBeforeClosePage(handle, self.form);
            }
            match self.fz.FPDFPage_Flatten(handle, FLAT_PRINT) {
                FLATTEN_FAIL => {
                    self.fz.FPDF_ClosePage(handle);
                    return Err(failed("cannot prepare form fields for printing"));
                }
                FLATTEN_SUCCESS => {
                    // The loaded page does not see the new content.
                    self.fz.FPDF_ClosePage(handle);
                    handle = self.load(number)?;
                }
                _ => {}
            }
        }
        // SAFETY: a loaded page.
        let raster = unsafe {
            self.fz.FPDFPage_HasTransparency(handle) != 0
                || (0..self.fz.FPDFPage_CountObjects(handle))
                    .any(|i| self.needs_raster(handle, self.fz.FPDFPage_GetObject(handle, i), 0))
        };
        drop(guard);
        Ok((Page { doc: self, handle }, raster))
    }

    /// Transparent objects, stencil masks and shadings, also inside form
    /// XObjects. Caller holds the lock.
    ///
    /// # Safety
    /// `object` belongs to the loaded `page`.
    unsafe fn needs_raster(&self, page: FPDF_PAGE, object: FPDF_PAGEOBJECT, depth: u32) -> bool {
        // SAFETY: see above.
        unsafe {
            // Plain constant alpha does not set the page's transparency flag,
            // and drawn straight to a printer it can come out dark.
            if self.fz.FPDFPageObj_HasTransparency(object) != 0 {
                return true;
            }
            match self.fz.FPDFPageObj_GetType(object) {
                PAGEOBJ_SHADING => true,
                PAGEOBJ_IMAGE => {
                    // A stencil mask is an image without a colour space.
                    let mut meta: FPDF_IMAGEOBJ_METADATA = std::mem::zeroed();
                    self.fz
                        .FPDFImageObj_GetImageMetadata(object, page, &mut meta)
                        == 0
                        || meta.colorspace == 0
                }
                PAGEOBJ_FORM => {
                    depth > 16
                        || (0..self.fz.FPDFFormObj_CountObjects(object)).any(|i| {
                            let child = self.fz.FPDFFormObj_GetObject(object, i as _);
                            self.needs_raster(page, child, depth + 1)
                        })
                }
                _ => false,
            }
        }
    }
}

/// Where a page goes on the device, in device units.
struct Target {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

fn draw_vector(page: &Page, dc: &Dc, to: &Target) {
    let _guard = pdf::lock();
    // SAFETY: loaded page, DC between StartPage and EndPage. PDFium reports no
    // status through this binding; GDI errors surface in EndPage.
    unsafe {
        page.doc.fz.FPDF_RenderPage(
            dc.hdc,
            page.handle,
            to.x,
            to.y,
            to.width,
            to.height,
            0,
            RENDER_FLAGS,
        );
    }
}

fn draw_bands(
    page: &Page,
    dc: &Dc,
    to: &Target,
    (width, height): (i32, i32),
    buffer: &mut Vec<u8>,
    cancel: &Cancel,
) -> Result<(), Error> {
    let fz = page.doc.fz;
    let stride = (width as usize * 3).next_multiple_of(4);
    buffer.resize(BAND_BYTES.max(stride), 0);
    for (top, rows) in bands(height, stride) {
        check_cancel(cancel)?;
        {
            let _guard = pdf::lock();
            // SAFETY: the buffer holds `rows * stride` bytes and outlives the
            // bitmap.
            unsafe {
                let bitmap = fz.FPDFBitmap_CreateEx(
                    width,
                    rows,
                    BITMAP_BGR,
                    buffer.as_mut_ptr().cast::<c_void>(),
                    stride as i32,
                );
                if bitmap.is_null() {
                    return Err(failed("cannot create the page image"));
                }
                fz.FPDFBitmap_FillRect(bitmap, 0, 0, width, rows, 0xFFFF_FFFF);
                fz.FPDF_RenderPageBitmap(
                    bitmap,
                    page.handle,
                    0,
                    -top,
                    width,
                    height,
                    0,
                    RENDER_FLAGS,
                );
                fz.FPDFBitmap_Destroy(bitmap);
            }
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -rows, // top-down
                biPlanes: 1,
                biBitCount: 24,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let y0 = scale_row(top, to.height, height);
        let y1 = scale_row(top + rows, to.height, height);
        // SAFETY: the buffer matches the header.
        let lines = unsafe {
            StretchDIBits(
                dc.hdc,
                to.x,
                to.y + y0,
                to.width,
                y1 - y0,
                0,
                0,
                width,
                rows,
                Some(buffer.as_ptr().cast()),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            )
        };
        if lines <= 0 {
            // 0 or GDI_ERROR (-1).
            return Err(failed("cannot send the page image"));
        }
    }
    Ok(())
}

// ---- the job --------------------------------------------------------------

pub fn print(pdf: Pdf, job: &Job, on_progress: OnProgress, cancel: &Cancel) -> Result<(), Error> {
    check_cancel(cancel)?;
    let printer = PrinterHandle::open(&job.printer)?;
    let document = Document::open(pdf)?;

    let pages = expand(&job.ranges);
    if pages.is_empty() {
        return Err(failed("no pages selected"));
    }
    let mut base = DevMode::default_of(&printer)?;
    let papers = printer.papers();
    let default_paper = base.default_paper();
    let mut sizes = Vec::with_capacity(pages.len());
    let mut layouts = Vec::with_capacity(pages.len());
    for &number in &pages {
        let (w, h) = document.page_size(number)?;
        sizes.push((w, h));
        layouts.push(layout(&papers, default_paper, w, h));
    }

    // Real size.
    if base.has(DM_SCALE) {
        base.get_mut().Anonymous1.Anonymous1.dmScale = 100;
    }
    let duplex = match job.duplex {
        Duplex::PrinterDefault => None,
        Duplex::Off => Some(DMDUP_SIMPLEX),
        Duplex::LongEdge => Some(DMDUP_VERTICAL),
        Duplex::ShortEdge => Some(DMDUP_HORIZONTAL),
    };
    if let Some(duplex) = duplex
        && base.has(DM_DUPLEX)
    {
        base.get_mut().dmDuplex = if printer.capability(DC_DUPLEX, None) == 1 {
            duplex
        } else {
            DMDUP_SIMPLEX
        };
    }

    // Copies by the driver only if it collates them and no page needs other
    // settings (a ResetDC in the middle would split the collation).
    let copies = job.copies.max(1);
    let mut driver_copies = copies > 1
        && layouts.windows(2).all(|pair| pair[0] == pair[1])
        && base.has(DM_COPIES)
        && base.has(DM_COLLATE)
        && i64::from(printer.capability(DC_COPIES, None)) >= i64::from(copies)
        && copies <= i16::MAX as u32
        && printer.capability(DC_COLLATE, None) == 1;
    base.set_copies(if driver_copies { copies as i16 } else { 1 }, driver_copies);
    let mut current = base.for_layout(&printer, layouts[0])?;
    if driver_copies
        && (i64::from(current.copies()) != i64::from(copies)
            || current.get().dmCollate != DMCOLLATE_TRUE)
    {
        driver_copies = false;
        base.set_copies(1, false);
        current = base.for_layout(&printer, layouts[0])?;
    }
    let duplex_on = current.has(DM_DUPLEX) && current.get().dmDuplex != DMDUP_SIMPLEX;
    let sequence = sequence(&pages, if driver_copies { 1 } else { copies }, duplex_on);
    let total = sequence.iter().flatten().count() as u32;

    // SAFETY: NUL-terminated name and a validated DEVMODE.
    let hdc = unsafe {
        CreateDCW(
            windows::core::w!("WINSPOOL"),
            &printer.name,
            PCWSTR::null(),
            Some(current.as_ptr()),
        )
    };
    if hdc.is_invalid() {
        return Err(failed("cannot open the printer"));
    }
    let mut dc = Dc { hdc, in_job: false };

    let output: Option<Vec<u16>> = job
        .output
        .as_ref()
        .map(|path| path.as_os_str().encode_wide().chain([0]).collect());
    let title = windows::core::w!("Papir");
    let info = DOCINFOW {
        cbSize: size_of::<DOCINFOW>() as i32,
        lpszDocName: title,
        lpszOutput: output
            .as_ref()
            .map_or(PCWSTR::null(), |path| PCWSTR(path.as_ptr())),
        ..Default::default()
    };
    // SAFETY: the strings in `info` outlive the call.
    if unsafe { StartDocW(dc.hdc, &info) } <= 0 {
        // "Print to PDF" without an output asks for a file; that can be cancelled.
        let cancelled = windows::core::Error::from_thread().code()
            == windows::Win32::Foundation::ERROR_CANCELLED.to_hresult();
        return Err(if cancelled {
            Error::Cancelled
        } else {
            failed("cannot start the print job")
        });
    }
    dc.in_job = true;

    let mut buffer = Vec::new();
    let mut current_layout = layouts[0];
    let mut done = 0;
    for entry in sequence {
        check_cancel(cancel)?;
        let Some(number) = entry else {
            // SAFETY: DC inside a job.
            if unsafe { StartPage(dc.hdc) <= 0 || EndPage(dc.hdc) <= 0 } {
                return Err(failed("cannot print a page"));
            }
            continue;
        };
        let index = pages
            .binary_search(&number)
            .map_err(|_| failed("invalid page range"))?;
        if layouts[index] != current_layout {
            current_layout = layouts[index];
            current = base.for_layout(&printer, current_layout)?;
            // SAFETY: between pages, validated DEVMODE.
            if unsafe { ResetDCW(dc.hdc, current.as_ptr()) }.is_invalid() {
                return Err(failed("cannot change the paper"));
            }
        }

        let (page, raster) = document.page(number)?;
        let (w, h) = sizes[index];
        let (dpi_x, dpi_y) = (dc.cap(LOGPIXELSX), dc.cap(LOGPIXELSY));
        if dpi_x <= 0 || dpi_y <= 0 {
            return Err(failed("printer reports no resolution"));
        }
        // The origin is the corner of the printable area; move it to the
        // corner of the paper.
        let target = Target {
            x: -dc.cap(PHYSICALOFFSETX),
            y: -dc.cap(PHYSICALOFFSETY),
            width: units(w, dpi_x),
            height: units(h, dpi_y),
        };
        // SAFETY: DC inside a job.
        if unsafe { StartPage(dc.hdc) } <= 0 {
            return Err(failed("cannot start a page"));
        }
        if raster {
            let pixels = (
                units(w, dpi_x.min(MAX_RASTER_DPI)).max(1),
                units(h, dpi_y.min(MAX_RASTER_DPI)).max(1),
            );
            draw_bands(&page, &dc, &target, pixels, &mut buffer, cancel)?;
        } else {
            draw_vector(&page, &dc, &target);
        }
        // SAFETY: DC with a started page.
        if unsafe { EndPage(dc.hdc) } <= 0 {
            return Err(failed("cannot finish a page"));
        }
        drop(page);
        done += 1;
        on_progress(Progress::Pages { done, total });
    }

    check_cancel(cancel)?;
    // SAFETY: DC inside a job. On failure `dc` still aborts it.
    if unsafe { EndDoc(dc.hdc) } <= 0 {
        return Err(failed("cannot finish the print job"));
    }
    dc.in_job = false;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // A4, A4 small, A4 transverse, Letter, Ledger (wider than tall).
    const PAPERS: [(u16, i32, i32); 5] = [
        (55, 2100, 2970),
        (9, 2100, 2970),
        (10, 2100, 2970),
        (1, 2159, 2794),
        (4, 4318, 2794),
    ];

    #[test]
    fn ranges_and_copies() {
        let pages = expand(&[(1, 2), (5, 5)]);
        assert_eq!(pages, [1, 2, 5]);
        let s = Some;
        assert_eq!(
            sequence(&pages, 2, false),
            [s(1), s(2), s(5), s(1), s(2), s(5)]
        );
        assert_eq!(
            sequence(&pages, 2, true),
            [s(1), s(2), s(5), None, s(1), s(2), s(5)]
        );
        assert_eq!(sequence(&[1, 2], 2, true), [s(1), s(2), s(1), s(2)]);
    }

    #[test]
    fn paper_and_orientation() {
        let of = |paper, landscape| Layout { paper, landscape };
        let (w, h) = (595.276, 841.89);
        assert_eq!(layout(&PAPERS, None, w, h), of(Some(9), false));
        assert_eq!(layout(&PAPERS, None, h, w), of(Some(9), true));
        assert_eq!(layout(&PAPERS, Some(55), w, h), of(Some(55), false));
        assert_eq!(layout(&PAPERS, None, 595.0, 842.0), of(Some(9), false));
        assert_eq!(layout(&PAPERS, None, 1224.0, 792.0), of(Some(4), false));
        assert_eq!(layout(&PAPERS, None, 300.0, 200.0), of(None, true));
    }

    #[test]
    fn real_size() {
        assert_eq!(units(72.0, 600), 600);
        assert_eq!(units(595.276, 600), 4961);
    }

    #[test]
    fn bands_cover_the_page_without_gaps() {
        let (width, height, device) = (4961usize, 7016, 14031);
        let stride = (width * 3).next_multiple_of(4);
        let mut next = 0;
        for (top, rows) in bands(height, stride) {
            assert_eq!(top, next);
            assert!(rows as usize * stride <= BAND_BYTES);
            next += rows;
        }
        assert_eq!(next, height);
        assert_eq!(scale_row(height, device, height), device);
    }
}
