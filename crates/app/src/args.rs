// SPDX-License-Identifier: GPL-3.0-or-later

//! Command-line arguments.

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

/// Usage text printed for `--help` and after a usage error.
pub const USAGE: &str = "\
Usage: satwebreceiver [OPTIONS]
       satwebreceiver --check [OPTIONS]
       satwebreceiver create-admin --user <NAME> [OPTIONS]

Commands:
  create-admin           Create an administrator account; the password is the first line of
                         standard input (12 to 128 characters). Run it while the server is
                         stopped.

Options:
      --check            Verify the account, configuration, permissions, port and receivers of this
                         installation, print a report and exit; changes nothing
      --config <PATH>    Configuration file (default: <data directory>/satwebreceiver.json)
      --data-dir <PATH>  Data directory (default: ./data)
      --user <NAME>      User name of the account to create (create-admin only)
  -V, --version          Print the name and version and exit
  -h, --help             Print this help and exit";

/// What the process was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Run the application.
    Run(Options),
    /// Verify the installation and print a report (task 140).
    Check(Options),
    /// Run under the Windows service manager (task 140); not in the usage text, because only the
    /// installer registers it.
    #[cfg(windows)]
    Service(Options),
    /// Create an administrator account (task 116), the password read from standard input.
    CreateAdmin {
        /// Where the configuration and the data directory are.
        options: Options,
        /// User name of the account.
        user: String,
    },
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
    let mut args = args.into_iter().peekable();
    let create_admin = args
        .next_if(|arg| arg.to_string_lossy() == "create-admin")
        .is_some();
    let mut user: Option<String> = None;
    let mut check = false;
    #[cfg(windows)]
    let mut service = false;
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        match text.as_ref() {
            "--version" | "-V" => return Ok(Command::Version),
            "--help" | "-h" => return Ok(Command::Help),
            "--check" if !create_admin => check = true,
            #[cfg(windows)]
            "--service" if !create_admin => service = true,
            "--config" => {
                let value = args.next().ok_or(UsageError::MissingValue("--config"))?;
                set(&mut options.config, "--config", value)?;
            }
            "--data-dir" => {
                let value = args.next().ok_or(UsageError::MissingValue("--data-dir"))?;
                set(&mut options.data_dir, "--data-dir", value)?;
            }
            "--user" if create_admin => {
                let value = args.next().ok_or(UsageError::MissingValue("--user"))?;
                set_user(&mut user, value)?;
            }
            _ => {
                if let Some(value) = text.strip_prefix("--config=") {
                    set(&mut options.config, "--config", value.into())?;
                } else if let Some(value) = text.strip_prefix("--data-dir=") {
                    set(&mut options.data_dir, "--data-dir", value.into())?;
                } else if let Some(value) = text.strip_prefix("--user=").filter(|_| create_admin) {
                    set_user(&mut user, value.into())?;
                } else {
                    return Err(UsageError::Unknown(arg.clone()));
                }
            }
        }
    }
    if create_admin {
        let user = user.ok_or(UsageError::MissingValue("--user"))?;
        return Ok(Command::CreateAdmin { options, user });
    }
    if check {
        return Ok(Command::Check(options));
    }
    #[cfg(windows)]
    if service {
        return Ok(Command::Service(options));
    }
    Ok(Command::Run(options))
}

fn set_user(slot: &mut Option<String>, value: OsString) -> Result<(), UsageError> {
    let text = value.into_string().map_err(UsageError::Unknown)?;
    if text.is_empty() {
        return Err(UsageError::MissingValue("--user"));
    }
    if slot.replace(text).is_some() {
        return Err(UsageError::Repeated("--user"));
    }
    Ok(())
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
    fn create_admin_needs_a_user_and_takes_the_paths() {
        assert_eq!(
            parse_strs(&["create-admin", "--user", "admin", "--data-dir", "d"]),
            Ok(Command::CreateAdmin {
                options: Options {
                    config: None,
                    data_dir: Some("d".into()),
                },
                user: "admin".into(),
            })
        );
        assert_eq!(
            parse_strs(&["create-admin", "--user=admin"]),
            Ok(Command::CreateAdmin {
                options: Options::default(),
                user: "admin".into(),
            })
        );
        assert_eq!(
            parse_strs(&["create-admin"]),
            Err(UsageError::MissingValue("--user"))
        );
        assert_eq!(
            parse_strs(&["create-admin", "--user", "a", "--user", "b"]),
            Err(UsageError::Repeated("--user"))
        );
        // `--user` belongs to the command only; a password is never an argument.
        assert!(parse_strs(&["--user", "admin"]).is_err());
        assert!(parse_strs(&["create-admin", "--user", "a", "--password", "x"]).is_err());
    }

    #[test]
    fn repeated_option_is_rejected() {
        assert_eq!(
            parse_strs(&["--config", "a", "--config", "b"]),
            Err(UsageError::Repeated("--config"))
        );
    }

    #[test]
    fn check_takes_the_options_of_a_run_and_not_the_ones_of_an_account() {
        let words = |list: &[&str]| parse(list.iter().map(OsString::from).collect::<Vec<_>>());
        assert_eq!(
            words(&["--check", "--data-dir", "d"]),
            Ok(Command::Check(Options {
                config: None,
                data_dir: Some(PathBuf::from("d")),
            }))
        );
        assert!(words(&["create-admin", "--check", "--user", "x"]).is_err());
    }

}
