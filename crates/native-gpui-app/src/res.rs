//! Compiled Win32 resource files (`.res`), the format `rc.exe` writes and `link.exe` reads.
//!
//! A `.res` is a sequence of entries, each a `RESOURCEHEADER` (data size, header size, type,
//! name, data version, memory flags, language, version, characteristics) followed by the data,
//! every header and data block aligned to 4 bytes. The file starts with an empty entry that
//! marks it as 32-bit.

/// `RT_ICON`.
pub const RT_ICON: u16 = 3;
/// `RT_GROUP_ICON`.
pub const RT_GROUP_ICON: u16 = 14;
/// `RT_VERSION`.
pub const RT_VERSION: u16 = 16;
/// `RT_MANIFEST`.
pub const RT_MANIFEST: u16 = 24;
/// US English, the language the version block declares.
pub const LANGUAGE: u16 = 0x0409;

const MOVEABLE: u16 = 0x0010;
const PURE: u16 = 0x0020;
const DISCARDABLE: u16 = 0x1000;

fn pad4(out: &mut Vec<u8>) {
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

/// Builds a `.res` file entry by entry.
pub struct ResWriter {
    out: Vec<u8>,
}

impl Default for ResWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl ResWriter {
    /// Starts a file with the empty 32-bit marker entry.
    pub fn new() -> Self {
        let mut writer = Self { out: Vec::new() };
        writer.entry(0, 0, 0, 0, &[]);
        writer
    }

    fn entry(&mut self, kind: u16, name: u16, flags: u16, language: u16, data: &[u8]) {
        let out = &mut self.out;
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&32u32.to_le_bytes()); // header size: 8 + type 4 + name 4 + 16
        out.extend_from_slice(&[0xFF, 0xFF]);
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&[0xFF, 0xFF]);
        out.extend_from_slice(&name.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // data version
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&language.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // version
        out.extend_from_slice(&0u32.to_le_bytes()); // characteristics
        out.extend_from_slice(data);
        pad4(out);
    }

    /// Adds an icon group (id 1) and its images as `RT_ICON` 1..=n.
    pub fn icon_group(&mut self, images: &[(u32, Vec<u8>)]) -> &mut Self {
        let mut directory = Vec::new();
        for (index, (size, png)) in images.iter().enumerate() {
            let id = index as u16 + 1;
            self.entry(RT_ICON, id, MOVEABLE | DISCARDABLE, LANGUAGE, png);
            directory.push((*size, png.len(), id));
        }
        let group = crate::ico::group(&directory);
        self.entry(
            RT_GROUP_ICON,
            1,
            MOVEABLE | PURE | DISCARDABLE,
            LANGUAGE,
            &group,
        );
        self
    }

    /// Adds the version resource (id 1).
    pub fn version(&mut self, info: &VersionInfo) -> &mut Self {
        let data = info.to_bytes();
        self.entry(RT_VERSION, 1, MOVEABLE | PURE, LANGUAGE, &data);
        self
    }

    /// Adds the application manifest (id 1, the one a process uses).
    pub fn manifest(&mut self, xml: &str) -> &mut Self {
        self.entry(RT_MANIFEST, 1, MOVEABLE | PURE, LANGUAGE, xml.as_bytes());
        self
    }

    /// The file's bytes.
    pub fn finish(&self) -> Vec<u8> {
        self.out.clone()
    }
}

/// What `VERSIONINFO` says: four-part versions and the `StringFileInfo` values.
#[derive(Clone, Debug)]
pub struct VersionInfo {
    /// `FILEVERSION` and `PRODUCTVERSION`.
    pub version: [u16; 4],
    /// `(key, value)` pairs, written in this order; empty values are skipped.
    pub strings: Vec<(&'static str, String)>,
}

fn utf16z(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// One version block: `wLength`, `wValueLength`, `wType`, the key, padding, the value, padding,
/// then the children, each starting on a 4-byte boundary. `wLength` covers all of it except
/// padding after the last child.
fn block(key: &str, value: &[u8], value_length: u16, text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0u8; 6];
    out[2..4].copy_from_slice(&value_length.to_le_bytes());
    out[4..6].copy_from_slice(&u16::from(text).to_le_bytes());
    out.extend_from_slice(&utf16z(key));
    pad4(&mut out);
    out.extend_from_slice(value);
    for child in children {
        pad4(&mut out);
        out.extend_from_slice(child);
    }
    let length = out.len() as u16;
    out[0..2].copy_from_slice(&length.to_le_bytes());
    out
}

impl VersionInfo {
    /// Encodes `VS_VERSIONINFO`.
    pub fn to_bytes(&self) -> Vec<u8> {
        let [a, b, c, d] = self.version.map(u32::from);
        let mut fixed = Vec::with_capacity(52);
        for value in [
            0xFEEF_04BDu32, // signature
            0x0001_0000,    // structure version
            (a << 16) | b,  // file version MS
            (c << 16) | d,  // file version LS
            (a << 16) | b,  // product version MS
            (c << 16) | d,  // product version LS
            0x3F,           // flags mask
            0,              // flags
            0x0004_0004,    // VOS_NT_WINDOWS32
            0x1,            // VFT_APP
            0,              // subtype
            0,              // date MS
            0,              // date LS
        ] {
            fixed.extend_from_slice(&value.to_le_bytes());
        }
        let strings: Vec<Vec<u8>> = self
            .strings
            .iter()
            .filter(|(_, value)| !value.is_empty())
            .map(|(key, value)| {
                let value_bytes = utf16z(value);
                block(key, &value_bytes, (value_bytes.len() / 2) as u16, true, &[])
            })
            .collect();
        let table = block("040904B0", &[], 0, true, &strings);
        let string_file_info = block("StringFileInfo", &[], 0, true, &[table]);
        let translation = [0x09, 0x04, 0xB0, 0x04]; // 0x0409, code page 1200 (UTF-16)
        let var = block("Translation", &translation, 4, false, &[]);
        let var_file_info = block("VarFileInfo", &[], 0, true, &[var]);
        block(
            "VS_VERSION_INFO",
            &fixed,
            52,
            false,
            &[string_file_info, var_file_info],
        )
    }
}

/// One entry read back from a `.res`.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    /// Numeric type.
    pub kind: u16,
    /// Numeric name.
    pub name: u16,
    /// Memory flags.
    pub flags: u16,
    /// Language id.
    pub language: u16,
    /// The data.
    pub data: &'a [u8],
    /// Offset of the entry's header in the file.
    pub offset: usize,
}

/// Reads back a `.res` with numeric types and names. `None` if any entry is misaligned, out of
/// bounds or uses a string type or name.
pub fn parse(bytes: &[u8]) -> Option<Vec<Entry<'_>>> {
    let word = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let dword =
        |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize);
    let mut entries = Vec::new();
    let mut offset = 0;
    while offset < bytes.len() {
        if offset % 4 != 0 {
            return None;
        }
        let data_size = dword(offset)?;
        let header_size = dword(offset + 4)?;
        if header_size != 32 || word(offset + 8)? != 0xFFFF || word(offset + 12)? != 0xFFFF {
            return None;
        }
        let data_start = offset + header_size;
        entries.push(Entry {
            kind: word(offset + 10)?,
            name: word(offset + 14)?,
            flags: word(offset + 20)?,
            language: word(offset + 22)?,
            data: bytes.get(data_start..data_start.checked_add(data_size)?)?,
            offset,
        });
        offset = (data_start + data_size).div_ceil(4) * 4;
    }
    Some(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<u8> {
        let mut writer = ResWriter::new();
        writer
            .icon_group(&[(16, vec![1, 2, 3]), (256, vec![4; 10])])
            .version(&VersionInfo {
                version: [1, 2, 3, 0],
                strings: vec![
                    ("ProductName", "Notes".into()),
                    ("CompanyName", String::new()),
                ],
            })
            .manifest("<assembly/>");
        writer.finish()
    }

    #[test]
    fn file_starts_with_the_32_bit_marker_entry() {
        let bytes = sample();
        assert_eq!(
            &bytes[..16],
            &[
                0, 0, 0, 0, 0x20, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0
            ]
        );
        assert!(bytes[16..32].iter().all(|b| *b == 0));
    }

    #[test]
    fn entries_parse_back_in_order_with_types_names_and_flags() {
        let bytes = sample();
        let entries = parse(&bytes).unwrap();
        let summary: Vec<(u16, u16, u16)> =
            entries.iter().map(|e| (e.kind, e.name, e.flags)).collect();
        assert_eq!(
            summary,
            [
                (0, 0, 0),
                (RT_ICON, 1, 0x1010),
                (RT_ICON, 2, 0x1010),
                (RT_GROUP_ICON, 1, 0x1030),
                (RT_VERSION, 1, 0x30),
                (RT_MANIFEST, 1, 0x30)
            ]
        );
        assert!(entries[1..].iter().all(|e| e.language == LANGUAGE));
    }

    #[test]
    fn every_entry_is_4_byte_aligned_and_the_file_ends_aligned() {
        let bytes = sample();
        let entries = parse(&bytes).unwrap();
        assert!(entries.iter().all(|e| e.offset % 4 == 0));
        assert_eq!(bytes.len() % 4, 0);
    }

    #[test]
    fn icon_data_and_group_directory_match() {
        let bytes = sample();
        let entries = parse(&bytes).unwrap();
        assert_eq!(entries[1].data, &[1, 2, 3]);
        let group = entries[3].data;
        assert_eq!(u16::from_le_bytes([group[4], group[5]]), 2);
        assert_eq!(group[6], 16);
        assert_eq!(u32::from_le_bytes(group[14..18].try_into().unwrap()), 3);
        assert_eq!(u16::from_le_bytes([group[18], group[19]]), 1);
        assert_eq!(group[20], 0); // 256
        assert_eq!(u16::from_le_bytes([group[32], group[33]]), 2);
    }

    #[test]
    fn manifest_is_stored_as_utf8() {
        let bytes = sample();
        assert_eq!(parse(&bytes).unwrap()[5].data, b"<assembly/>");
    }

    #[test]
    fn version_block_has_the_fixed_info_and_lengths_that_add_up() {
        let data = VersionInfo {
            version: [1, 2, 3, 4],
            strings: vec![("ProductName", "Notes \u{1F680}".into())],
        }
        .to_bytes();
        assert_eq!(u16::from_le_bytes([data[0], data[1]]) as usize, data.len());
        assert_eq!(u16::from_le_bytes([data[2], data[3]]), 52);
        let key = utf16z("VS_VERSION_INFO");
        assert_eq!(&data[6..6 + key.len()], key.as_slice());
        // 6 + 32 bytes of key = 38, padded to 40.
        assert_eq!(
            u32::from_le_bytes(data[40..44].try_into().unwrap()),
            0xFEEF_04BD
        );
        assert_eq!(
            u32::from_le_bytes(data[48..52].try_into().unwrap()),
            0x0001_0002
        );
        assert_eq!(
            u32::from_le_bytes(data[52..56].try_into().unwrap()),
            0x0003_0004
        );
        // The first child (StringFileInfo) starts right after the 52-byte fixed info.
        let child = 92;
        let child_len = u16::from_le_bytes([data[child], data[child + 1]]) as usize;
        let sfi = utf16z("StringFileInfo");
        assert_eq!(&data[child + 6..child + 6 + sfi.len()], sfi.as_slice());
        let next = (child + child_len).div_ceil(4) * 4;
        let vfi = utf16z("VarFileInfo");
        assert_eq!(&data[next + 6..next + 6 + vfi.len()], vfi.as_slice());
        assert_eq!(
            next + u16::from_le_bytes([data[next], data[next + 1]]) as usize,
            data.len()
        );
    }

    #[test]
    fn version_strings_are_utf16_with_a_value_length_in_characters() {
        let data = VersionInfo {
            version: [1, 0, 0, 0],
            strings: vec![("ProductName", "\"Q\" & \u{1F680}".into())],
        }
        .to_bytes();
        let needle = utf16z("\"Q\" & \u{1F680}");
        let at = data
            .windows(needle.len())
            .position(|w| w == needle.as_slice())
            .unwrap();
        assert!(at > 0);
        // The String block header sits before its key; find it by its key.
        let key = utf16z("ProductName");
        let key_at = data
            .windows(key.len())
            .position(|w| w == key.as_slice())
            .unwrap();
        let value_length = u16::from_le_bytes([data[key_at - 4], data[key_at - 3]]);
        assert_eq!(value_length as usize, needle.len() / 2);
    }

    #[test]
    fn empty_strings_are_skipped() {
        let data = VersionInfo {
            version: [1, 0, 0, 0],
            strings: vec![("CompanyName", String::new())],
        }
        .to_bytes();
        let key = utf16z("CompanyName");
        assert!(!data.windows(key.len()).any(|w| w == key.as_slice()));
    }

    #[test]
    fn parse_rejects_a_truncated_file() {
        let bytes = sample();
        assert!(parse(&bytes[..bytes.len() - 8]).is_none());
    }
}
