use gpui::{ClipboardEntry, ClipboardItem, Image, ImageFormat};
use objc2::{ClassType, rc::Retained};
use objc2_foundation::{NSData, NSObjectProtocol, NSString};
use objc2_ui_kit::UIPasteboard;

const IMAGE_TYPES: [(ImageFormat, &str); 5] = [
    (ImageFormat::Png, "public.png"),
    (ImageFormat::Jpeg, "public.jpeg"),
    (ImageFormat::Gif, "com.compuserve.gif"),
    (ImageFormat::Tiff, "public.tiff"),
    (ImageFormat::Webp, "org.webmproject.webp"),
];

fn general() -> Retained<UIPasteboard> {
    UIPasteboard::generalPasteboard()
}

/// Whether a paste would find text or an image, without reading the pasteboard: `hasStrings`
/// and `hasImages` never show the paste permission prompt, so this can enable a Paste command.
pub(crate) fn can_paste() -> bool {
    let pasteboard = general();
    // SAFETY: `hasStrings` and `hasImages` have no preconditions.
    unsafe { pasteboard.hasStrings() || pasteboard.hasImages() }
}

/// Reads text, or else the first image in a format GPUI decodes. iOS shows its paste
/// permission prompt for reads it did not see the user ask for, so GPUI only reads on paste.
pub(crate) fn read() -> Option<ClipboardItem> {
    let pasteboard = general();
    // SAFETY: `hasStrings` and `string` have no preconditions; the result is checked to be an
    // NSString before it is read because another app put it there.
    let text = unsafe {
        if pasteboard.hasStrings() {
            pasteboard.string()
        } else {
            None
        }
    };
    if let Some(text) = text.filter(|text| text.isKindOfClass(NSString::class())) {
        return Some(ClipboardItem::new_string(text.to_string()));
    }

    // SAFETY: as above; `dataForPasteboardType` returns NSData or nil.
    if !unsafe { pasteboard.hasImages() } {
        return None;
    }
    IMAGE_TYPES.iter().find_map(|(format, uti)| {
        let data = pasteboard.dataForPasteboardType(&NSString::from_str(uti))?;
        if !data.isKindOfClass(NSData::class()) {
            return None;
        }
        Some(ClipboardItem {
            entries: vec![ClipboardEntry::Image(Image::from_bytes(
                *format,
                data.to_vec(),
            ))],
        })
    })
}

/// Writes the item's text, or else its first image. Metadata has no UIPasteboard equivalent and
/// file paths cannot be shared across the sandbox, so both are dropped.
pub(crate) fn write(item: &ClipboardItem) {
    let pasteboard = general();
    if let Some(text) = item.text() {
        // SAFETY: `setString` takes any NSString.
        unsafe { pasteboard.setString(Some(&NSString::from_str(&text))) };
        return;
    }
    let image = item.entries().iter().find_map(|entry| match entry {
        ClipboardEntry::Image(image) => Some(image),
        _ => None,
    });
    let Some(image) = image else { return };
    let Some((_, uti)) = IMAGE_TYPES
        .iter()
        .find(|(format, _)| *format == image.format)
    else {
        log::warn!("clipboard: {:?} images are not written", image.format);
        return;
    };
    pasteboard
        .setData_forPasteboardType(&NSData::with_bytes(&image.bytes), &NSString::from_str(uti));
}
