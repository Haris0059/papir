// No console window on Windows.
#![windows_subsystem = "windows"]

use std::io::Write;
use std::process::ExitCode;

use papir::cli::{self, Command};
use papir::pdf;
use papir::print::Pdf;
use papir::ui::{self, Config};

const ARGUMENTS: u8 = 2;
const FILE: u8 = 3;
const OTHER: u8 = 4;

fn main() -> ExitCode {
    install_panic_hook();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, message)) => {
            report(message);
            ExitCode::from(code)
        }
    }
}

/// A panic is "any other error". Its message is not shown: it could quote
/// document contents. The print dialog catches a panic of its own thread and
/// reports it in the window.
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|_| {
        if std::thread::current().name() != Some("print") {
            report("internal error");
            std::process::exit(OTHER.into());
        }
    }));
}

fn run() -> Result<(), (u8, &'static str)> {
    let command = cli::parse(std::env::args_os().skip(1)).map_err(|e| (ARGUMENTS, e))?;
    let (title, lang, theme, path) = match command {
        Command::Version => {
            attach_console();
            let _ = writeln!(std::io::stdout(), "{}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Command::Open {
            title,
            lang,
            theme,
            path,
        } => (title, lang, theme, path),
    };
    // Read once and close: the caller may delete the file from now on.
    let pdf: Pdf = std::fs::read(path)
        .map_err(|_| (FILE, "cannot read the file"))?
        .into();
    check(&pdf)?;
    ui::run(Config {
        title,
        lang,
        theme,
        pdf,
    })
    .map_err(|_| (OTHER, "cannot open the window"))
}

/// Before there is a window, so that the exit code is reliable.
fn check(pdf: &[u8]) -> Result<(), (u8, &'static str)> {
    let _lock = pdf::lock();
    match pdf::open(pdf) {
        Ok(document) if !document.pages().is_empty() => Ok(()),
        Err(pdf::Error::Library(_)) => Err((OTHER, "cannot load the PDFium library")),
        _ => Err((FILE, "not a readable PDF")),
    }
}

fn report(message: &str) {
    attach_console();
    let _ = writeln!(std::io::stderr(), "reader: {message}");
}

/// A windowed program has no console of its own; borrow the caller's so that
/// text reaches it. Redirected output is left as it is.
fn attach_console() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        // SAFETY: no pointers; failing (there is no parent console) is fine.
        let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
}

#[cfg(test)]
mod tests {
    /// If the hook exited, the whole test run would end here with code 4.
    #[test]
    fn a_panic_of_the_print_thread_is_left_to_its_owner() {
        super::install_panic_hook();
        let thread = std::thread::Builder::new().name("print".into());
        let joined = thread.spawn(|| panic!("secret")).unwrap().join();
        let _ = std::panic::take_hook();
        assert!(joined.is_err());
    }
}
