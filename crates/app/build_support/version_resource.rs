// SPDX-License-Identifier: GPL-3.0-or-later

//! The Windows version resource (`VS_VERSIONINFO`) as a compiled `.res` file, which the MSVC linker
//! accepts directly. Written here so that no resource compiler or extra dependency is needed. The
//! layout is the documented one: a list of resource headers, each followed by its data, where every
//! version block is `length, value length, type, key, value, children`, aligned to 32 bits.

/// The identity written into the resource.
pub struct VersionInfo {
    /// `major.minor.patch.build`; each part is limited to 16 bits by the format.
    pub numbers: [u16; 4],
    /// The product version shown to the user, for example `0.1.0.42 (abc1234)`.
    pub text: String,
}

/// Version parts from `major.minor.patch` and the build number; parts that do not fit 16 bits are
/// written as 65535.
pub fn numbers(semver: &str, build: u64) -> [u16; 4] {
    let mut parts = semver
        .split(['.', '-', '+'])
        .map(|part| part.parse::<u64>().unwrap_or(0));
    let mut next = || parts.next().unwrap_or(0);
    let clamp = |value: u64| u16::try_from(value).unwrap_or(u16::MAX);
    [clamp(next()), clamp(next()), clamp(next()), clamp(build)]
}

/// The whole `.res` file for one version resource.
pub fn res_file(info: &VersionInfo) -> Vec<u8> {
    let data = version_block(info);
    // Every .res file starts with an empty entry.
    let mut out = header(0, 0, 0, 0);
    out.extend(header(data.len(), 16, 1, 0x0409));
    out.extend(data);
    pad(&mut out);
    out
}

/// `RESOURCEHEADER` with numeric type and name.
fn header(data_len: usize, kind: u16, name: u16, language: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(32);
    out.extend(u32::try_from(data_len).unwrap_or(u32::MAX).to_le_bytes());
    out.extend(32_u32.to_le_bytes());
    for word in [0xFFFF, kind, 0xFFFF, name] {
        out.extend(u16::to_le_bytes(word));
    }
    out.extend(0_u32.to_le_bytes()); // data version
    let flags: u16 = if kind == 0 { 0 } else { 0x0030 };
    out.extend(flags.to_le_bytes());
    out.extend(language.to_le_bytes());
    out.extend(0_u32.to_le_bytes()); // version
    out.extend(0_u32.to_le_bytes()); // characteristics
    out
}

fn pad(out: &mut Vec<u8>) {
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// One version block. `value_len` is in bytes for binary values and in UTF-16 units for text.
fn block(key: &str, text: bool, value: &[u8], value_len: usize, children: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0; 6];
    out.extend(utf16(key));
    pad(&mut out);
    out.extend_from_slice(value);
    for child in children {
        pad(&mut out);
        out.extend_from_slice(child);
    }
    let fields = [out.len(), value_len, usize::from(text)];
    for (index, field) in fields.into_iter().enumerate() {
        let bytes = u16::try_from(field).unwrap_or(u16::MAX).to_le_bytes();
        out[index * 2..index * 2 + 2].copy_from_slice(&bytes);
    }
    out
}

fn string(key: &str, value: &str) -> Vec<u8> {
    let bytes = utf16(value);
    block(key, true, &bytes, bytes.len() / 2, &[])
}

fn version_block(info: &VersionInfo) -> Vec<u8> {
    let [major, minor, patch, build] = info.numbers.map(u32::from);
    let high = (major << 16) | minor;
    let low = (patch << 16) | build;
    let fixed: Vec<u8> = [
        0xFEEF_04BD_u32, // signature
        0x0001_0000,     // structure version
        high,            // file version
        low,
        high, // product version
        low,
        0x3F,        // flags mask
        0,           // flags
        0x0004_0004, // Windows NT, 32-bit API
        1,           // application
        0,
        0,
        0,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let strings = [
        string("FileDescription", "SatWebReceiver"),
        string("ProductName", "SatWebReceiver"),
        string("FileVersion", &info.text),
        string("ProductVersion", &info.text),
        string("InternalName", "satwebreceiver"),
        string("OriginalFilename", "satwebreceiver.exe"),
        string(
            "LegalCopyright",
            "SatWebReceiver contributors; GPL-3.0-or-later",
        ),
    ];
    // Language US English, code page Unicode.
    let table = block("040904b0", true, &[], 0, &strings);
    let string_info = block("StringFileInfo", true, &[], 0, &[table]);
    let translation = [0x09, 0x04, 0xB0, 0x04];
    let var = block("Translation", false, &translation, translation.len(), &[]);
    let var_info = block("VarFileInfo", true, &[], 0, &[var]);
    block(
        "VS_VERSION_INFO",
        false,
        &fixed,
        fixed.len(),
        &[string_info, var_info],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(data: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([data[at], data[at + 1]])
    }

    #[test]
    fn numbers_follow_the_version_and_the_build() {
        assert_eq!(numbers("0.1.0", 1450), [0, 1, 0, 1450]);
        assert_eq!(numbers("2.3.4-rc.1", 70_000), [2, 3, 4, u16::MAX]);
    }

    #[test]
    fn res_file_holds_an_aligned_version_resource() {
        let res = res_file(&VersionInfo {
            numbers: [0, 1, 0, 7],
            text: "0.1.0.7 (abc1234)".into(),
        });
        // Empty entry, then the version entry of type 16 and name 1.
        assert_eq!(&res[0..8], &[0, 0, 0, 0, 32, 0, 0, 0]);
        assert_eq!(word(&res, 32 + 10), 16);
        assert_eq!(word(&res, 32 + 14), 1);
        assert_eq!(res.len() % 4, 0);
        let data = &res[64..];
        let declared = u32::from_le_bytes([res[32], res[33], res[34], res[35]]) as usize;
        assert_eq!(usize::from(word(data, 0)), declared);
        assert_eq!(word(data, 2), 52);
        // The fixed information follows the key, aligned: 6 + 32 bytes, rounded up to 40.
        assert_eq!(data[40..44], 0xFEEF_04BD_u32.to_le_bytes());
        assert_eq!(data[48..52], 0x0000_0001_u32.to_le_bytes()); // major 0, minor 1
        assert_eq!(data[52..56], 7_u32.to_le_bytes()); // patch 0, build 7
    }
}
