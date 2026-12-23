// SPDX-License-Identifier: GPL-3.0-or-later

//! The files of the broadcast from its datagrams (task 369, rows HC-FZ of
//! `docs/protocols/himawaricast.md`).
//!
//! A file is announced by an information datagram, repeated while its content passes, and carried
//! by numbered parts of equal size. The sender adds redundant parts after those that hold the file;
//! their code is not known, so they are ignored: a file is whole as soon as every part that holds
//! it has arrived, and a file with a missing part is reported as incomplete, never delivered.
//!
//! Nothing here reads a clock: the age of an open file is counted in datagrams, so a recording
//! gives the same files at any speed.

use std::collections::{BTreeMap, VecDeque};

use crate::protocol::{
    CONTENT_HEADER_OCTETS, DATAGRAMS_PER_SECOND, LENGTH_AFTER_NAME, MAX_FILE_OCTETS, NAME_OFFSET,
    PART_OCTETS, PATH_AFTER_NAME,
};

/// Longest file name accepted, octets.
pub const MAX_NAME_OCTETS: usize = 128;
/// Longest path kept, octets.
const MAX_PATH_OCTETS: usize = 512;
/// Octets every datagram starts with: a zero, the type, the length and the file identifier.
const PREFIX_OCTETS: usize = 8;
/// Files just closed whose late datagrams (repeated information, redundant parts) are ignored.
const CLOSED_KEPT: usize = 256;

/// One datagram, borrowed from its octets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Datagram<'a> {
    /// Announces a file.
    Information(Information<'a>),
    /// Carries one part of a file.
    Content {
        /// Identifier of the file.
        file: u32,
        /// Number of the part, from 0.
        part: u32,
        /// Its data.
        data: &'a [u8],
    },
    /// Says that a file was sent whole.
    Complete {
        /// Identifier of the file.
        file: u32,
    },
}

/// What an information datagram says of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Information<'a> {
    /// Identifier of the file.
    pub file: u32,
    /// File name, safe to use as one: ASCII letters, digits, `.`, `_` and `-`, no leading dot.
    pub name: &'a str,
    /// Path on the sender's side, as sent; information only.
    pub path: &'a str,
    /// Length of the file, octets.
    pub length: u64,
    /// Parts sent, the redundant ones included.
    pub parts_sent: u32,
    /// Time the sender gives, seconds since 1970.
    pub sent_at: u32,
}

/// Why a datagram is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DatagramError {
    /// Shorter than its fields, or its length field disagrees with its size.
    Length,
    /// A type that is not known.
    UnknownType(u8),
    /// An information datagram whose fields are impossible: the name of the field.
    Information(&'static str),
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let octets = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(octets.try_into().ok()?))
}

fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    let octets = data.get(at..at.checked_add(8)?)?;
    Some(u64::from_le_bytes(octets.try_into().ok()?))
}

/// The octets before the zero that ends the text at `at`, at most `longest` of them.
fn text_at(data: &[u8], at: usize, longest: usize) -> Option<&str> {
    let tail = data.get(at..)?;
    let end = tail.iter().take(longest + 1).position(|&o| o == 0)?;
    std::str::from_utf8(&tail[..end]).ok()
}

fn is_safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

impl<'a> Datagram<'a> {
    /// Reads one datagram [HC-FZ-01 to -03].
    ///
    /// # Errors
    ///
    /// [`DatagramError`] for a datagram that is cut, of an unknown type or with impossible fields.
    pub fn parse(data: &'a [u8]) -> Result<Self, DatagramError> {
        if data.len() < PREFIX_OCTETS || data[0] != 0 {
            return Err(DatagramError::Length);
        }
        let announced = usize::from(u16::from_le_bytes([data[2], data[3]]));
        if announced != data.len() {
            return Err(DatagramError::Length);
        }
        let file = u32_at(data, 4).ok_or(DatagramError::Length)?;
        match data[1] {
            1 => {
                let part = u32_at(data, PREFIX_OCTETS).ok_or(DatagramError::Length)?;
                let data = data
                    .get(CONTENT_HEADER_OCTETS..)
                    .filter(|d| !d.is_empty() && d.len() <= PART_OCTETS)
                    .ok_or(DatagramError::Length)?;
                Ok(Self::Content { file, part, data })
            }
            3 => Self::information(file, data).map(Self::Information),
            255 => Ok(Self::Complete { file }),
            other => Err(DatagramError::UnknownType(other)),
        }
    }

    fn information(file: u32, data: &'a [u8]) -> Result<Information<'a>, DatagramError> {
        let field = |value: Option<u32>| value.ok_or(DatagramError::Length);
        if usize::try_from(field(u32_at(data, 56))?) != Ok(PART_OCTETS) {
            return Err(DatagramError::Information("octets per part"));
        }
        let sent_at = field(u32_at(data, 60))?;
        let parts_sent = field(u32_at(data, 72))?;
        let name = text_at(data, NAME_OFFSET, MAX_NAME_OCTETS)
            .filter(|n| is_safe_name(n))
            .ok_or(DatagramError::Information("name"))?;
        let end = NAME_OFFSET + name.len();
        let length = u64_at(data, end + LENGTH_AFTER_NAME).ok_or(DatagramError::Length)?;
        let path = text_at(data, end + PATH_AFTER_NAME, MAX_PATH_OCTETS)
            .ok_or(DatagramError::Information("path"))?;
        let capacity = u64::from(parts_sent) * PART_OCTETS as u64;
        if length == 0 || length > MAX_FILE_OCTETS as u64 || length > capacity {
            return Err(DatagramError::Information("length"));
        }
        Ok(Information {
            file,
            name,
            path,
            length,
            parts_sent,
            sent_at,
        })
    }
}

/// A file received whole, as sent (still compressed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceivedFile {
    /// Identifier the sender gave it.
    pub file: u32,
    /// Its name.
    pub name: String,
    /// Time the sender gives, seconds since 1970.
    pub sent_at: u32,
    /// Its octets.
    pub data: Vec<u8>,
}

/// A file closed without all its data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncompleteFile {
    /// Identifier the sender gave it.
    pub file: u32,
    /// Its name; `None` when no information datagram arrived.
    pub name: Option<String>,
    /// Parts that hold the file; `None` when its length is not known.
    pub parts_needed: Option<u32>,
    /// Parts of those that arrived (every distinct part when the length is not known).
    pub parts_received: u32,
}

/// What became of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileEvent {
    /// It arrived whole.
    Received(ReceivedFile),
    /// It was closed with data missing.
    Incomplete(IncompleteFile),
}

/// Bounds of a [`FileAssembler`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssemblerConfig {
    /// Most files open at once.
    pub max_open_files: usize,
    /// Most octets buffered by all open files.
    pub max_buffered_octets: usize,
    /// Datagrams after which a file that received none of them is closed.
    pub max_idle_datagrams: u64,
}

impl Default for AssemblerConfig {
    /// 64 files, 64 MiB and two minutes of the broadcast.
    fn default() -> Self {
        Self {
            max_open_files: 64,
            max_buffered_octets: 64 << 20,
            max_idle_datagrams: 120 * DATAGRAMS_PER_SECOND,
        }
    }
}

/// Counters of a [`FileAssembler`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AssemblerCounters {
    /// Datagrams given.
    pub datagrams: u64,
    /// Datagrams refused: cut, of an unknown type, or with impossible fields.
    pub invalid: u64,
    /// Content datagrams kept as part of a file.
    pub parts: u64,
    /// Parts that had already arrived, and datagrams of files already closed.
    pub repeated: u64,
    /// Redundant parts, not used [HC-FZ-05].
    pub redundant: u64,
    /// Files received whole.
    pub files_received: u64,
    /// Files closed with data missing.
    pub files_incomplete: u64,
}

#[derive(Clone, Debug)]
struct Announced {
    name: String,
    length: usize,
    sent_at: u32,
}

#[derive(Clone, Debug, Default)]
struct OpenFile {
    announced: Option<Announced>,
    data: Vec<u8>,
    /// One flag per part of `data`.
    arrived: Vec<bool>,
    last_datagram: u64,
}

impl OpenFile {
    /// Parts that hold the file.
    fn needed(&self) -> Option<usize> {
        self.announced
            .as_ref()
            .map(|a| a.length.div_ceil(PART_OCTETS))
    }

    fn received(&self) -> usize {
        let needed = self.needed().unwrap_or(usize::MAX);
        self.arrived.iter().take(needed).filter(|&&a| a).count()
    }
}

/// Puts the files of the broadcast together from its datagrams, in any order.
#[derive(Clone, Debug)]
pub struct FileAssembler {
    config: AssemblerConfig,
    open: BTreeMap<u32, OpenFile>,
    closed: VecDeque<u32>,
    buffered: usize,
    counters: AssemblerCounters,
}

impl Default for FileAssembler {
    fn default() -> Self {
        Self::new(AssemblerConfig::default())
    }
}

impl FileAssembler {
    /// An assembler with nothing open.
    #[must_use]
    pub fn new(config: AssemblerConfig) -> Self {
        Self {
            config,
            open: BTreeMap::new(),
            closed: VecDeque::with_capacity(CLOSED_KEPT),
            buffered: 0,
            counters: AssemblerCounters::default(),
        }
    }

    /// What happened so far.
    #[must_use]
    pub fn counters(&self) -> AssemblerCounters {
        self.counters
    }

    /// Files open now.
    #[must_use]
    pub fn open_files(&self) -> usize {
        self.open.len()
    }

    /// Takes one datagram; the files it closes are added to `events`.
    ///
    /// # Errors
    ///
    /// [`DatagramError`] when the datagram is refused (also counted).
    pub fn push(&mut self, data: &[u8], events: &mut Vec<FileEvent>) -> Result<(), DatagramError> {
        self.counters.datagrams += 1;
        self.expire(events);
        let datagram = Datagram::parse(data).inspect_err(|_| self.counters.invalid += 1)?;
        let file = match datagram {
            Datagram::Information(i) => i.file,
            Datagram::Content { file, .. } | Datagram::Complete { file } => file,
        };
        if self.closed.contains(&file) {
            self.counters.repeated += 1;
            return Ok(());
        }
        match datagram {
            Datagram::Information(information) => self.information(&information, events),
            Datagram::Content { part, data, .. } => {
                return self.content(file, part, data, events);
            }
            Datagram::Complete { .. } => {
                // The end of a file: what has not arrived by now does not arrive.
                self.close(file, events);
            }
        }
        Ok(())
    }

    /// Closes every open file (end of the reception).
    pub fn finish(&mut self, events: &mut Vec<FileEvent>) {
        while let Some(&file) = self.open.keys().next() {
            self.close(file, events);
        }
    }

    fn information(&mut self, information: &Information<'_>, events: &mut Vec<FileEvent>) {
        let now = self.counters.datagrams;
        self.make_room(information.file, 0, events);
        let open = self.open.entry(information.file).or_default();
        open.last_datagram = now;
        if open.announced.is_none() {
            // Bounded by the parser to MAX_FILE_OCTETS.
            let length = usize::try_from(information.length).unwrap_or(MAX_FILE_OCTETS);
            open.announced = Some(Announced {
                name: information.name.to_owned(),
                length,
                sent_at: information.sent_at,
            });
        }
        self.deliver_when_whole(information.file, events);
    }

    fn content(
        &mut self,
        file: u32,
        part: u32,
        data: &[u8],
        events: &mut Vec<FileEvent>,
    ) -> Result<(), DatagramError> {
        let now = self.counters.datagrams;
        let refuse = |counters: &mut AssemblerCounters| {
            counters.invalid += 1;
            Err(DatagramError::Length)
        };
        let Some(part) = usize::try_from(part)
            .ok()
            .filter(|&p| p < MAX_FILE_OCTETS / PART_OCTETS * 5 / 4)
        else {
            return refuse(&mut self.counters);
        };
        let known = self.open.get(&file);
        let start = part * PART_OCTETS;
        if let Some(length) = known.and_then(|f| f.announced.as_ref()).map(|a| a.length) {
            if start >= length {
                self.counters.redundant += 1;
                if let Some(open) = self.open.get_mut(&file) {
                    open.last_datagram = now;
                }
                return Ok(());
            }
            // Only the part that ends the file may be short.
            if data.len() < PART_OCTETS && start + data.len() < length {
                return refuse(&mut self.counters);
            }
        } else if data.len() < PART_OCTETS {
            return refuse(&mut self.counters);
        }
        let have = known.map_or(0, |f| f.data.len());
        let growth = (start + PART_OCTETS).saturating_sub(have);
        self.make_room(file, growth, events);
        let open = self.open.entry(file).or_default();
        open.last_datagram = now;
        if open.data.len() < start + PART_OCTETS {
            open.data.resize(start + PART_OCTETS, 0);
            open.arrived.resize(part + 1, false);
            self.buffered += growth;
        }
        if open.arrived[part] {
            self.counters.repeated += 1;
            return Ok(());
        }
        open.arrived[part] = true;
        open.data[start..start + data.len()].copy_from_slice(data);
        self.counters.parts += 1;
        self.deliver_when_whole(file, events);
        Ok(())
    }

    fn deliver_when_whole(&mut self, file: u32, events: &mut Vec<FileEvent>) {
        let whole = self
            .open
            .get(&file)
            .is_some_and(|f| f.needed() == Some(f.received()));
        if whole {
            self.close(file, events);
        }
    }

    /// Closes the files that have been idle the longest until `growth` more octets of `file` fit.
    fn make_room(&mut self, file: u32, growth: usize, events: &mut Vec<FileEvent>) {
        loop {
            let files = self.open.len() + usize::from(!self.open.contains_key(&file));
            if files <= self.config.max_open_files
                && self.buffered + growth <= self.config.max_buffered_octets
            {
                return;
            }
            let oldest = self
                .open
                .iter()
                .filter(|(id, _)| **id != file)
                .min_by_key(|(_, f)| f.last_datagram)
                .map(|(&id, _)| id);
            let Some(oldest) = oldest else { return };
            self.close(oldest, events);
        }
    }

    fn expire(&mut self, events: &mut Vec<FileEvent>) {
        let Some(limit) = self
            .counters
            .datagrams
            .checked_sub(self.config.max_idle_datagrams)
        else {
            return;
        };
        while let Some(id) = self
            .open
            .iter()
            .find(|(_, f)| f.last_datagram < limit)
            .map(|(&id, _)| id)
        {
            self.close(id, events);
        }
    }

    fn close(&mut self, file: u32, events: &mut Vec<FileEvent>) {
        let Some(mut open) = self.open.remove(&file) else {
            return;
        };
        self.buffered = self.buffered.saturating_sub(open.data.len());
        if self.closed.len() == CLOSED_KEPT {
            self.closed.pop_front();
        }
        self.closed.push_back(file);
        let (needed, received) = (open.needed(), open.received());
        let count = |parts: usize| u32::try_from(parts).unwrap_or(u32::MAX);
        match open.announced {
            Some(announced) if needed == Some(received) => {
                open.data.truncate(announced.length);
                self.counters.files_received += 1;
                events.push(FileEvent::Received(ReceivedFile {
                    file,
                    name: announced.name,
                    sent_at: announced.sent_at,
                    data: open.data,
                }));
            }
            announced => {
                self.counters.files_incomplete += 1;
                events.push(FileEvent::Incomplete(IncompleteFile {
                    file,
                    name: announced.map(|a| a.name),
                    parts_needed: needed.map(count),
                    parts_received: count(received),
                }));
            }
        }
    }
}
