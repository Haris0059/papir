//! The command line another program uses to start us. Parsed by hand from
//! `OsString` so that a path which is not valid Unicode still opens.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::ui::{Lang, Theme};

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Version,
    Open {
        title: Option<String>,
        lang: Lang,
        theme: Theme,
        path: PathBuf,
    },
}

/// `args` without the program name. Errors never repeat an argument: it could
/// be a file name or a title.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, &'static str> {
    let mut args = args.into_iter();
    let (mut title, mut lang, mut theme, mut path) = (None, None, None, None);
    let mut count = 0;
    let mut version = false;
    while let Some(arg) = args.next() {
        count += 1;
        match arg.to_str() {
            Some("--version") => version = true,
            Some("--title") => {
                let value = args.next().ok_or("--title needs a value")?;
                if title.replace(value).is_some() {
                    return Err("--title given twice");
                }
            }
            Some("--lang") => {
                let value = match args.next().as_ref().and_then(|v| v.to_str()) {
                    Some("bs") => Lang::Bs,
                    Some("en") => Lang::En,
                    _ => return Err("--lang must be bs or en"),
                };
                if lang.replace(value).is_some() {
                    return Err("--lang given twice");
                }
            }
            Some("--theme") => {
                let value = match args.next().as_ref().and_then(|v| v.to_str()) {
                    Some("light") => Theme::Light,
                    Some("dark") => Theme::Dark,
                    _ => return Err("--theme must be light or dark"),
                };
                if theme.replace(value).is_some() {
                    return Err("--theme given twice");
                }
            }
            _ if arg.as_encoded_bytes().starts_with(b"--") => return Err("unknown option"),
            _ => {
                if path.replace(PathBuf::from(arg)).is_some() {
                    return Err("more than one file");
                }
            }
        }
    }
    if version {
        return if count == 1 {
            Ok(Command::Version)
        } else {
            Err("--version takes nothing else")
        };
    }
    Ok(Command::Open {
        title: title
            .map(|t| t.to_string_lossy().into_owned())
            .filter(|t| !t.is_empty()),
        lang: lang.unwrap_or_default(),
        theme: theme.unwrap_or_default(),
        path: path.ok_or("no file given")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Result<Command, &'static str> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn full_command_line() {
        let got = run(&[
            "--title",
            "Računi 12.2026",
            "--lang",
            "en",
            "--theme",
            "dark",
            "/a b/č.pdf",
        ]);
        assert_eq!(
            got,
            Ok(Command::Open {
                title: Some("Računi 12.2026".into()),
                lang: Lang::En,
                theme: Theme::Dark,
                path: "/a b/č.pdf".into(),
            })
        );
    }

    #[test]
    fn defaults_and_version() {
        assert_eq!(
            run(&["x.pdf"]),
            Ok(Command::Open {
                title: None,
                lang: Lang::Bs,
                theme: Theme::Light,
                path: "x.pdf".into(),
            })
        );
        assert_eq!(run(&["--version"]), Ok(Command::Version));
    }

    #[test]
    fn wrong_arguments() {
        for bad in [
            &[][..],
            &["--lang", "de", "x.pdf"],
            &["--theme", "x.pdf"],
            &["--title"],
            &["--print", "x.pdf"],
            &["a.pdf", "b.pdf"],
            &["--version", "x.pdf"],
            &["--lang", "bs", "--lang", "en", "x.pdf"],
        ] {
            assert!(run(bad).is_err(), "{bad:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn path_that_is_not_utf8() {
        use std::os::unix::ffi::OsStringExt;
        let raw = OsString::from_vec(b"/tmp/\xff.pdf".to_vec());
        let Ok(Command::Open { path, .. }) = parse([raw.clone()]) else {
            panic!("not accepted");
        };
        assert_eq!(path.into_os_string(), raw);
    }
}
