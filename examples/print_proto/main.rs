//! Printing prototype: makes test documents, prints them, checks the result.
//!
//!   print_proto generate <pages> <out.pdf>
//!   print_proto printers
//!   print_proto print <file.pdf> [--printer X] [--ranges 1-5,9] [--copies n]
//!                     [--duplex off|long|short] [--output file] [--cancel-after-pages n]
//!   print_proto verify <original.pdf> <printed.pdf> [--ranges 1-5,9] [--copies n]

use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use papir::pdf;
use papir::print::{self, Duplex, Job, Pdf, Progress};

mod testpdf;
mod verify;

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(2)
        }
    }
}

fn parse_ranges(text: &str) -> Result<Vec<(u32, u32)>, Box<dyn Error>> {
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for part in text.split(',') {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        let (a, b) = (a.trim().parse()?, b.trim().parse()?);
        if a == 0 || b < a || ranges.last().is_some_and(|last| a <= last.1) {
            return Err("ranges must be ascending and must not overlap".into());
        }
        ranges.push((a, b));
    }
    Ok(ranges)
}

/// Returns false when printing or a check failed.
fn run(mut args: Vec<String>) -> Result<bool, Box<dyn Error>> {
    let mut flag = |name: &str| -> Option<String> {
        let at = args.iter().position(|arg| arg == name)?;
        args.remove(at);
        (at < args.len()).then(|| args.remove(at))
    };
    let printer = flag("--printer");
    let ranges = match flag("--ranges") {
        Some(text) => parse_ranges(&text)?,
        None => Vec::new(),
    };
    let copies: u32 = flag("--copies").map_or(Ok(1), |v| v.parse())?;
    let duplex = match flag("--duplex").as_deref() {
        None => Duplex::PrinterDefault,
        Some("off") => Duplex::Off,
        Some("long") => Duplex::LongEdge,
        Some("short") => Duplex::ShortEdge,
        Some(_) => return Err("--duplex off|long|short".into()),
    };
    let output = flag("--output").map(PathBuf::from);
    let cancel_after: Option<u32> = flag("--cancel-after-pages")
        .map(|v| v.parse())
        .transpose()?;

    // Development tool: take PDFium from the repository unless told otherwise.
    let pdfium_dir = std::env::var_os("PAPIR_PDFIUM_DIR").map(PathBuf::from);
    if let Some(dir) = pdfium_dir {
        pdf::bind(&dir).map_err(|e| format!("{e:?}"))?;
    }

    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["generate", pages, out] => {
            std::fs::write(out, testpdf::generate(pages.parse()?))?;
        }
        ["printers"] => {
            for printer in print::printers().map_err(|e| format!("{e:?}"))? {
                let mark = if printer.is_default { " (default)" } else { "" };
                println!("{}\t{}{mark}", printer.id, printer.label);
            }
        }
        ["print", file] => {
            let data: Pdf = std::fs::read(file)?.into();
            let printer = match printer {
                Some(printer) => printer,
                None => {
                    print::printers()
                        .map_err(|e| format!("{e:?}"))?
                        .into_iter()
                        .find(|p| p.is_default)
                        .ok_or("NoPrinter: there is no default printer")?
                        .id
                }
            };
            let pages = {
                let _lock = pdf::lock();
                pdf::open(&data)
                    .map_err(|e| format!("{e:?}"))?
                    .pages()
                    .len() as u32
            };
            let job = Job {
                printer,
                ranges: if ranges.is_empty() {
                    vec![(1, pages)]
                } else {
                    ranges
                },
                copies,
                duplex,
                output,
            };
            return Ok(print_job(data, &job, pages, cancel_after));
        }
        ["verify", original, printed] => {
            let failures = verify::verify(
                &std::fs::read(original)?,
                &std::fs::read(printed)?,
                &ranges,
                copies,
            )?;
            for failure in failures.iter().take(20) {
                println!("FAIL {failure}");
            }
            println!(
                "{}",
                if failures.is_empty() {
                    "PASS".to_owned()
                } else {
                    format!("{} failures", failures.len())
                }
            );
            return Ok(failures.is_empty());
        }
        _ => return Err("usage: generate | printers | print | verify".into()),
    }
    Ok(true)
}

fn print_job(data: Pdf, job: &Job, pages: u32, cancel_after: Option<u32>) -> bool {
    let cancel = AtomicBool::new(false);
    let started = Instant::now();
    let mut last = None;
    let result = print::print(
        data,
        job,
        &mut |progress| {
            last = Some(progress);
            let reached = |n: u32| match progress {
                Progress::Pages { done, .. } => done >= n,
                Progress::Bytes { done, total } => done * u64::from(pages) >= total * u64::from(n),
                Progress::Processing => true,
            };
            if cancel_after.is_some_and(reached) {
                cancel.store(true, Ordering::Relaxed);
            }
        },
        &cancel,
    );
    println!("last progress: {last:?}");
    println!("elapsed_s: {:.2}", started.elapsed().as_secs_f32());
    println!("peak_mib: {:.1}", peak_memory() as f64 / 1024.0 / 1024.0);
    println!("result: {result:?}");
    result.is_ok()
}

/// Peak resident memory of this process in bytes.
#[cfg(target_os = "linux")]
fn peak_memory() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
            line.split_whitespace().nth(1)?.parse::<u64>().ok()
        })
        .map_or(0, |kib| kib * 1024)
}

#[cfg(windows)]
fn peak_memory() -> u64 {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;

    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: the structure and its size match; the pseudo handle needs no close.
    let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
    if ok.is_ok() {
        counters.PeakWorkingSetSize as u64
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::parse_ranges;

    #[test]
    fn ranges() {
        assert_eq!(parse_ranges("1-5,9").unwrap(), vec![(1, 5), (9, 9)]);
        for bad in ["", "0", "5-1", "1-3,3", "4,2", "a"] {
            assert!(parse_ranges(bad).is_err(), "{bad}");
        }
    }
}
