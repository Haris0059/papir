//! Printing through CUPS: the original PDF bytes go straight to the server, no
//! file of ours on disk. libcups is loaded at run time so the program also
//! starts on a system without it. Signatures follow `<cups/cups.h>` 2.4.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::sync::atomic::Ordering;
use std::thread::sleep;
use std::time::{Duration, Instant};

use libloading::Library;

use crate::pdf;

use super::{Cancel, Duplex, Error, Job, OnProgress, Pdf, Printer, Progress};

/// Neutral on purpose: the file name is personal data.
const TITLE: &CStr = c"Papir";
const CHUNK: usize = 64 * 1024;
/// How long a printer may look unreachable before we stop waiting for it.
const GRACE: Duration = Duration::from_secs(30);

/// Paper sizes this close (hundredths of mm) are the same paper.
const PAPER_TOLERANCE: i32 = 100;

const HTTP_CONTINUE: c_int = 100;
const OP_GET_JOB_ATTRIBUTES: c_int = 0x0009;
const TAG_ZERO: c_int = 0;
const TAG_OPERATION: c_int = 1;
const TAG_URI: c_int = 0x45;
const IPP_NOT_FOUND: c_int = 0x0406;
/// Status codes below this are the `successful-*` ones.
const IPP_REDIRECTION: c_int = 0x0100;
const WHICHJOBS_ALL: c_int = -1;
const JOB_HELD: c_int = 4;
const JOB_PENDING: c_int = 3;
const JOB_STOPPED: c_int = 6;
const JOB_CANCELED: c_int = 7;
const JOB_ABORTED: c_int = 8;
const JOB_COMPLETED: c_int = 9;
const PRINTER_IDLE: c_int = 3;
const PRINTER_STOPPED: c_int = 5;

#[repr(C)]
struct CupsOption {
    name: *mut c_char,
    value: *mut c_char,
}

#[repr(C)]
struct CupsDest {
    name: *mut c_char,
    instance: *mut c_char,
    is_default: c_int,
    num_options: c_int,
    options: *mut CupsOption,
}

#[repr(C)]
struct CupsJob {
    id: c_int,
    dest: *mut c_char,
    title: *mut c_char,
    user: *mut c_char,
    format: *mut c_char,
    state: c_int,
    size: c_int,
    priority: c_int,
    completed_time: std::ffi::c_long,
    creation_time: std::ffi::c_long,
    processing_time: std::ffi::c_long,
}

/// Short and long side in hundredths of mm: orientation does not matter.
type Paper = (i32, i32);

#[repr(C)]
struct PwgMedia {
    pwg: *const c_char,
    legacy: *const c_char,
    ppd: *const c_char,
    width: c_int,
    length: c_int,
}

type Http = *mut c_void;

macro_rules! cups_api {
    ($($name:ident($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        #[allow(non_snake_case)]
        struct Cups {
            $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
            _library: Library,
        }

        impl Cups {
            fn load() -> Result<Self, libloading::Error> {
                // SAFETY: the system's libcups; each symbol is given the type
                // it has in the CUPS headers.
                unsafe {
                    let library = Library::new("libcups.so.2")?;
                    Ok(Self {
                        $($name: *library.get(concat!(stringify!($name), "\0").as_bytes())?,)*
                        _library: library,
                    })
                }
            }
        }
    };
}

cups_api! {
    cupsServer() -> *const c_char;
    ippPort() -> c_int;
    cupsEncryption() -> c_int;
    httpConnect2(*const c_char, c_int, *mut c_void, c_int, c_int, c_int, c_int, *mut c_int) -> Http;
    httpClose(Http);
    cupsGetDests2(Http, *mut *mut CupsDest) -> c_int;
    cupsGetNamedDest(Http, *const c_char, *const c_char) -> *mut CupsDest;
    cupsFreeDests(c_int, *mut CupsDest);
    cupsGetOption(*const c_char, c_int, *mut CupsOption) -> *const c_char;
    cupsAddOption(*const c_char, *const c_char, c_int, *mut *mut CupsOption) -> c_int;
    cupsFreeOptions(c_int, *mut CupsOption);
    cupsCopyDestInfo(Http, *mut CupsDest) -> *mut c_void;
    cupsFreeDestInfo(*mut c_void);
    cupsFindDestSupported(Http, *mut CupsDest, *mut c_void, *const c_char) -> *mut c_void;
    ippGetCount(*mut c_void) -> c_int;
    pwgMediaForPWG(*const c_char) -> *const PwgMedia;
    cupsCreateJob(Http, *const c_char, *const c_char, c_int, *mut CupsOption) -> c_int;
    cupsStartDocument(Http, *const c_char, c_int, *const c_char, *const c_char, c_int) -> c_int;
    cupsWriteRequestData(Http, *const c_char, usize) -> c_int;
    cupsFinishDocument(Http, *const c_char) -> c_int;
    cupsCancelJob2(Http, *const c_char, c_int, c_int) -> c_int;
    cupsGetJobs2(Http, *mut *mut CupsJob, *const c_char, c_int, c_int) -> c_int;
    cupsFreeJobs(c_int, *mut CupsJob);
    ippNewRequest(c_int) -> *mut c_void;
    ippAddString(*mut c_void, c_int, c_int, *const c_char, *const c_char, *const c_char) -> *mut c_void;
    cupsDoRequest(Http, *mut c_void, *const c_char) -> *mut c_void;
    ippFindAttribute(*mut c_void, *const c_char, c_int) -> *mut c_void;
    ippGetString(*mut c_void, c_int, *mut *const c_char) -> *const c_char;
    ippDelete(*mut c_void);
    cupsLastError() -> c_int;
    cupsLastErrorString() -> *const c_char;
}

/// One connection to the CUPS server. Every call below takes `self.http`, a live
/// connection used by this thread only; that is the SAFETY of each of them.
struct Server {
    cups: &'static Cups,
    http: Http,
}

impl Drop for Server {
    fn drop(&mut self) {
        // SAFETY: opened by httpConnect2 and closed only here.
        unsafe { (self.cups.httpClose)(self.http) }
    }
}

fn text(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: non-null strings from libcups are NUL-terminated.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

fn cstring(value: &str) -> Result<CString, Error> {
    CString::new(value).map_err(|_| Error::PrinterNotFound)
}

fn failed(reason: &str) -> Error {
    Error::Failed(reason.to_owned())
}

struct PrinterState {
    state: c_int,
    reasons: String,
}

impl Server {
    fn connect() -> Result<Self, Error> {
        static CUPS: OnceLock<Option<Cups>> = OnceLock::new();
        let cups = CUPS
            .get_or_init(|| Cups::load().ok())
            .as_ref()
            .ok_or_else(|| failed("CUPS is not installed (libcups.so.2 cannot be loaded)"))?;
        // SAFETY: plain getters; httpConnect2 gets their results, a 5 s timeout
        // and no optional pointers.
        let http = unsafe {
            (cups.httpConnect2)(
                (cups.cupsServer)(),
                (cups.ippPort)(),
                null_mut(),
                0, // AF_UNSPEC
                (cups.cupsEncryption)(),
                1,
                5000,
                null_mut(),
            )
        };
        if http.is_null() {
            return Err(failed("cannot connect to CUPS; is the service running?"));
        }
        Ok(Self { cups, http })
    }

    fn error(&self, what: &str) -> Error {
        // SAFETY: returns a string owned by libcups, copied at once.
        let reason = text(unsafe { (self.cups.cupsLastErrorString)() });
        Error::Failed(format!("{what}: {reason}"))
    }

    fn last_error(&self) -> c_int {
        // SAFETY: no arguments.
        unsafe { (self.cups.cupsLastError)() }
    }

    /// Calls `f` with all destinations; the pointers die with this call.
    fn with_dests<T>(&self, f: impl FnOnce(&mut [CupsDest]) -> T) -> Result<T, Error> {
        let mut dests = null_mut();
        // SAFETY: CUPS allocates `count` entries, freed below after `f`.
        unsafe {
            let count = (self.cups.cupsGetDests2)(self.http, &mut dests);
            let status = self.last_error();
            if count == 0 && status >= IPP_REDIRECTION && status != IPP_NOT_FOUND {
                return Err(self.error("cannot list printers"));
            }
            let slice: &mut [CupsDest] = if count > 0 && !dests.is_null() {
                std::slice::from_raw_parts_mut(dests, count as usize)
            } else {
                &mut []
            };
            let result = f(slice);
            (self.cups.cupsFreeDests)(count, dests);
            Ok(result)
        }
    }

    fn option(&self, dest: &CupsDest, name: &CStr) -> String {
        // SAFETY: `options` holds `num_options` entries of a live destination.
        text(unsafe { (self.cups.cupsGetOption)(name.as_ptr(), dest.num_options, dest.options) })
    }

    fn printer_state(&self, name: &CStr) -> Option<PrinterState> {
        // SAFETY: the result, if any, is one destination that we free.
        unsafe {
            let dest = (self.cups.cupsGetNamedDest)(self.http, name.as_ptr(), null());
            if dest.is_null() {
                return None;
            }
            let state = PrinterState {
                state: self.option(&*dest, c"printer-state").parse().unwrap_or(0),
                reasons: self.option(&*dest, c"printer-state-reasons"),
            };
            (self.cups.cupsFreeDests)(1, dest);
            Some(state)
        }
    }

    /// The printer's own name for this paper. Not cupsGetDestMediaBySize: it
    /// makes up `custom_...` sizes the printer has no tray for, and may return
    /// keys like `..._borderless` that are not media names.
    ///
    /// `dest` and `info` must be live and belong together.
    unsafe fn media_name(
        &self,
        dest: *mut CupsDest,
        info: *mut c_void,
        paper: Paper,
    ) -> Option<CString> {
        // SAFETY: the attribute and its strings belong to `info`; the name is
        // copied before returning. pwgMediaForPWG returns null or a static entry.
        unsafe {
            let supported =
                (self.cups.cupsFindDestSupported)(self.http, dest, info, c"media".as_ptr());
            if supported.is_null() {
                return None;
            }
            (0..(self.cups.ippGetCount)(supported))
                .filter_map(|i| {
                    let name = (self.cups.ippGetString)(supported, i, null_mut());
                    if name.is_null() || CStr::from_ptr(name).to_bytes().starts_with(b"custom_m") {
                        // custom_min_* and custom_max_* are limits, not papers.
                        return None;
                    }
                    let media = (self.cups.pwgMediaForPWG)(name).as_ref()?;
                    let off = difference(paper, paper_of(media.width, media.length));
                    (off <= PAPER_TOLERANCE).then(|| (off, CStr::from_ptr(name).to_owned()))
                })
                .min_by_key(|&(off, _)| off)
                .map(|(_, name)| name)
        }
    }

    /// What the backend last said about the printer while running this job.
    fn job_message(&self, id: c_int) -> String {
        let Ok(uri) = CString::new(format!("ipp://localhost/jobs/{id}")) else {
            return String::new();
        };
        // SAFETY: cupsDoRequest frees the request and returns a response (or
        // null) that we delete after copying the string out of it.
        unsafe {
            let request = (self.cups.ippNewRequest)(OP_GET_JOB_ATTRIBUTES);
            (self.cups.ippAddString)(
                request,
                TAG_OPERATION,
                TAG_URI,
                c"job-uri".as_ptr(),
                null(),
                uri.as_ptr(),
            );
            let response = (self.cups.cupsDoRequest)(self.http, request, c"/".as_ptr());
            if response.is_null() {
                return String::new();
            }
            let attribute = (self.cups.ippFindAttribute)(
                response,
                c"job-printer-state-message".as_ptr(),
                TAG_ZERO,
            );
            let message = if attribute.is_null() {
                String::new()
            } else {
                text((self.cups.ippGetString)(attribute, 0, null_mut()))
            };
            (self.cups.ippDelete)(response);
            message
        }
    }

    /// `Ok(None)`: the server no longer lists the job.
    fn job_state(&self, printer: &CStr, id: c_int) -> Result<Option<c_int>, Error> {
        let mut jobs = null_mut();
        // SAFETY: CUPS allocates `count` entries, freed below.
        unsafe {
            let count =
                (self.cups.cupsGetJobs2)(self.http, &mut jobs, printer.as_ptr(), 0, WHICHJOBS_ALL);
            if count < 0 || (count == 0 && self.last_error() >= IPP_REDIRECTION) {
                return Err(self.error("cannot read the job state"));
            }
            let state = if count > 0 {
                std::slice::from_raw_parts(jobs, count as usize)
                    .iter()
                    .find(|job| job.id == id)
                    .map(|job| job.state)
            } else {
                None
            };
            (self.cups.cupsFreeJobs)(count, jobs);
            Ok(state)
        }
    }
}

/// Cancels on a fresh connection: the old one may be in the middle of an upload.
fn cancel_job(printer: &CStr, id: c_int) {
    if let Ok(server) = Server::connect() {
        // SAFETY: live connection and NUL-terminated name.
        unsafe { (server.cups.cupsCancelJob2)(server.http, printer.as_ptr(), id, 0) };
    }
}

pub fn printers() -> Result<Vec<Printer>, Error> {
    let server = Server::connect()?;
    server.with_dests(|dests| {
        dests
            .iter()
            // Instances are saved option sets of a printer, not printers.
            .filter(|dest| dest.instance.is_null())
            .map(|dest| {
                let id = text(dest.name);
                let info = server.option(dest, c"printer-info");
                Printer {
                    label: if info.is_empty() { id.clone() } else { info },
                    is_default: dest.is_default != 0,
                    id,
                }
            })
            .collect()
    })
}

fn job_options(job: &Job) -> Vec<(&'static CStr, String)> {
    let mut options = vec![
        (c"print-scaling", "none".to_owned()),
        (c"copies", job.copies.max(1).to_string()),
        (
            c"multiple-document-handling",
            "separate-documents-collated-copies".to_owned(),
        ),
        (c"collate", "true".to_owned()),
    ];
    if !job.ranges.is_empty() {
        let ranges: Vec<String> = job
            .ranges
            .iter()
            .map(|&(first, last)| format!("{first}-{last}"))
            .collect();
        options.push((c"page-ranges", ranges.join(",")));
    }
    let sides = match job.duplex {
        Duplex::PrinterDefault => None,
        Duplex::Off => Some("one-sided"),
        Duplex::LongEdge => Some("two-sided-long-edge"),
        Duplex::ShortEdge => Some("two-sided-short-edge"),
    };
    if let Some(sides) = sides {
        options.push((c"sides", sides.to_owned()));
    }
    options
}

fn paper_of(width: i32, height: i32) -> Paper {
    (width.min(height), width.max(height))
}

fn difference(a: Paper, b: Paper) -> i32 {
    (a.0 - b.0).abs().max((a.1 - b.1).abs())
}

/// The paper all these pages share, or None if they differ.
fn common_paper(mut pages: impl Iterator<Item = Paper>) -> Option<Paper> {
    let first = pages.next()?;
    pages
        .all(|page| difference(first, page) <= PAPER_TOLERANCE)
        .then_some(first)
}

/// The paper of the selected pages. None also if PDFium cannot tell: the job
/// then prints on the printer's default paper.
fn selected_paper(data: &[u8], ranges: &[(u32, u32)]) -> Option<Paper> {
    let _lock = pdf::lock();
    let document = pdf::open(data).ok()?;
    let pages = document.pages();
    let all = [(1, pages.len() as u32)];
    let ranges = if ranges.is_empty() { &all } else { ranges };
    let sizes: Option<Vec<Paper>> = ranges
        .iter()
        .flat_map(|&(first, last)| first..=last)
        .map(|number| {
            let size = pages.page_size((number - 1) as _).ok()?;
            // Points to hundredths of mm.
            let units = |points: f32| (points * 2540.0 / 72.0).round() as i32;
            Some(paper_of(
                units(size.width().value),
                units(size.height().value),
            ))
        })
        .collect();
    common_paper(sizes?.into_iter())
}

pub fn print(pdf: Pdf, job: &Job, on_progress: OnProgress, cancel: &Cancel) -> Result<(), Error> {
    let cancelled = || cancel.load(Ordering::Relaxed);
    let server = Server::connect()?;
    let cups = server.cups;
    let name = cstring(&job.printer)?;

    let paper = selected_paper(&pdf, &job.ranges);
    let media = server.with_dests(|dests| {
        if dests.is_empty() {
            return Err(Error::NoPrinter);
        }
        let dest = dests
            .iter_mut()
            .find(|dest| dest.instance.is_null() && text(dest.name) == job.printer)
            .ok_or(Error::PrinterNotFound)?;
        // Also makes CUPS create the temporary queue of a printer found on the
        // network.
        // SAFETY: `dest` is live; the info is used with it only and then freed.
        unsafe {
            let info = (cups.cupsCopyDestInfo)(server.http, dest);
            if info.is_null() {
                return Ok(None);
            }
            let media = paper.and_then(|paper| server.media_name(dest, info, paper));
            (cups.cupsFreeDestInfo)(info);
            Ok(media)
        }
    })??;
    if cancelled() {
        return Err(Error::Cancelled);
    }

    let mut count = 0;
    let mut options = null_mut();
    // SAFETY: cupsAddOption copies both strings and grows `options`, which is
    // freed right after the job is created.
    let id = unsafe {
        for (key, value) in job_options(job) {
            let value = cstring(&value)?;
            count = (cups.cupsAddOption)(key.as_ptr(), value.as_ptr(), count, &mut options);
        }
        if let Some(media) = &media {
            count = (cups.cupsAddOption)(c"media".as_ptr(), media.as_ptr(), count, &mut options);
        }
        let id = (cups.cupsCreateJob)(server.http, name.as_ptr(), TITLE.as_ptr(), count, options);
        (cups.cupsFreeOptions)(count, options);
        id
    };
    if id == 0 {
        return Err(server.error("CUPS refused the job"));
    }

    // Any early return from here on must not leave a half sent job behind.
    let upload = |on_progress: OnProgress| {
        // SAFETY: NUL-terminated arguments on a live connection.
        let status = unsafe {
            (cups.cupsStartDocument)(
                server.http,
                name.as_ptr(),
                id,
                TITLE.as_ptr(),
                c"application/pdf".as_ptr(),
                1,
            )
        };
        if status != HTTP_CONTINUE {
            return Err(server.error("CUPS refused the document"));
        }
        let total = pdf.len() as u64;
        let mut done = 0;
        for chunk in pdf.chunks(CHUNK) {
            if cancelled() {
                return Err(Error::Cancelled);
            }
            // SAFETY: pointer and length describe `chunk`.
            let status = unsafe {
                (cups.cupsWriteRequestData)(server.http, chunk.as_ptr().cast(), chunk.len())
            };
            if status != HTTP_CONTINUE {
                return Err(server.error("sending the document failed"));
            }
            done += chunk.len() as u64;
            on_progress(Progress::Bytes { done, total });
        }
        if cancelled() {
            return Err(Error::Cancelled);
        }
        // SAFETY: ends the request started above.
        if unsafe { (cups.cupsFinishDocument)(server.http, name.as_ptr()) } >= IPP_REDIRECTION {
            return Err(server.error("CUPS did not accept the document"));
        }
        Ok(())
    };
    if let Err(error) = upload(on_progress) {
        drop(server);
        cancel_job(&name, id);
        return Err(error);
    }

    // CUPS has the whole document; wait for what becomes of it.
    on_progress(Progress::Processing);
    let mut stuck_since = None;
    let mut errors = 0;
    loop {
        match server.job_state(&name, id) {
            // A server that keeps no job history drops finished jobs.
            Ok(None | Some(JOB_COMPLETED)) => return Ok(()),
            Ok(Some(state @ (JOB_STOPPED | JOB_CANCELED | JOB_ABORTED))) => {
                let what = match state {
                    JOB_STOPPED => "CUPS stopped the job",
                    JOB_CANCELED => "the job was canceled in CUPS",
                    _ => "CUPS aborted the job",
                };
                let reasons = server
                    .printer_state(&name)
                    .map_or_else(String::new, |printer| printer.reasons);
                return Err(Error::Failed(format!("{what} ({reasons})")));
            }
            Ok(Some(state)) => {
                errors = 0;
                match server
                    .printer_state(&name)
                    .and_then(|printer| stuck(state, &printer, &server.job_message(id)))
                {
                    Some((reason, immediate)) => {
                        let since = *stuck_since.get_or_insert_with(Instant::now);
                        if immediate || since.elapsed() >= GRACE {
                            return Err(Error::Held(reason.to_owned()));
                        }
                    }
                    None => stuck_since = None,
                }
            }
            Err(error) => {
                errors += 1;
                if errors == 10 {
                    return Err(error);
                }
            }
        }
        if cancelled() {
            cancel_job(&name, id);
            return Err(Error::Cancelled);
        }
        sleep(Duration::from_millis(200));
    }
}

/// CUPS 2.4 does not publish the `connecting-to-device` reason, so a network
/// printer that is off shows only as a backend message.
// ponytail: matches the English texts (CUPS has no bs, hr or sr translation);
// under another CUPS language the job just shows as processing until cancelled.
const UNREACHABLE: [&str; 4] = [
    "is not responding",
    "unreachable at this time",
    "unavailable at this time",
    "no longer exists",
];

/// Why an accepted job is not moving, and whether that is certain at once.
fn stuck(job_state: c_int, printer: &PrinterState, message: &str) -> Option<(&'static str, bool)> {
    if printer.state == PRINTER_STOPPED {
        Some(("the printer is stopped", true))
    } else if printer.reasons.contains("offline-report")
        || UNREACHABLE.iter().any(|part| message.contains(part))
    {
        Some(("the printer cannot be reached", false))
    } else if job_state == JOB_HELD {
        Some(("the job is held", false))
    } else if job_state == JOB_PENDING && printer.state == PRINTER_IDLE {
        Some(("the printer does not start the job", false))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> Job {
        Job {
            printer: "x".into(),
            ranges: vec![],
            copies: 0,
            duplex: Duplex::PrinterDefault,
            output: None,
        }
    }

    fn value(options: &[(&CStr, String)], key: &CStr) -> Option<String> {
        options
            .iter()
            .find(|option| option.0 == key)
            .map(|option| option.1.clone())
    }

    #[test]
    fn options_keep_real_size_and_leave_defaults_alone() {
        let options = job_options(&job());
        assert_eq!(value(&options, c"print-scaling").unwrap(), "none");
        assert_eq!(value(&options, c"copies").unwrap(), "1");
        assert_eq!(value(&options, c"page-ranges"), None);
        assert_eq!(value(&options, c"sides"), None);
    }

    #[test]
    fn options_for_ranges_and_duplex() {
        let options = job_options(&Job {
            ranges: vec![(1, 5), (9, 9)],
            duplex: Duplex::ShortEdge,
            ..job()
        });
        assert_eq!(value(&options, c"page-ranges").unwrap(), "1-5,9-9");
        assert_eq!(value(&options, c"sides").unwrap(), "two-sided-short-edge");
    }

    #[test]
    fn one_paper_only_if_all_pages_agree() {
        let a4 = paper_of(21000, 29700);
        let turned = paper_of(29704, 20990);
        let letter = paper_of(21590, 27940);
        assert_eq!(common_paper([a4, turned].into_iter()), Some(a4));
        assert_eq!(common_paper([a4, letter].into_iter()), None);
        assert_eq!(common_paper([].into_iter()), None);
    }

    #[test]
    fn a_busy_printer_is_not_stuck() {
        let printer = |state, reasons: &str| PrinterState {
            state,
            reasons: reasons.into(),
        };
        assert_eq!(stuck(JOB_PENDING, &printer(4, "none"), ""), None);
        let stopped = printer(PRINTER_STOPPED, "paused");
        assert!(stuck(JOB_PENDING, &stopped, "").unwrap().1);
        let message = "The printer may not exist or is unavailable at this time.";
        assert!(!stuck(5, &printer(4, "none"), message).unwrap().1);
    }
}
