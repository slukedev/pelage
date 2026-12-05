//! Windows icon files (`.ico`) and the icon resources inside `.res`, with PNG-encoded images.

/// Sizes in `app.ico` and the icon group of `app.res`.
pub const SIZES: &[u32] = &[16, 20, 24, 32, 40, 48, 64, 256];

/// The width or height byte of a directory entry: 256 is written as 0.
fn dimension_byte(size: u32) -> u8 {
    if size >= 256 { 0 } else { size as u8 }
}

/// Writes an `.ico`: `ICONDIR`, one 16-byte `ICONDIRENTRY` per image, then the PNG data.
pub fn write(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (size, png) in images {
        out.push(dimension_byte(*size));
        out.push(dimension_byte(*size));
        out.push(0); // colour count
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += png.len();
    }
    for (_, png) in images {
        out.extend_from_slice(png);
    }
    out
}

/// Writes a `GRPICONDIR` for `RT_GROUP_ICON`: as the `.ico` directory, but each 14-byte entry
/// ends with the `RT_ICON` resource id instead of a file offset.
pub fn group(images: &[(u32, usize, u16)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    for (size, length, id) in images {
        out.push(dimension_byte(*size));
        out.push(dimension_byte(*size));
        out.push(0);
        out.push(0);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(*length as u32).to_le_bytes());
        out.extend_from_slice(&id.to_le_bytes());
    }
    out
}

/// One parsed `.ico` directory entry.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    /// Width in pixels (0 read back as 256).
    pub size: u32,
    /// Bits per pixel.
    pub bits: u16,
    /// The image bytes.
    pub data: &'a [u8],
}

/// Reads back an `.ico`. `None` if the header or any entry is out of bounds.
pub fn parse(bytes: &[u8]) -> Option<Vec<Entry<'_>>> {
    let word = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let dword =
        |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize);
    if word(0)? != 0 || word(2)? != 1 {
        return None;
    }
    let count = word(4)? as usize;
    (0..count)
        .map(|i| {
            let at = 6 + 16 * i;
            let width = *bytes.get(at)?;
            let length = dword(at + 8)?;
            let offset = dword(at + 12)?;
            Some(Entry {
                size: if width == 0 { 256 } else { u32::from(width) },
                bits: word(at + 6)?,
                data: bytes.get(offset..offset.checked_add(length)?)?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_says_icon_with_the_image_count() {
        let bytes = write(&[(16, vec![1]), (256, vec![2, 3])]);
        assert_eq!(&bytes[..6], &[0, 0, 1, 0, 2, 0]);
    }

    #[test]
    fn size_256_is_written_as_zero() {
        let bytes = write(&[(256, vec![2, 3])]);
        assert_eq!((bytes[6], bytes[7]), (0, 0));
    }

    #[test]
    fn offsets_point_past_the_directory_in_order() {
        let bytes = write(&[(16, vec![1]), (32, vec![2, 3])]);
        let offset = |i: usize| {
            u32::from_le_bytes(bytes[6 + 16 * i + 12..6 + 16 * i + 16].try_into().unwrap())
        };
        assert_eq!((offset(0), offset(1)), (38, 39));
        assert_eq!(bytes.len(), 41);
    }

    #[test]
    fn entries_round_trip() {
        let bytes = write(&[(16, vec![1]), (256, vec![2, 3])]);
        let entries = parse(&bytes).unwrap();
        assert_eq!(
            entries[0],
            Entry {
                size: 16,
                bits: 32,
                data: &[1]
            }
        );
        assert_eq!(
            entries[1],
            Entry {
                size: 256,
                bits: 32,
                data: &[2, 3]
            }
        );
    }

    #[test]
    fn parse_rejects_an_entry_past_the_end() {
        let mut bytes = write(&[(16, vec![1])]);
        bytes[6 + 8] = 9;
        assert!(parse(&bytes).is_none());
    }

    #[test]
    fn group_entries_are_14_bytes_ending_with_the_id() {
        let bytes = group(&[(16, 100, 1), (256, 5000, 2)]);
        assert_eq!(bytes.len(), 6 + 2 * 14);
        assert_eq!(
            u32::from_le_bytes(bytes[6 + 8..6 + 12].try_into().unwrap()),
            100
        );
        assert_eq!(
            u16::from_le_bytes(bytes[6 + 12..6 + 14].try_into().unwrap()),
            1
        );
        assert_eq!(bytes[6 + 14], 0);
        assert_eq!(
            u16::from_le_bytes(bytes[6 + 26..6 + 28].try_into().unwrap()),
            2
        );
    }
}
