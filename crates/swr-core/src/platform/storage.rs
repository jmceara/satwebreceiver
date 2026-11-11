// SPDX-License-Identifier: GPL-3.0-or-later

//! Storage class of the data directory, on Linux: the mount that holds the directory
//! (`/proc/self/mountinfo`), its block device (`/sys/dev/block/<major>:<minor>`) and the bus that
//! device hangs from.

use std::path::{Component, Path, PathBuf};

use super::sources::PlatformSources;

/// Kind of storage that holds the data directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageClass {
    /// SD card or eMMC (MMC bus).
    SdCard,
    /// A drive on the USB bus (flash drive, USB disk, USB card reader).
    Usb,
    /// Solid-state drive: `NVMe`, or a non-rotational disk on another bus.
    Ssd,
    /// Rotational disk.
    Hdd,
    /// Not determined (network or virtual file systems, device mapper, Windows, unreadable
    /// sources).
    Unknown,
}

impl StorageClass {
    /// Stable name used in the API: `sd_card`, `usb`, `ssd`, `hdd`, `unknown`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::SdCard => "sd_card",
            Self::Usb => "usb",
            Self::Ssd => "ssd",
            Self::Hdd => "hdd",
            Self::Unknown => "unknown",
        }
    }
}

/// One line of `/proc/self/mountinfo`: the device numbers and the mount point.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Mount {
    pub device: String,
    pub mount_point: PathBuf,
}

/// Parses `/proc/self/mountinfo`. Lines that do not have the documented shape are skipped.
pub(crate) fn parse_mountinfo(text: &str) -> Vec<Mount> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split(' ');
            let device = fields.nth(2)?;
            let mount_point = fields.nth(1)?;
            let (major, minor) = device.split_once(':')?;
            if major.parse::<u32>().is_err() || minor.parse::<u32>().is_err() {
                return None;
            }
            Some(Mount {
                device: device.to_owned(),
                mount_point: PathBuf::from(unescape(mount_point)),
            })
        })
        .collect()
}

/// Undoes the octal escapes of `mountinfo` (`\040` is a space).
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(index) = rest.find('\\') {
        out.push_str(&rest[..index]);
        let code = rest.get(index + 1..index + 4);
        if let Some(byte) = code.and_then(|c| u8::from_str_radix(c, 8).ok()) {
            out.push(char::from(byte));
            rest = &rest[index + 4..];
        } else {
            out.push('\\');
            rest = &rest[index + 1..];
        }
    }
    out.push_str(rest);
    out
}

/// The mount that holds `path`: the longest mount point that is a prefix of it, component by
/// component. The last of equal mount points wins (it hides the earlier ones).
pub(crate) fn mount_of<'a>(mounts: &'a [Mount], path: &Path) -> Option<&'a Mount> {
    mounts
        .iter()
        .filter(|mount| path.starts_with(&mount.mount_point))
        .max_by_key(|mount| mount.mount_point.components().count())
}

/// Class of the block device whose `/sys/dev/block` link resolves to `device_path`.
pub(crate) fn classify(sources: &dyn PlatformSources, device_path: &Path) -> StorageClass {
    let text = device_path.to_string_lossy();
    if text.contains("/virtual/") {
        return StorageClass::Unknown;
    }
    if text.contains("/usb") {
        return StorageClass::Usb;
    }
    if text.contains("/mmc_host/") || has_component(device_path, "mmcblk") {
        return StorageClass::SdCard;
    }
    if text.contains("/nvme") {
        return StorageClass::Ssd;
    }
    // A partition has no `queue` directory of its own: its parent, the disk, has it.
    let rotational = [
        device_path.join("queue/rotational"),
        parent_queue(device_path),
    ]
    .into_iter()
    .find_map(|path| sources.read_text(&path));
    match rotational.as_deref().map(str::trim) {
        Some("0") => StorageClass::Ssd,
        Some("1") => StorageClass::Hdd,
        _ => StorageClass::Unknown,
    }
}

fn parent_queue(device_path: &Path) -> PathBuf {
    device_path
        .parent()
        .map_or_else(PathBuf::new, |parent| parent.join("queue/rotational"))
}

fn has_component(path: &Path, prefix: &str) -> bool {
    path.components().any(|component| match component {
        Component::Normal(name) => name.to_string_lossy().starts_with(prefix),
        _ => false,
    })
}

/// Storage class of the directory `data_dir` (Linux only; the caller decides).
pub(crate) fn detect(sources: &dyn PlatformSources, data_dir: &Path) -> StorageClass {
    let Some(directory) = sources.canonical(data_dir) else {
        return StorageClass::Unknown;
    };
    let Some(text) = sources.read_text(Path::new("/proc/self/mountinfo")) else {
        return StorageClass::Unknown;
    };
    let mounts = parse_mountinfo(&text);
    let Some(mount) = mount_of(&mounts, &directory) else {
        return StorageClass::Unknown;
    };
    if mount.device.starts_with("0:") {
        // Major 0: no block device (tmpfs, overlay, network file systems, btrfs subvolumes).
        return StorageClass::Unknown;
    }
    let link = PathBuf::from(format!("/sys/dev/block/{}", mount.device));
    sources
        .canonical(&link)
        .map_or(StorageClass::Unknown, |device| classify(sources, &device))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUNTINFO: &str = "\
22 1 179:2 / / rw,noatime shared:1 - ext4 /dev/mmcblk0p2 rw\n\
25 22 0:22 / /proc rw,nosuid shared:12 - proc proc rw\n\
40 22 8:1 / /mnt/usb\\040disk rw,relatime shared:30 - ext4 /dev/sda1 rw\n\
41 40 8:17 / /mnt/usb\\040disk/inner rw shared:31 - ext4 /dev/sdb1 rw\n\
garbage line\n";

    #[test]
    fn mountinfo_lines_are_parsed_and_unescaped() {
        let mounts = parse_mountinfo(MOUNTINFO);
        assert_eq!(mounts.len(), 4);
        assert_eq!(mounts[0].device, "179:2");
        assert_eq!(mounts[2].mount_point, PathBuf::from("/mnt/usb disk"));
    }

    #[test]
    fn the_longest_mount_point_holds_the_path() {
        let mounts = parse_mountinfo(MOUNTINFO);
        let of = |p: &str| mount_of(&mounts, Path::new(p)).map(|m| m.device.as_str());
        assert_eq!(of("/home/pi/data"), Some("179:2"));
        assert_eq!(of("/mnt/usb disk/swr"), Some("8:1"));
        assert_eq!(of("/mnt/usb disk/inner/swr"), Some("8:17"));
        // A shared prefix of text is not a shared prefix of components.
        assert_eq!(of("/mnt/usb diskette"), Some("179:2"));
    }

    #[test]
    fn unescape_keeps_a_lone_backslash() {
        assert_eq!(unescape(r"a\040b"), "a b");
        assert_eq!(unescape(r"a\b"), r"a\b");
        assert_eq!(unescape(r"end\"), r"end\");
    }

    #[test]
    fn names_are_stable() {
        assert_eq!(StorageClass::SdCard.name(), "sd_card");
        assert_eq!(StorageClass::Unknown.name(), "unknown");
    }
}
