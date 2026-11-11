// SPDX-License-Identifier: GPL-3.0-or-later

//! Command-line arguments.

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

/// Usage text printed for `--help` and after a usage error.
pub const USAGE: &str = "\
Usage: satwebreceiver [OPTIONS]

Options:
      --config <PATH>    Configuration file (default: <data directory>/satwebreceiver.json)
      --data-dir <PATH>  Data directory (default: ./data)
  -V, --version          Print the name and version and exit
  -h, --help             Print this help and exit";

/// What the process was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Run the application.
    Run(Options),
    /// Print the name and version.
    Version,
    /// Print the usage text.
    Help,
}

/// Options of a normal run; `None` selects the default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// Configuration file path.
    pub config: Option<PathBuf>,
    /// Data directory path.
    pub data_dir: Option<PathBuf>,
}

/// Malformed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageError {
    /// Argument that is not recognized.
    Unknown(OsString),
    /// Option without its value.
    MissingValue(&'static str),
    /// Option given more than once.
    Repeated(&'static str),
}

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(arg) => write!(f, "unknown argument: {}", arg.to_string_lossy()),
            Self::MissingValue(name) => write!(f, "option {name} requires a value"),
            Self::Repeated(name) => write!(f, "option {name} given more than once"),
        }
    }
}

impl std::error::Error for UsageError {}

/// Parses the arguments that follow the program name.
///
/// # Errors
/// Returns a [`UsageError`] for an unknown option, a missing value or a repeated option.
pub fn parse<I>(args: I) -> Result<Command, UsageError>
where
    I: IntoIterator<Item = OsString>,
{
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        match text.as_ref() {
            "--version" | "-V" => return Ok(Command::Version),
            "--help" | "-h" => return Ok(Command::Help),
            "--config" => {
                let value = args.next().ok_or(UsageError::MissingValue("--config"))?;
                set(&mut options.config, "--config", value)?;
            }
            "--data-dir" => {
                let value = args.next().ok_or(UsageError::MissingValue("--data-dir"))?;
                set(&mut options.data_dir, "--data-dir", value)?;
            }
            _ => {
                if let Some(value) = text.strip_prefix("--config=") {
                    set(&mut options.config, "--config", value.into())?;
                } else if let Some(value) = text.strip_prefix("--data-dir=") {
                    set(&mut options.data_dir, "--data-dir", value.into())?;
                } else {
                    return Err(UsageError::Unknown(arg.clone()));
                }
            }
        }
    }
    Ok(Command::Run(options))
}

fn set(slot: &mut Option<PathBuf>, name: &'static str, value: OsString) -> Result<(), UsageError> {
    if value.is_empty() {
        return Err(UsageError::MissingValue(name));
    }
    if slot.replace(PathBuf::from(value)).is_some() {
        return Err(UsageError::Repeated(name));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_strs(args: &[&str]) -> Result<Command, UsageError> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn defaults_when_no_arguments() {
        assert_eq!(parse_strs(&[]), Ok(Command::Run(Options::default())));
    }

    #[test]
    fn accepts_both_paths_in_both_forms() {
        let expected = Command::Run(Options {
            config: Some("c.json".into()),
            data_dir: Some("d".into()),
        });
        assert_eq!(
            parse_strs(&["--config", "c.json", "--data-dir", "d"]),
            Ok(expected.clone())
        );
        assert_eq!(
            parse_strs(&["--config=c.json", "--data-dir=d"]),
            Ok(expected)
        );
    }

    #[test]
    fn version_and_help() {
        assert_eq!(parse_strs(&["--version"]), Ok(Command::Version));
        assert_eq!(parse_strs(&["-V"]), Ok(Command::Version));
        assert_eq!(parse_strs(&["--help"]), Ok(Command::Help));
        assert_eq!(parse_strs(&["-h"]), Ok(Command::Help));
    }

    #[test]
    fn unknown_argument_is_rejected() {
        assert_eq!(
            parse_strs(&["--bogus"]),
            Err(UsageError::Unknown("--bogus".into()))
        );
        assert!(parse_strs(&["positional"]).is_err());
    }

    #[test]
    fn missing_or_empty_value_is_rejected() {
        assert_eq!(
            parse_strs(&["--config"]),
            Err(UsageError::MissingValue("--config"))
        );
        assert_eq!(
            parse_strs(&["--data-dir="]),
            Err(UsageError::MissingValue("--data-dir"))
        );
    }

    #[test]
    fn repeated_option_is_rejected() {
        assert_eq!(
            parse_strs(&["--config", "a", "--config", "b"]),
            Err(UsageError::Repeated("--config"))
        );
    }
}
