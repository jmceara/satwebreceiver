// SPDX-License-Identifier: GPL-3.0-or-later

//! `--check` (task 140): what an installation needs, verified for the account that runs the
//! command and printed as a short report. Read-only: it creates, repairs and stops nothing, and it
//! can run beside the station (a receiver in use is never opened).

use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::time::Duration;

use swr_config::{CommandLine, Environment, LoadInput, Settings, Validator};

use crate::datadir::{self, Paths};
use crate::exit::ExitStatus;

/// Time given to the program that holds the port to answer.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(3);
/// Written and removed to prove that the data directory accepts files.
const PROBE_FILE: &str = ".check-probe";

/// How one item of the report ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// As it must be.
    Good,
    /// The station starts, but the operator should know.
    Attention,
    /// The station does not start, or cannot work, like this.
    Problem,
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(match self {
            Self::Good => "ok",
            Self::Attention => "warning",
            Self::Problem => "PROBLEM",
        })
    }
}

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// What was verified.
    pub name: &'static str,
    /// The result.
    pub verdict: Verdict,
    /// What was found and, when something is wrong, what to do.
    pub detail: String,
}

fn item(name: &'static str, verdict: Verdict, detail: impl Into<String>) -> Item {
    Item {
        name,
        verdict,
        detail: detail.into(),
    }
}

/// Runs the checks, prints the report and returns `Success` when there is no problem.
pub fn run(cli: &CommandLine, env: &Environment, validator: &Validator) -> ExitStatus {
    let items = collect(cli, env, validator);
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{} {}", swr_core::APP_NAME, crate::version::BUILD);
    for Item {
        name,
        verdict,
        detail,
    } in &items
    {
        let _ = writeln!(out, "  {verdict:<8} {name:<14} {detail}");
    }
    let count = |wanted| items.iter().filter(|i| i.verdict == wanted).count();
    let (problems, warnings) = (count(Verdict::Problem), count(Verdict::Attention));
    let _ = writeln!(out, "{problems} problem(s), {warnings} warning(s)");
    if problems == 0 {
        ExitStatus::Success
    } else if items
        .iter()
        .any(|i| i.name == "configuration" && i.verdict == Verdict::Problem)
    {
        ExitStatus::Config
    } else {
        ExitStatus::Startup
    }
}

fn collect(cli: &CommandLine, env: &Environment, validator: &Validator) -> Vec<Item> {
    let mut items = vec![account(crate::account::is_root())];
    let (settings, paths) = match configuration(cli, env, validator) {
        Ok((settings, paths, found)) => {
            items.push(found);
            (settings, paths)
        }
        Err(problem) => {
            items.push(problem);
            return items;
        }
    };
    items.push(data_directory(&paths.data_dir));
    items.push(databases(&settings, &paths.data_dir));
    items.push(permissions(&paths, &settings));
    let (port, running) = port(settings.network.listen_address, settings.network.port);
    items.push(port);
    items.push(receivers(running));
    items
}

fn account(root: bool) -> Item {
    if root {
        item("account", Verdict::Problem, crate::account::REFUSAL)
    } else {
        item("account", Verdict::Good, "not an administrator account")
    }
}

/// The configuration the station would start with. The file is only read: the start-up would keep
/// a copy of an invalid one and go on with another (task 029), which a check must not do.
fn configuration(
    cli: &CommandLine,
    env: &Environment,
    validator: &Validator,
) -> Result<(Settings, Paths, Item), Item> {
    let problem = |detail: String| item("configuration", Verdict::Problem, detail);
    let location = swr_config::locate(cli, env);
    let path = datadir::absolute(&location.config).map_err(|e| problem(e.to_string()))?;
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => {
            return Err(problem(format!("cannot read {}: {error}", path.display())));
        }
    };
    let loaded = swr_config::load(&LoadInput {
        file: text.as_deref(),
        path: &path,
        cli,
        env,
    })
    .map_err(|e| problem(e.to_string()))?;
    let mut settings = loaded.settings;
    let data_dir =
        datadir::absolute(&settings.general.data_dir).map_err(|e| problem(e.to_string()))?;
    settings.general.data_dir.clone_from(&data_dir);
    let valid = validator
        .validate_settings(&settings)
        .map_err(|e| problem(e.to_string()))?;
    let found = if text.is_none() {
        item(
            "configuration",
            Verdict::Good,
            format!("no file at {}: the defaults are used", path.display()),
        )
    } else if valid.warnings.is_empty() {
        item(
            "configuration",
            Verdict::Good,
            format!("{} is valid", path.display()),
        )
    } else {
        let notes: Vec<String> = valid
            .warnings
            .iter()
            .map(|w| format!("{}: {}", w.path, w.message()))
            .collect();
        item(
            "configuration",
            Verdict::Attention,
            format!("{}: {}", path.display(), notes.join("; ")),
        )
    };
    let settings = valid.settings;
    let products_dir = settings.storage.resolved_products_dir(&data_dir);
    let paths = Paths {
        data_dir,
        config: path,
        products_dir,
    };
    Ok((settings, paths, found))
}

fn databases(settings: &Settings, data_dir: &Path) -> Item {
    match crate::downgrade::databases(&settings.database, data_dir) {
        Some(message) => item("databases", Verdict::Problem, message),
        None => item(
            "databases",
            Verdict::Good,
            "none was written by a newer version",
        ),
    }
}

fn data_directory(path: &Path) -> Item {
    const NAME: &str = "data directory";
    match std::fs::metadata(path) {
        Ok(found) if found.is_dir() => {}
        Ok(_) => {
            return item(
                NAME,
                Verdict::Problem,
                format!("{} is not a directory", path.display()),
            );
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return item(
                NAME,
                Verdict::Attention,
                format!(
                    "{} does not exist; the first start creates it",
                    path.display()
                ),
            );
        }
        Err(error) => {
            return item(
                NAME,
                Verdict::Problem,
                format!("{}: {error}", path.display()),
            );
        }
    }
    let probe = path.join(PROBE_FILE);
    match std::fs::write(&probe, b"").and_then(|()| std::fs::remove_file(&probe)) {
        Ok(()) => item(
            NAME,
            Verdict::Good,
            format!("{} accepts files", path.display()),
        ),
        Err(error) => item(
            NAME,
            Verdict::Problem,
            format!("cannot write to {}: {error}", path.display()),
        ),
    }
}

fn permissions(paths: &Paths, settings: &Settings) -> Item {
    const NAME: &str = "permissions";
    if cfg!(not(unix)) {
        return item(
            NAME,
            Verdict::Good,
            "not verified on this system: they are the ones of the data directory",
        );
    }
    let issues = crate::file_audit::audit(
        paths,
        &swr_storage::db::database_files(&settings.database, &paths.data_dir),
    );
    if issues.is_empty() {
        return item(NAME, Verdict::Good, "closed to the other users");
    }
    let fixes: Vec<String> = issues
        .iter()
        .map(crate::file_audit::Issue::fix)
        .take(5)
        .collect();
    item(
        NAME,
        Verdict::Attention,
        format!("{} too open; run: {}", issues.len(), fixes.join("; ")),
    )
}

/// The port, and whether this station already answers on it.
///
/// Whoever answers is asked first: Windows lets a second program listen on one address of a port
/// that another holds for every address, so a successful bind alone does not prove a free port.
fn port(address: IpAddr, port: u16) -> (Item, bool) {
    const NAME: &str = "port";
    let near = if address.is_unspecified() {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        address
    };
    let taken = || {
        item(
            NAME,
            Verdict::Problem,
            format!(
                "{port} is used by another program (or by a station with HTTPS); see network.port"
            ),
        )
    };
    let near = SocketAddr::new(near, port);
    if let Ok(stream) = TcpStream::connect_timeout(&near, ANSWER_TIMEOUT) {
        return if is_station(stream, near) {
            (
                item(
                    NAME,
                    Verdict::Good,
                    format!("the station is running and answers on port {port}"),
                ),
                true,
            )
        } else {
            (taken(), false)
        };
    }
    let found = match TcpListener::bind(SocketAddr::new(address, port)) {
        Ok(_) => item(NAME, Verdict::Good, format!("{address}:{port} is free")),
        Err(error) if error.kind() == ErrorKind::AddrInUse => taken(),
        Err(error) => item(
            NAME,
            Verdict::Problem,
            format!("cannot listen on {address}:{port}: {error}"),
        ),
    };
    (found, false)
}

/// Whether the interface of this project is served there (plain HTTP).
fn is_station(mut stream: TcpStream, address: SocketAddr) -> bool {
    let _ = stream.set_read_timeout(Some(ANSWER_TIMEOUT));
    let _ = stream.set_write_timeout(Some(ANSWER_TIMEOUT));
    let request = format!("GET / HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut answer = Vec::new();
    // What arrived before a time-out still tells who answers.
    let _ = stream.take(64 * 1024).read_to_end(&mut answer);
    String::from_utf8_lossy(&answer).contains("<title>SatWebReceiver")
}

/// The receivers of this computer and whether this account may open them.
#[cfg(target_os = "linux")]
fn receivers(_running: bool) -> Item {
    usb::report(
        &usb::plugged(Path::new("/sys/bus/usb/devices")),
        Path::new("/dev/bus/usb"),
    )
}

/// The receivers of this computer, as the drivers list them (nothing is opened).
#[cfg(not(target_os = "linux"))]
fn receivers(running: bool) -> Item {
    const NAME: &str = "receivers";
    if running {
        return item(
            NAME,
            Verdict::Good,
            "not verified while the station runs: see its receivers page",
        );
    }
    let mut found = Vec::new();
    let mut failed = Vec::new();
    for driver in swr_sdr_hal::known_drivers() {
        if driver.info().library.is_none() {
            continue;
        }
        let Ok(entry) = driver.entry_point() else {
            continue;
        };
        match entry.discover() {
            Ok(units) => found.extend(
                units
                    .into_iter()
                    .map(|u| format!("{} {}", u.manufacturer, u.model)),
            ),
            Err(error) => failed.push(format!("{}: {error}", driver.info().display_name)),
        }
    }
    if !failed.is_empty() {
        return item(NAME, Verdict::Problem, failed.join("; "));
    }
    if found.is_empty() {
        return item(NAME, Verdict::Attention, NONE_FOUND);
    }
    item(NAME, Verdict::Good, found.join(", "))
}

/// Said when no USB receiver is there: a station can also use one of the network.
const NONE_FOUND: &str =
    "no USB receiver found (needed unless the station uses a receiver of the network)";

#[cfg(target_os = "linux")]
mod usb {
    //! The USB receivers as the kernel lists them. Their device file is opened and closed, which
    //! proves the access without claiming the unit, so a reception in progress is not disturbed.

    use super::{Item, NONE_FOUND, Verdict, item};
    use std::fs;
    use std::path::Path;

    /// Identifiers verified on hardware (`docs/security/hardening.md#usb-device-access`).
    const KNOWN: &[(&str, &str, &str)] = &[
        ("1d50", "60a1", "Airspy"),
        ("0bda", "2838", "RTL-SDR"),
        ("0bda", "2832", "RTL-SDR"),
    ];

    /// One receiver of the USB bus.
    #[derive(Debug, PartialEq, Eq)]
    pub struct Unit {
        pub name: &'static str,
        pub bus: u16,
        pub device: u16,
    }

    pub fn plugged(sysfs: &Path) -> Vec<Unit> {
        let Ok(entries) = fs::read_dir(sysfs) else {
            return Vec::new();
        };
        let mut units: Vec<Unit> = entries
            .flatten()
            .filter_map(|entry| {
                let read = |file: &str| {
                    fs::read_to_string(entry.path().join(file))
                        .ok()
                        .map(|text| text.trim().to_owned())
                };
                let (vendor, product) = (read("idVendor")?, read("idProduct")?);
                let (_, _, name) = KNOWN
                    .iter()
                    .find(|(v, p, _)| *v == vendor && *p == product)?;
                Some(Unit {
                    name,
                    bus: read("busnum")?.parse().ok()?,
                    device: read("devnum")?.parse().ok()?,
                })
            })
            .collect();
        units.sort_by_key(|u| (u.bus, u.device));
        units
    }

    pub fn report(units: &[Unit], nodes: &Path) -> Item {
        const NAME: &str = "receivers";
        if units.is_empty() {
            return item(NAME, Verdict::Attention, NONE_FOUND);
        }
        let mut refused = Vec::new();
        for unit in units {
            let node = nodes.join(format!("{:03}/{:03}", unit.bus, unit.device));
            if let Err(error) = fs::OpenOptions::new().read(true).write(true).open(&node) {
                refused.push(format!("{} ({}): {error}", unit.name, node.display()));
            }
        }
        if refused.is_empty() {
            let names: Vec<&str> = units.iter().map(|u| u.name).collect();
            return item(
                NAME,
                Verdict::Good,
                format!("{}: this account can open them", names.join(", ")),
            );
        }
        item(
            NAME,
            Verdict::Problem,
            format!(
                "{}; this account needs the device rules and the group plugdev",
                refused.join("; ")
            ),
        )
    }

    #[cfg(test)]
    #[allow(clippy::unwrap_used)]
    mod tests {
        use super::*;

        fn unit(root: &Path, name: &str, ids: (&str, &str), bus: &str, device: &str) {
            let dir = root.join(name);
            fs::create_dir(&dir).unwrap();
            for (file, text) in [
                ("idVendor", ids.0),
                ("idProduct", ids.1),
                ("busnum", bus),
                ("devnum", device),
            ] {
                fs::write(dir.join(file), format!("{text}\n")).unwrap();
            }
        }

        #[test]
        fn only_receivers_are_listed_and_their_device_file_decides() {
            let sysfs = tempfile::tempdir().unwrap();
            unit(sysfs.path(), "1-1", ("1d50", "60a1"), "1", "4");
            unit(sysfs.path(), "1-2", ("046d", "c52b"), "1", "5"); // a mouse
            fs::create_dir(sysfs.path().join("1-0:1.0")).unwrap(); // an interface: no identifiers
            let units = plugged(sysfs.path());
            assert_eq!(units.len(), 1);
            assert_eq!((units[0].name, units[0].device), ("Airspy", 4));

            let nodes = tempfile::tempdir().unwrap();
            let missing = report(&units, nodes.path());
            assert_eq!(missing.verdict, Verdict::Problem);
            assert!(missing.detail.contains("001/004"), "{}", missing.detail);
            fs::create_dir(nodes.path().join("001")).unwrap();
            fs::write(nodes.path().join("001/004"), b"").unwrap();
            assert_eq!(report(&units, nodes.path()).verdict, Verdict::Good);
            assert_eq!(report(&[], nodes.path()).verdict, Verdict::Attention);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn root_is_a_problem() {
        assert_eq!(account(true).verdict, Verdict::Problem);
        assert_eq!(account(false).verdict, Verdict::Good);
    }

    #[test]
    fn the_data_directory_is_verified_without_creating_it() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("data");
        assert_eq!(data_directory(&missing).verdict, Verdict::Attention);
        assert!(!missing.exists());
        assert_eq!(data_directory(root.path()).verdict, Verdict::Good);
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
        let file = root.path().join("file");
        std::fs::write(&file, b"").unwrap();
        assert_eq!(data_directory(&file).verdict, Verdict::Problem);
    }

    #[test]
    fn a_port_of_another_program_is_a_problem() {
        let holder = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let taken = holder.local_addr().unwrap();
        // It accepts and answers something that is not the station.
        let other = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = holder.accept() {
                let _ = stream.read(&mut [0u8; 512]);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\n\r\nhello");
            }
        });
        let (found, running) = port(taken.ip(), taken.port());
        other.join().unwrap();
        assert_eq!(found.verdict, Verdict::Problem, "{}", found.detail);
        assert!(!running);
    }
}
