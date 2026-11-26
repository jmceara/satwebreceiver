// SPDX-License-Identifier: GPL-3.0-or-later

//! The backup archive container, format version 1 (task 030; stable contract,
//! `docs/operations/backup.md#archive-format`). All integers are little-endian.
//!
//! ```text
//! magic        8 bytes  "SWRBK\r\n\x1a"
//! version      u16      1
//! entry*       u8 1 | u16 name length | name | u8 method (0 stored, 1 raw DEFLATE)
//!                   | u64 stored length | u64 length | 32 bytes SHA-256 of the content | data
//! trailer      u8 0 | u16 entry count | 32 bytes SHA-256 of every byte before these 32
//! ```
//!
//! The entries are exactly [`ENTRIES`], in that order: the manifest (stored), the configuration
//! document and the logical export of the database (both compressed). Nothing follows the
//! trailer. The reader treats the file as untrusted: every length is bounded by [`Limits`] before
//! anything is allocated or written, an entry name is compared with the allow-list (it never
//! becomes a path), the compressed data is inflated into a staging file under the declared length
//! (a larger output is a compression bomb), and every checksum is verified.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use miniz_oxide::deflate::core::{
    CompressorOxide, TDEFLFlush, TDEFLStatus, compress, create_comp_flags_from_zip_params,
};
use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZError, MZFlush, MZStatus};
use sha2::{Digest, Sha256};

use crate::files::hex;

/// The first bytes of an archive.
pub const MAGIC: &[u8; 8] = b"SWRBK\r\n\x1a";
/// Version of the container this version writes and reads.
pub const ARCHIVE_VERSION: u16 = 1;
/// The manifest entry.
pub const MANIFEST_ENTRY: &str = "manifest.json";
/// The configuration document entry.
pub const CONFIGURATION_ENTRY: &str = "configuration.json";
/// The database export entry.
pub const DATABASE_ENTRY: &str = "database.jsonl";
/// The entries of an archive, in order: the allow-list of names.
pub const ENTRIES: [&str; 3] = [MANIFEST_ENTRY, CONFIGURATION_ENTRY, DATABASE_ENTRY];

const METHOD_STORED: u8 = 0;
const METHOD_DEFLATE: u8 = 1;
const TAG_ENTRY: u8 = 1;
const TAG_END: u8 = 0;
const MAX_NAME_BYTES: u16 = 64;
const BLOCK: usize = 64 * 1024;
/// Compression level: a good ratio on JSON for little time on a Raspberry Pi.
const LEVEL: u8 = 6;

/// Limits of an archive that is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Largest archive file, in bytes (also the upload limit).
    pub max_archive_bytes: u64,
    /// Largest total of the entries once inflated, in bytes.
    pub max_total_bytes: u64,
    /// Largest manifest, in bytes.
    pub max_manifest_bytes: u64,
    /// Largest configuration document, in bytes.
    pub max_configuration_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_archive_bytes: 512 << 20,
            max_total_bytes: 4 << 30,
            max_manifest_bytes: 64 << 10,
            max_configuration_bytes: swr_config::backup::MAX_BACKUP_DOCUMENT_BYTES as u64,
        }
    }
}

/// Why an archive is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArchiveError {
    /// Not a backup archive (no magic).
    #[error("the file is not a backup archive")]
    WrongType,
    /// A container of a newer version.
    #[error("the archive has format version {0}, newer than this version reads")]
    NewerFormat(u16),
    /// Larger than a limit (the file, an entry, the total, or an entry that inflates beyond its
    /// declared length).
    #[error("the archive exceeds a size limit")]
    TooLarge,
    /// The file ends early.
    #[error("the archive is truncated")]
    Truncated,
    /// An entry name outside the allow-list, in the wrong place, repeated, or one entry too many.
    #[error("the archive has an entry that is not allowed")]
    EntryNotAllowed,
    /// An entry of the allow-list is missing.
    #[error("the archive misses an entry")]
    MissingEntry,
    /// A checksum does not match.
    #[error("a checksum of the archive does not match")]
    Checksum,
    /// The structure is broken (unknown tag or method, bad compressed data, bytes after the end).
    #[error("the archive is damaged")]
    Corrupt,
    /// Reading or writing failed.
    #[error("the archive could not be read or written: {0}")]
    Io(String),
}

impl From<io::Error> for ArchiveError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            Self::Truncated
        } else {
            Self::Io(format!("{:?}", error.kind()))
        }
    }
}

/// An entry read from an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Name, one of [`ENTRIES`].
    pub name: &'static str,
    /// Length once inflated, in bytes.
    pub size: u64,
    /// SHA-256 of the content, lowercase hexadecimal.
    pub sha256: String,
}

/// What [`read`] extracted.
#[derive(Debug, Clone)]
pub struct Extracted {
    /// The manifest bytes.
    pub manifest: Vec<u8>,
    /// Every entry, in order, the manifest included.
    pub entries: Vec<Entry>,
    /// The configuration document, in the staging directory.
    pub configuration: PathBuf,
    /// The database export, in the staging directory.
    pub database: PathBuf,
}

/// Writes an archive to `destination` (which must not exist) from the manifest and the files of
/// the configuration document and of the database export: under a temporary name, owner-only,
/// synchronized, then renamed. A failure leaves no file. Returns the archive length.
///
/// # Errors
/// [`ArchiveError::Io`] when a file cannot be read or written.
pub fn write(
    destination: &Path,
    manifest: &[u8],
    configuration: &Path,
    database: &Path,
) -> Result<u64, ArchiveError> {
    if destination.exists() {
        return Err(ArchiveError::Io("AlreadyExists".into()));
    }
    let mut partial = destination.as_os_str().to_owned();
    partial.push(".part");
    let partial = PathBuf::from(partial);
    let result = write_to(&partial, manifest, configuration, database)
        .and_then(|length| {
            fs::rename(&partial, destination)?;
            Ok(length)
        });
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result
}

fn write_to(
    path: &Path,
    manifest: &[u8],
    configuration: &Path,
    database: &Path,
) -> Result<u64, ArchiveError> {
    let mut file = crate::backup::owner_only_file(path)?;
    {
        let mut out = BufWriter::new(&mut file);
        out.write_all(MAGIC)?;
        out.write_all(&ARCHIVE_VERSION.to_le_bytes())?;
        out.flush()?;
    }
    write_stored(&mut file, MANIFEST_ENTRY, manifest)?;
    write_deflated(&mut file, CONFIGURATION_ENTRY, configuration)?;
    write_deflated(&mut file, DATABASE_ENTRY, database)?;
    // The trailer digest covers every byte before it, the trailer's tag and count included.
    file.seek(SeekFrom::End(0))?;
    file.write_all(&[TAG_END])?;
    file.write_all(&u16::try_from(ENTRIES.len()).unwrap_or(u16::MAX).to_le_bytes())?;
    file.flush()?;
    file.seek(SeekFrom::Start(0))?;
    let mut hasher = Sha256::new();
    let mut block = vec![0_u8; BLOCK];
    loop {
        let read = file.read(&mut block)?;
        if read == 0 {
            break;
        }
        hasher.update(&block[..read]);
    }
    file.seek(SeekFrom::End(0))?;
    file.write_all(&hasher.finalize())?;
    file.sync_all()?;
    Ok(file.metadata()?.len())
}

fn entry_header(
    out: &mut impl Write,
    name: &str,
    method: u8,
    stored: u64,
    size: u64,
    digest: &[u8],
) -> io::Result<()> {
    out.write_all(&[TAG_ENTRY])?;
    let length = u16::try_from(name.len()).unwrap_or(u16::MAX);
    out.write_all(&length.to_le_bytes())?;
    out.write_all(name.as_bytes())?;
    out.write_all(&[method])?;
    out.write_all(&stored.to_le_bytes())?;
    out.write_all(&size.to_le_bytes())?;
    out.write_all(digest)
}

fn write_stored(file: &mut File, name: &str, content: &[u8]) -> io::Result<()> {
    let size = content.len() as u64;
    let mut out = BufWriter::new(file);
    entry_header(
        &mut out,
        name,
        METHOD_STORED,
        size,
        size,
        &Sha256::digest(content),
    )?;
    out.write_all(content)?;
    out.flush()
}

/// Writes an entry compressed from `source`; the lengths and the digest, known at the end, are
/// written into its header afterwards.
fn write_deflated(file: &mut File, name: &str, source: &Path) -> io::Result<()> {
    let header_at = file.seek(SeekFrom::End(0))?;
    entry_header(file, name, METHOD_DEFLATE, 0, 0, &[0_u8; 32])?;
    let mut input = BufReader::new(File::open(source)?);
    let mut out = BufWriter::new(&mut *file);
    let mut compressor = CompressorOxide::new(create_comp_flags_from_zip_params(
        i32::from(LEVEL),
        -15,
        0,
    ));
    let mut hasher = Sha256::new();
    let mut inbuf = vec![0_u8; BLOCK];
    let mut outbuf = vec![0_u8; BLOCK];
    let (mut size, mut stored) = (0_u64, 0_u64);
    loop {
        let read = input.read(&mut inbuf)?;
        hasher.update(&inbuf[..read]);
        size += read as u64;
        let flush = if read == 0 {
            TDEFLFlush::Finish
        } else {
            TDEFLFlush::None
        };
        let mut pending = &inbuf[..read];
        loop {
            let (status, consumed, produced) = compress(&mut compressor, pending, &mut outbuf, flush);
            out.write_all(&outbuf[..produced])?;
            stored += produced as u64;
            pending = &pending[consumed..];
            match status {
                TDEFLStatus::Done => break,
                TDEFLStatus::Okay
                    if read > 0 && pending.is_empty() && produced < outbuf.len() =>
                {
                    break;
                }
                TDEFLStatus::Okay => {}
                TDEFLStatus::BadParam | TDEFLStatus::PutBufFailed => {
                    return Err(io::Error::other("deflate"));
                }
            }
        }
        if read == 0 {
            break;
        }
    }
    out.flush()?;
    drop(out);
    let name_length = 2 + name.len() as u64;
    file.seek(SeekFrom::Start(header_at + 1 + name_length + 1))?;
    file.write_all(&stored.to_le_bytes())?;
    file.write_all(&size.to_le_bytes())?;
    file.write_all(&hasher.finalize())?;
    file.seek(SeekFrom::End(0))?;
    Ok(())
}

/// A reader that hashes and counts everything read through it.
struct Hashing<R> {
    inner: R,
    hasher: Sha256,
}

impl<R: Read> Read for Hashing<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.hasher.update(&buf[..read]);
        Ok(read)
    }
}

fn read_u8(input: &mut impl Read) -> Result<u8, ArchiveError> {
    let mut byte = [0_u8; 1];
    input.read_exact(&mut byte)?;
    Ok(byte[0])
}

fn read_u16(input: &mut impl Read) -> Result<u16, ArchiveError> {
    let mut bytes = [0_u8; 2];
    input.read_exact(&mut bytes)?;
    Ok(u16::from_le_bytes(bytes))
}

fn read_u64(input: &mut impl Read) -> Result<u64, ArchiveError> {
    let mut bytes = [0_u8; 8];
    input.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

/// Reads and checks the archive at `source`, extracting the configuration document and the
/// database export into `staging` (an existing private directory; the files are named by this
/// code, never by the archive). Nothing outside `staging` is written.
///
/// # Errors
/// See [`ArchiveError`]; the files written into `staging` are left for the caller to remove.
pub fn read(source: &Path, limits: &Limits, staging: &Path) -> Result<Extracted, ArchiveError> {
    let file = File::open(source)?;
    let length = file.metadata()?.len();
    if length > limits.max_archive_bytes {
        return Err(ArchiveError::TooLarge);
    }
    read_from(BufReader::new(file), length, limits, staging)
}

/// [`read`] over any reader of `length` bytes (the fuzz target reads from memory).
///
/// # Errors
/// See [`read`].
#[allow(clippy::too_many_lines)] // the container is read in one pass, field after field
pub fn read_from(
    input: impl Read,
    length: u64,
    limits: &Limits,
    staging: &Path,
) -> Result<Extracted, ArchiveError> {
    let mut input = Hashing {
        inner: input,
        hasher: Sha256::new(),
    };
    let mut magic = [0_u8; 8];
    let mut got = 0;
    while got < magic.len() {
        let read = input.read(&mut magic[got..])?;
        if read == 0 {
            return Err(ArchiveError::WrongType);
        }
        got += read;
    }
    if &magic != MAGIC {
        return Err(ArchiveError::WrongType);
    }
    let version = read_u16(&mut input)?;
    if version > ARCHIVE_VERSION {
        return Err(ArchiveError::NewerFormat(version));
    }
    if version != ARCHIVE_VERSION {
        return Err(ArchiveError::WrongType);
    }
    let mut consumed: u64 = 10;
    let mut total: u64 = 0;
    let mut entries = Vec::with_capacity(ENTRIES.len());
    let mut manifest = Vec::new();
    let configuration = staging.join(CONFIGURATION_ENTRY);
    let database = staging.join(DATABASE_ENTRY);
    loop {
        match read_u8(&mut input)? {
            TAG_ENTRY => {}
            TAG_END => break,
            _ => return Err(ArchiveError::Corrupt),
        }
        let index = entries.len();
        let expected = *ENTRIES.get(index).ok_or(ArchiveError::EntryNotAllowed)?;
        let name_length = read_u16(&mut input)?;
        if name_length == 0 || name_length > MAX_NAME_BYTES {
            return Err(ArchiveError::EntryNotAllowed);
        }
        let mut name = vec![0_u8; usize::from(name_length)];
        input.read_exact(&mut name)?;
        if name != expected.as_bytes() {
            return Err(ArchiveError::EntryNotAllowed);
        }
        let method = read_u8(&mut input)?;
        let stored = read_u64(&mut input)?;
        let size = read_u64(&mut input)?;
        let mut digest = [0_u8; 32];
        input.read_exact(&mut digest)?;
        consumed += 1 + 2 + u64::from(name_length) + 1 + 8 + 8 + 32;
        if stored > length.saturating_sub(consumed) {
            return Err(ArchiveError::Truncated);
        }
        let limit = match expected {
            MANIFEST_ENTRY => limits.max_manifest_bytes,
            CONFIGURATION_ENTRY => limits.max_configuration_bytes,
            _ => limits.max_total_bytes,
        };
        total = total.saturating_add(size);
        if size > limit || total > limits.max_total_bytes {
            return Err(ArchiveError::TooLarge);
        }
        let actual = match (expected, method) {
            (MANIFEST_ENTRY, METHOD_STORED) => {
                if stored != size {
                    return Err(ArchiveError::Corrupt);
                }
                manifest = vec![0_u8; usize::try_from(size).map_err(|_| ArchiveError::TooLarge)?];
                input.read_exact(&mut manifest)?;
                Sha256::digest(&manifest).to_vec()
            }
            (MANIFEST_ENTRY, _) => return Err(ArchiveError::Corrupt),
            (_, METHOD_STORED | METHOD_DEFLATE) => {
                let target = if expected == CONFIGURATION_ENTRY {
                    &configuration
                } else {
                    &database
                };
                extract(&mut input, method, stored, size, target)?
            }
            _ => return Err(ArchiveError::Corrupt),
        };
        consumed += stored;
        if actual != digest {
            return Err(ArchiveError::Checksum);
        }
        entries.push(Entry {
            name: expected,
            size,
            sha256: hex(&digest),
        });
    }
    let count = read_u16(&mut input)?;
    if entries.len() < ENTRIES.len() {
        return Err(ArchiveError::MissingEntry);
    }
    if usize::from(count) != entries.len() {
        return Err(ArchiveError::Corrupt);
    }
    let computed = input.hasher.clone().finalize();
    let mut digest = [0_u8; 32];
    input.read_exact(&mut digest)?;
    if computed.as_slice() != digest {
        return Err(ArchiveError::Checksum);
    }
    let mut extra = [0_u8; 1];
    if input.read(&mut extra)? != 0 {
        return Err(ArchiveError::Corrupt);
    }
    Ok(Extracted {
        manifest,
        entries,
        configuration,
        database,
    })
}

/// Copies or inflates `stored` bytes of `input` into `target`, refusing any output beyond `size`
/// and any length other than `size`. Returns the SHA-256 of the output.
fn extract(
    input: &mut impl Read,
    method: u8,
    stored: u64,
    size: u64,
    target: &Path,
) -> Result<Vec<u8>, ArchiveError> {
    let mut out = BufWriter::new(crate::backup::owner_only_file(target)?);
    let mut hasher = Sha256::new();
    let mut inbuf = vec![0_u8; BLOCK];
    let mut remaining = stored;
    let mut written: u64 = 0;
    if method == METHOD_STORED {
        if stored != size {
            return Err(ArchiveError::Corrupt);
        }
        while remaining > 0 {
            let take = usize::try_from(remaining.min(BLOCK as u64)).unwrap_or(BLOCK);
            input.read_exact(&mut inbuf[..take])?;
            hasher.update(&inbuf[..take]);
            out.write_all(&inbuf[..take])?;
            remaining -= take as u64;
        }
    } else {
        let mut state = InflateState::new_boxed(DataFormat::Raw);
        let mut outbuf = vec![0_u8; BLOCK];
        let (mut start, mut end) = (0_usize, 0_usize);
        loop {
            if start == end && remaining > 0 {
                let take = usize::try_from(remaining.min(BLOCK as u64)).unwrap_or(BLOCK);
                input.read_exact(&mut inbuf[..take])?;
                remaining -= take as u64;
                (start, end) = (0, take);
            }
            let result = inflate(&mut state, &inbuf[start..end], &mut outbuf, MZFlush::None);
            start += result.bytes_consumed;
            written = written.saturating_add(result.bytes_written as u64);
            if written > size {
                return Err(ArchiveError::TooLarge);
            }
            hasher.update(&outbuf[..result.bytes_written]);
            out.write_all(&outbuf[..result.bytes_written])?;
            let exhausted = start == end && remaining == 0;
            match result.status {
                Ok(MZStatus::StreamEnd) => break,
                Ok(_) if exhausted && result.bytes_written == 0 => {
                    return Err(ArchiveError::Corrupt);
                }
                Ok(_) => {}
                Err(MZError::Buf) if start == end && remaining > 0 => {}
                Err(_) => return Err(ArchiveError::Corrupt),
            }
        }
        // Data after the end of the compressed stream, or less output than declared.
        if start != end || remaining != 0 || written != size {
            return Err(ArchiveError::Corrupt);
        }
    }
    out.flush()?;
    out.into_inner()
        .map_err(|e| ArchiveError::from(e.into_error()))?
        .sync_all()?;
    Ok(hasher.finalize().to_vec())
}
