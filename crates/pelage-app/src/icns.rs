//! Apple icon files (`.icns`) with PNG-encoded entries.
//!
//! The format is a big-endian `icns` header (magic, total length) followed by entries of an
//! OSType, a length that includes its own 8-byte header, and the data.

/// Each entry's OSType and pixel size, smallest first, as `iconutil` names them.
pub const ENTRIES: &[(&[u8; 4], u32)] = &[
    (b"icp4", 16),
    (b"ic11", 32),
    (b"icp5", 32),
    (b"ic12", 64),
    (b"icp6", 64),
    (b"ic07", 128),
    (b"ic13", 256),
    (b"ic08", 256),
    (b"ic14", 512),
    (b"ic09", 512),
    (b"ic10", 1024),
];

/// Writes an `.icns` from `(OSType, PNG bytes)` pairs in the order given.
pub fn write(entries: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let total = 8 + entries.iter().map(|(_, png)| 8 + png.len()).sum::<usize>();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"icns");
    out.extend_from_slice(&(total as u32).to_be_bytes());
    for (kind, png) in entries {
        out.extend_from_slice(*kind);
        out.extend_from_slice(&((8 + png.len()) as u32).to_be_bytes());
        out.extend_from_slice(png);
    }
    out
}

/// Reads back an `.icns`: each entry's OSType and data. `None` if the structure is broken.
pub fn parse(bytes: &[u8]) -> Option<Vec<([u8; 4], &[u8])>> {
    if bytes.get(..4)? != b"icns" {
        return None;
    }
    let total = u32::from_be_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    if total != bytes.len() {
        return None;
    }
    let mut entries = Vec::new();
    let mut offset = 8;
    while offset < total {
        let kind: [u8; 4] = bytes.get(offset..offset + 4)?.try_into().ok()?;
        let length =
            u32::from_be_bytes(bytes.get(offset + 4..offset + 8)?.try_into().ok()?) as usize;
        if length < 8 {
            return None;
        }
        entries.push((kind, bytes.get(offset + 8..offset + length)?));
        offset += length;
    }
    Some(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_holds_the_magic_and_total_length() {
        let bytes = write(&[(b"ic07", vec![1, 2, 3]), (b"ic08", vec![4])]);
        assert_eq!(&bytes[..4], b"icns");
        assert_eq!(
            u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize,
            bytes.len()
        );
        assert_eq!(bytes.len(), 8 + 11 + 9);
    }

    #[test]
    fn entries_round_trip_with_lengths_including_their_header() {
        let bytes = write(&[(b"ic07", vec![1, 2, 3]), (b"ic08", vec![4])]);
        assert_eq!(&bytes[8..12], b"ic07");
        assert_eq!(u32::from_be_bytes(bytes[12..16].try_into().unwrap()), 11);
        let entries = parse(&bytes).unwrap();
        assert_eq!(
            entries,
            vec![(*b"ic07", &[1u8, 2, 3][..]), (*b"ic08", &[4u8][..])]
        );
    }

    #[test]
    fn parse_rejects_a_wrong_total() {
        let mut bytes = write(&[(b"ic07", vec![1])]);
        bytes.push(0);
        assert!(parse(&bytes).is_none());
    }

    #[test]
    fn parse_rejects_an_entry_past_the_end() {
        let mut bytes = write(&[(b"ic07", vec![1])]);
        bytes[15] = 200;
        assert!(parse(&bytes).is_none());
    }

    #[test]
    fn entries_cover_16_to_1024_with_retina_variants() {
        let sizes: Vec<u32> = ENTRIES.iter().map(|(_, size)| *size).collect();
        assert_eq!(sizes, [16, 32, 32, 64, 64, 128, 256, 256, 512, 512, 1024]);
    }
}
