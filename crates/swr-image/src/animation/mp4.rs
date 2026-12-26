// SPDX-License-Identifier: GPL-3.0-or-later

//! The MP4 encoder of the animation export (task 222): an external `ffmpeg` program the operator
//! installed and named in the configuration, run as a **separate process** with a fixed argument
//! vector (no shell, no text a user typed: only validated integers and a path this code made),
//! the frames written to its standard input as raw pixels.
//!
//! Nothing is distributed with the station and nothing is simulated: without a working program MP4
//! is `Unsupported` with the reason ([`probe`] runs `<program> -version`). A watchdog stops the
//! program when the job is cancelled or takes longer than [`ENCODE_TIMEOUT`], so a stalled encoder
//! never holds the job: the kill ends the blocked write too.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use swr_image_proc::animation::AnimationError;

/// Longest the program may take to answer `-version`.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest an encoding may take.
pub const ENCODE_TIMEOUT: Duration = Duration::from_mins(10);
/// Most octets of the standard error of the program that are kept.
pub const STDERR_LIMIT: usize = 64 * 1024;
/// Longest first line of `-version` that is kept.
const VERSION_LINE_MAX: usize = 200;
/// Most octets of the standard output read from `-version`.
const VERSION_OUTPUT_MAX: usize = 16 * 1024;

/// The raw pixel format of the frames written to the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// One octet per pixel.
    Gray,
    /// Three octets per pixel.
    Rgb24,
}

impl PixelFormat {
    /// The name `ffmpeg` knows it by.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Gray => "gray",
            Self::Rgb24 => "rgb24",
        }
    }

    /// Octets per pixel.
    #[must_use]
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Gray => 1,
            Self::Rgb24 => 3,
        }
    }
}

/// Why the configured program cannot be used, in words for the operator.
///
/// # Errors
///
/// The reason: nothing configured, not an absolute path, not a file.
pub fn check_path(configured: &str) -> Result<PathBuf, String> {
    let text = configured.trim();
    if text.is_empty() {
        return Err("no ffmpeg program is configured (images.animationFfmpegPath)".to_owned());
    }
    let path = PathBuf::from(text);
    if !path.is_absolute() {
        return Err("the ffmpeg path must be an absolute path".to_owned());
    }
    match std::fs::metadata(&path) {
        Ok(metadata) if metadata.is_file() => Ok(path),
        Ok(_) => Err("the ffmpeg path is not a file".to_owned()),
        Err(_) => Err("the ffmpeg path does not exist".to_owned()),
    }
}

pub(super) fn command(program: &Path) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console window flashes up for a background job.
        command.creation_flags(0x0800_0000);
    }
    command
}

/// Runs `<program> -version` and returns its first line. The program must answer within `timeout`
/// and exit successfully.
///
/// # Errors
///
/// The reason the program cannot be used.
pub fn probe(program: &Path, timeout: Duration) -> Result<String, String> {
    let mut child = command(program)
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("the program could not be started ({})", error.kind()))?;
    let mut stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(out) = stdout.as_mut() {
            let _ = out.take(VERSION_OUTPUT_MAX as u64).read_to_end(&mut text);
        }
        text
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(format!(
                    "the program did not answer -version within {} seconds",
                    timeout.as_secs()
                ));
            }
            Err(_) => return Err("the program could not be waited for".to_owned()),
        }
    };
    let output = reader.join().unwrap_or_default();
    if !status.success() {
        return Err("the program exited with an error for -version".to_owned());
    }
    let text = String::from_utf8_lossy(&output);
    let line = text.lines().next().unwrap_or("").trim();
    if line.is_empty() {
        return Err("the program printed no version line".to_owned());
    }
    Ok(line.chars().take(VERSION_LINE_MAX).collect())
}

/// The argument vector of one encoding: raw frames of `width` x `height` pixels in `format` on the
/// standard input at `fps`, padded to even sides, H.264 at constant rate factor 23 in `yuv420p`
/// with the index first (`+faststart`), written to `output`. The container is named (`-f mp4`)
/// because the temporary file has no extension.
#[must_use]
pub fn arguments(
    format: PixelFormat,
    width: u32,
    height: u32,
    fps: u32,
    output: &Path,
) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "rawvideo",
        "-pix_fmt",
        format.name(),
        "-s",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    arguments.push(format!("{width}x{height}").into());
    arguments.push("-r".into());
    arguments.push(fps.to_string().into());
    for fixed in [
        "-i",
        "-",
        "-vf",
        "pad=ceil(iw/2)*2:ceil(ih/2)*2",
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-crf",
        "23",
        "-movflags",
        "+faststart",
        "-f",
        "mp4",
        "-y",
    ] {
        arguments.push(fixed.into());
    }
    arguments.push(output.into());
    arguments
}

/// How the watchdog ended the program, if it did.
const NOT_KILLED: u8 = 0;
const KILLED_CANCELLED: u8 = 1;
const KILLED_TIMEOUT: u8 = 2;

/// A running encoder.
pub struct Encoder {
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
    stderr: Option<JoinHandle<Vec<u8>>>,
    watchdog: Option<JoinHandle<()>>,
    done: Arc<AtomicBool>,
    killed: Arc<std::sync::atomic::AtomicU8>,
}

impl Encoder {
    /// Starts `program` with `arguments`. The job `cancel` flag and `timeout` are watched by a
    /// thread that kills the program when either fires.
    ///
    /// # Errors
    ///
    /// The reason the program could not be started.
    pub fn spawn(
        program: &Path,
        arguments: &[OsString],
        cancel: Arc<AtomicBool>,
        timeout: Duration,
    ) -> Result<Self, AnimationError> {
        let mut child = command(program)
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| AnimationError::Io(error.kind()))?;
        let stdin = child.stdin.take();
        let mut stderr = child.stderr.take();
        let reader = std::thread::spawn(move || {
            let mut kept = Vec::new();
            if let Some(err) = stderr.as_mut() {
                let mut block = [0_u8; 4096];
                // Reads to the end so the program never blocks on a full pipe; keeps the first
                // STDERR_LIMIT octets.
                while let Ok(count) = err.read(&mut block) {
                    if count == 0 {
                        break;
                    }
                    let room = STDERR_LIMIT.saturating_sub(kept.len());
                    kept.extend_from_slice(&block[..count.min(room)]);
                }
            }
            kept
        });
        let child = Arc::new(Mutex::new(child));
        let done = Arc::new(AtomicBool::new(false));
        let killed = Arc::new(std::sync::atomic::AtomicU8::new(NOT_KILLED));
        let watch = (Arc::clone(&child), Arc::clone(&done), Arc::clone(&killed));
        let deadline = Instant::now() + timeout;
        let watchdog = std::thread::spawn(move || {
            let (child, done, killed) = watch;
            while !done.load(Ordering::Acquire) {
                let reason = if cancel.load(Ordering::Acquire) {
                    KILLED_CANCELLED
                } else if Instant::now() >= deadline {
                    KILLED_TIMEOUT
                } else {
                    std::thread::sleep(Duration::from_millis(25));
                    continue;
                };
                killed.store(reason, Ordering::Release);
                let _ = child.lock().unwrap_or_else(PoisonError::into_inner).kill();
                return;
            }
        });
        Ok(Self {
            child,
            stdin,
            stderr: Some(reader),
            watchdog: Some(watchdog),
            done,
            killed,
        })
    }

    fn stop_threads(&mut self) -> Vec<u8> {
        self.done.store(true, Ordering::Release);
        if let Some(watchdog) = self.watchdog.take() {
            let _ = watchdog.join();
        }
        self.stderr
            .take()
            .and_then(|reader| reader.join().ok())
            .unwrap_or_default()
    }

    fn killed_error(&self) -> Option<AnimationError> {
        match self.killed.load(Ordering::Acquire) {
            KILLED_CANCELLED => Some(AnimationError::Cancelled),
            KILLED_TIMEOUT => Some(AnimationError::TimedOut),
            _ => None,
        }
    }

    /// Writes one frame of raw pixels to the program.
    ///
    /// # Errors
    ///
    /// [`AnimationError`]: cancelled, timed out, or the program stopped reading (its message is
    /// then the end of its standard error).
    pub fn write_frame(&mut self, pixels: &[u8]) -> Result<(), AnimationError> {
        let Some(stdin) = self.stdin.as_mut() else {
            return Err(AnimationError::Encoder("the encoder is closed".to_owned()));
        };
        match stdin.write_all(pixels) {
            Ok(()) => Ok(()),
            Err(error) => {
                // A killed program closes its end: the write fails, and the reason is the kill.
                if let Some(killed) = self.killed_error() {
                    self.close();
                    return Err(killed);
                }
                let kind = error.kind();
                self.close();
                // The program may be on its way out with a message: say what it said.
                std::thread::sleep(Duration::from_millis(50));
                match self.finish_inner(Some(kind)) {
                    Err(error) => Err(error),
                    Ok(()) => Err(AnimationError::Io(kind)),
                }
            }
        }
    }

    fn close(&mut self) {
        self.stdin = None;
    }

    /// Closes the input and waits for the program to finish.
    ///
    /// # Errors
    ///
    /// [`AnimationError`]: cancelled, timed out, or the program failed (its standard error).
    pub fn finish(mut self) -> Result<(), AnimationError> {
        self.close();
        self.finish_inner(None)
    }

    fn finish_inner(
        &mut self,
        write_failed: Option<std::io::ErrorKind>,
    ) -> Result<(), AnimationError> {
        let status = loop {
            let waited = self
                .child
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .try_wait();
            match waited {
                Ok(Some(status)) => break Some(status),
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(_) => break None,
            }
        };
        let stderr = self.stop_threads();
        if let Some(killed) = self.killed_error() {
            return Err(killed);
        }
        match status {
            Some(status) if status.success() && write_failed.is_none() => Ok(()),
            _ => Err(AnimationError::Encoder(failure_text(&stderr))),
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // An encoder dropped before it finished (an error between two frames) is killed and
        // reaped: no process is left behind.
        self.stdin = None;
        if self.watchdog.is_some() {
            let _ = self
                .child
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .kill();
            let _ = self
                .child
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .wait();
            self.stop_threads();
        }
    }
}

/// The message of a failed encoding: the last lines of the standard error the program printed.
fn failure_text(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return "the encoder failed and said nothing".to_owned();
    }
    let tail = &lines[lines.len().saturating_sub(3)..];
    let joined = tail.join(" / ");
    joined.chars().take(300).collect()
}

/// A stand-in for `ffmpeg` built by the tests (task 222): a small program compiled with `rustc`
/// that records its arguments and the number of octets it read from its standard input, and writes
/// a fixed output file. Its behaviour is chosen by a `.mode` file beside it, so one build serves
/// every test: `ok`, `fail` (a long message on the standard error, exit 1), `hang` (never reads or
/// answers), `big` (a large output), `noversion` (exit 3 for `-version`) and `silent` (no answer to
/// `-version`). No test needs a real `ffmpeg`.
#[cfg(test)]
pub(crate) mod fake {
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    const SOURCE: &str = r#"
use std::io::Read;
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let exe = std::env::current_exe().unwrap();
    let mode = std::fs::read_to_string(exe.with_extension("mode")).unwrap_or_default();
    let mode = mode.trim().to_owned();
    if args.iter().any(|a| a == "-version") {
        if mode == "noversion" { std::process::exit(3); }
        if mode == "silent" { std::thread::sleep(std::time::Duration::from_secs(30)); }
        println!("fake-ffmpeg version 9.9-test");
        println!("second line");
        return;
    }
    let out = args.last().unwrap().clone();
    std::fs::write(format!("{out}.args"), args.join("\n")).unwrap();
    let count_file = exe.with_extension("count");
    let run: u32 = std::fs::read_to_string(&count_file).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0) + 1;
    std::fs::write(&count_file, run.to_string()).unwrap();
    if mode == "hang" || (mode == "hang2nd" && run >= 2) { std::thread::sleep(std::time::Duration::from_secs(60)); return; }
    let mut total = 0u64;
    let mut kept: Vec<u8> = Vec::new();
    let mut buffer = vec![0u8; 65536];
    let mut stdin = std::io::stdin();
    loop {
        match stdin.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                total += n as u64;
                if mode == "dump" { kept.extend_from_slice(&buffer[..n]); }
            }
        }
    }
    std::fs::write(format!("{out}.stdin"), total.to_string()).unwrap();
    if mode == "dump" { std::fs::write(format!("{out}.raw"), &kept).unwrap(); }
    if mode == "fail" {
        eprintln!("FIRST-LINE");
        eprint!("{}", "E".repeat(200_000));
        eprintln!();
        eprintln!("LAST-LINE");
        std::process::exit(1);
    }
    let size: usize = if mode == "big" || (mode == "big2nd" && run >= 2) { 5_000_000 } else { 1000 };
    std::fs::write(&out, vec![7u8; size]).unwrap();
}
"#;

    /// The compiled stand-in, written only by `rustc`. This process never opens it for writing: a
    /// program that a test thread has just written can be refused as busy (`ETXTBSY`) while another
    /// thread starts a process of its own.
    fn built() -> &'static Path {
        static EXE: OnceLock<(tempfile::TempDir, PathBuf)> = OnceLock::new();
        &EXE.get_or_init(|| {
            let dir = tempfile::tempdir().unwrap();
            let source = dir.path().join("fake_ffmpeg.rs");
            std::fs::write(&source, SOURCE).unwrap();
            let exe = dir
                .path()
                .join(if cfg!(windows) { "fake.exe" } else { "fake" });
            let status = std::process::Command::new(
                std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_owned()),
            )
            .arg(&source)
            .arg("-o")
            .arg(&exe)
            .status()
            .expect("rustc is needed to build the stand-in encoder of the tests");
            assert!(status.success());
            (dir, exe)
        })
        .1
    }

    /// A stand-in program in a folder of its own.
    pub(crate) struct Fake {
        pub(crate) dir: tempfile::TempDir,
        pub(crate) program: PathBuf,
    }

    impl Fake {
        pub(crate) fn new(mode: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let program = dir.path().join(if cfg!(windows) {
                "ffmpeg.exe"
            } else {
                "ffmpeg"
            });
            std::fs::hard_link(built(), &program).unwrap();
            let fake = Self { dir, program };
            fake.mode(mode);
            fake
        }

        pub(crate) fn mode(&self, mode: &str) {
            std::fs::write(self.program.with_extension("mode"), mode).unwrap();
        }

        pub(crate) fn path(&self) -> String {
            self.program.to_str().unwrap().to_owned()
        }
    }

    /// The arguments the program recorded for the output `output`.
    pub(crate) fn recorded_arguments(output: &Path) -> Vec<String> {
        std::fs::read_to_string(format!("{}.args", output.display()))
            .unwrap()
            .split('\n')
            .map(str::to_owned)
            .collect()
    }

    /// The octets the program read from its standard input.
    pub(crate) fn recorded_input(output: &Path) -> u64 {
        std::fs::read_to_string(format!("{}.stdin", output.display()))
            .unwrap()
            .parse()
            .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_argument_vector_is_fixed_and_carries_only_numbers_and_the_output_path() {
        let output = Path::new("/data/derived/.animation-1.partial");
        let arguments = arguments(PixelFormat::Gray, 768, 767, 8, output);
        let text: Vec<String> = arguments
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            text,
            [
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "gray",
                "-s",
                "768x767",
                "-r",
                "8",
                "-i",
                "-",
                "-vf",
                "pad=ceil(iw/2)*2:ceil(ih/2)*2",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-crf",
                "23",
                "-movflags",
                "+faststart",
                "-f",
                "mp4",
                "-y",
                "/data/derived/.animation-1.partial",
            ]
        );
        let rgb = super::arguments(PixelFormat::Rgb24, 4, 2, 20, output);
        assert_eq!(rgb[6], OsString::from("rgb24"));
        assert_eq!(rgb[8], OsString::from("4x2"));
        assert_eq!(rgb[10], OsString::from("20"));
        assert_eq!(PixelFormat::Rgb24.bytes_per_pixel(), 3);
        assert_eq!(PixelFormat::Gray.bytes_per_pixel(), 1);
    }

    #[test]
    fn the_configured_path_must_be_an_absolute_existing_file() {
        assert!(check_path("").unwrap_err().contains("no ffmpeg"));
        assert!(check_path("   ").unwrap_err().contains("no ffmpeg"));
        assert!(check_path("ffmpeg").unwrap_err().contains("absolute"));
        let dir = std::env::temp_dir();
        assert!(
            check_path(dir.to_str().unwrap())
                .unwrap_err()
                .contains("not a file")
        );
        let missing = dir.join("swr-no-such-ffmpeg-program");
        assert!(
            check_path(missing.to_str().unwrap())
                .unwrap_err()
                .contains("does not exist")
        );
    }

    #[test]
    fn a_failed_encoding_says_the_last_lines_the_program_printed() {
        assert_eq!(failure_text(b""), "the encoder failed and said nothing");
        assert_eq!(failure_text(b"a\n\nb\nc\nd\ne\n"), "c / d / e");
        assert!(failure_text("x".repeat(1000).as_bytes()).chars().count() <= 300);
    }

    fn encoder(
        fake: &fake::Fake,
        output: &Path,
        cancel: &Arc<AtomicBool>,
        timeout: Duration,
    ) -> Encoder {
        let arguments = arguments(PixelFormat::Gray, 4, 2, 10, output);
        Encoder::spawn(&fake.program, &arguments, Arc::clone(cancel), timeout).unwrap()
    }

    #[test]
    fn the_probe_reads_the_first_line_and_names_every_way_the_program_can_fail() {
        let program = fake::Fake::new("ok");
        assert_eq!(
            probe(&program.program, PROBE_TIMEOUT).unwrap(),
            "fake-ffmpeg version 9.9-test"
        );
        program.mode("noversion");
        assert!(
            probe(&program.program, PROBE_TIMEOUT)
                .unwrap_err()
                .contains("error")
        );
        program.mode("silent");
        let started = Instant::now();
        assert!(
            probe(&program.program, Duration::from_millis(300))
                .unwrap_err()
                .contains("did not answer")
        );
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the silent program was killed"
        );
        let missing = program.dir.path().join("none.exe");
        assert!(
            probe(&missing, PROBE_TIMEOUT)
                .unwrap_err()
                .contains("could not be started")
        );
    }

    #[test]
    fn frames_written_to_the_encoder_arrive_as_raw_pixels_and_the_output_is_made() {
        let program = fake::Fake::new("ok");
        let output = program.dir.path().join("out.part");
        let mut encoder = encoder(
            &program,
            &output,
            &Arc::new(AtomicBool::new(false)),
            ENCODE_TIMEOUT,
        );
        for _ in 0..3 {
            encoder.write_frame(&[9; 8]).unwrap();
        }
        encoder.finish().unwrap();
        assert_eq!(fake::recorded_input(&output), 3 * 4 * 2);
        assert_eq!(std::fs::metadata(&output).unwrap().len(), 1000);
        let arguments = fake::recorded_arguments(&output);
        assert_eq!(arguments[..4], ["-hide_banner", "-loglevel", "error", "-f"]);
        assert_eq!(arguments.last().unwrap(), &output.display().to_string());
    }

    #[test]
    fn a_failing_encoder_reports_the_end_of_what_it_printed_and_the_capture_is_bounded() {
        let program = fake::Fake::new("fail");
        let output = program.dir.path().join("out.part");
        let mut encoder = encoder(
            &program,
            &output,
            &Arc::new(AtomicBool::new(false)),
            ENCODE_TIMEOUT,
        );
        encoder.write_frame(&[1; 8]).unwrap();
        let AnimationError::Encoder(message) = encoder.finish().unwrap_err() else {
            panic!("an encoder error")
        };
        assert!(message.chars().count() <= 300, "{message}");
        // Only the first STDERR_LIMIT octets are kept: the last line never arrives.
        assert!(!message.contains("LAST-LINE"));
        assert!(!output.exists());
    }

    #[test]
    fn a_stalled_encoder_is_killed_at_its_time_limit() {
        let program = fake::Fake::new("hang");
        let output = program.dir.path().join("out.part");
        let started = Instant::now();
        let mut encoder = encoder(
            &program,
            &output,
            &Arc::new(AtomicBool::new(false)),
            Duration::from_millis(400),
        );
        let _ = encoder.write_frame(&[1; 8]);
        assert_eq!(encoder.finish().unwrap_err(), AnimationError::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn a_cancelled_job_kills_the_encoder() {
        let program = fake::Fake::new("hang");
        let output = program.dir.path().join("out.part");
        let cancel = Arc::new(AtomicBool::new(false));
        let mut encoder = encoder(&program, &output, &cancel, ENCODE_TIMEOUT);
        cancel.store(true, Ordering::Release);
        let started = Instant::now();
        let _ = encoder.write_frame(&[1; 8]);
        assert_eq!(encoder.finish().unwrap_err(), AnimationError::Cancelled);
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn a_missing_program_cannot_start() {
        let missing = std::env::temp_dir().join("swr-missing-encoder-program");
        let arguments = arguments(PixelFormat::Gray, 4, 2, 10, Path::new("out"));
        assert!(matches!(
            Encoder::spawn(
                &missing,
                &arguments,
                Arc::new(AtomicBool::new(false)),
                ENCODE_TIMEOUT
            ),
            Err(AnimationError::Io(_))
        ));
    }
}
