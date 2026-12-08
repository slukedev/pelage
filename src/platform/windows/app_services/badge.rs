//! The badge as a taskbar overlay icon (`ITaskbarList3::SetOverlayIcon`): an unpackaged desktop
//! app has no tile to badge. The icon is a red disc with the count, drawn at the window's DPI.

use std::cell::RefCell;
use std::ffi::c_void;

use ::windows::Win32::Foundation::{COLORREF, HWND, RECT};
use ::windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS, CreateBitmap,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CENTER,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, FW_BOLD, GdiFlush,
    HBITMAP, HDC, HGDIOBJ, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use ::windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use ::windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use ::windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList};
use ::windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, HICON, ICONINFO, SM_CXSMICON,
};
use ::windows::core::{HSTRING, PCWSTR, w};
use gpui::Window;

use super::{os_error, window_hwnd};
use crate::core::system::SystemError;
use crate::platform::windows::app_services_rules::{badge_font_px, badge_label, badge_pixels};

thread_local! {
    static TASKBAR: RefCell<Option<ITaskbarList3>> = const { RefCell::new(None) };
}

/// Shows `count` over the window's taskbar button, or clears it. On the UI thread, where the
/// window and GPUI's OLE apartment live.
pub(super) fn set(count: Option<u32>, window: &Window) -> Result<(), SystemError> {
    let hwnd = window_hwnd(window)?;
    let taskbar = taskbar()?;
    let Some(count) = count else {
        // SAFETY: `hwnd` is GPUI's live window; no icon and no text clear the overlay.
        return unsafe { taskbar.SetOverlayIcon(hwnd, HICON::default(), PCWSTR::null()) }
            .map_err(|error| os_error("ITaskbarList3.SetOverlayIcon", error.code().0));
    };
    let label = badge_label(count);
    let icon = Icon::draw(hwnd, &label)?;
    // The overlay's accessible text: the count itself, which reads the same in every language.
    let description = HSTRING::from(label.as_str());
    // SAFETY: `hwnd` is live and `icon` stays valid for the call; the taskbar keeps a copy.
    unsafe { taskbar.SetOverlayIcon(hwnd, icon.0, &description) }
        .map_err(|error| os_error("ITaskbarList3.SetOverlayIcon", error.code().0))
}

pub(super) fn taskbar() -> Result<ITaskbarList3, SystemError> {
    TASKBAR.with_borrow_mut(|slot| {
        if let Some(taskbar) = slot {
            return Ok(taskbar.clone());
        }
        // SAFETY: CLSID_TaskbarList is an in-process server; this thread is in GPUI's apartment.
        let taskbar: ITaskbarList3 =
            unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER) }
                .map_err(|error| os_error("CoCreateInstance(TaskbarList)", error.code().0))?;
        // SAFETY: `taskbar` is a live ITaskbarList3; HrInit must run once before other calls.
        unsafe { taskbar.HrInit() }
            .map_err(|error| os_error("ITaskbarList3.HrInit", error.code().0))?;
        *slot = Some(taskbar.clone());
        Ok(taskbar)
    })
}

/// An icon this module made, destroyed on drop.
pub(super) struct Icon(pub(super) HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: the icon came from CreateIconIndirect and is destroyed once.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

/// A GDI object this module made, deleted on drop.
struct GdiObject(HGDIOBJ);

impl Drop for GdiObject {
    fn drop(&mut self) {
        // SAFETY: the object came from a GDI create call, is no longer selected and is deleted
        // once.
        let _ = unsafe { DeleteObject(self.0) };
    }
}

/// A memory DC with one object selected into it; the old one is put back and the DC deleted
/// on drop.
struct MemoryDc {
    dc: HDC,
    previous: Option<HGDIOBJ>,
}

impl Drop for MemoryDc {
    fn drop(&mut self) {
        // SAFETY: `dc` is the DC this module created; putting back the object it came with
        // releases ours before the DC goes.
        unsafe {
            if let Some(previous) = self.previous {
                SelectObject(self.dc, previous);
            }
            let _ = DeleteDC(self.dc);
        }
    }
}

/// A top-down 32 bits per pixel DIB section, `size` square, and its pixels.
fn dib(size: usize) -> Result<(GdiObject, *mut u32), SystemError> {
    dib_sized(size, size)
}

fn dib_sized(width: usize, height: usize) -> Result<(GdiObject, *mut u32), SystemError> {
    let side = |length: usize| {
        i32::try_from(length).map_err(|_| SystemError::Failed("icon size".to_owned()))
    };
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side(width)?,
            biHeight: -side(height)?,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    // SAFETY: `info` describes a valid DIB; the call stores its pixel pointer in `bits`.
    let bitmap = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) }
        .map_err(|error| os_error("CreateDIBSection", error.code().0))?;
    let bitmap = GdiObject(bitmap.into());
    if bits.is_null() {
        return Err(SystemError::Failed(
            "CreateDIBSection gave no pixels".to_owned(),
        ));
    }
    Ok((bitmap, bits.cast()))
}

impl Icon {
    fn draw(hwnd: HWND, label: &str) -> Result<Self, SystemError> {
        // SAFETY: both only read the window's DPI and the system metric for it.
        let size = unsafe {
            let dpi = match GetDpiForWindow(hwnd) {
                0 => 96,
                dpi => dpi,
            };
            GetSystemMetricsForDpi(SM_CXSMICON, dpi)
        };
        let size = usize::try_from(size).unwrap_or(16).clamp(16, 64);
        let ink = text_coverage(size, label)?;
        let pixels = badge_pixels(size, &ink);

        Self::from_pixels(size, size, &pixels)
    }

    /// An icon from `width * height` straight-alpha BGRA words (`0xAARRGGBB`), top row first.
    pub(super) fn from_pixels(
        width: usize,
        height: usize,
        pixels: &[u32],
    ) -> Result<Self, SystemError> {
        if pixels.len() != width * height {
            return Err(SystemError::Failed("icon size".to_owned()));
        }
        let (color, bits) = dib_sized(width, height)?;
        // SAFETY: `bits` points to the DIB's `width * height` pixels, which nothing else
        // touches.
        unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits, pixels.len()) };
        let side = |length: usize| {
            i32::try_from(length).map_err(|_| SystemError::Failed("icon size".to_owned()))
        };
        // A monochrome mask of zeros: the colour bitmap's alpha decides what shows.
        let mask_bits = vec![0u8; width.div_ceil(16) * 2 * height];
        // SAFETY: `mask_bits` holds one word-aligned row of bits per line for `height` lines.
        let mask = unsafe {
            CreateBitmap(
                side(width)?,
                side(height)?,
                1,
                1,
                Some(mask_bits.as_ptr().cast()),
            )
        };
        if mask.is_invalid() {
            return Err(SystemError::Failed("CreateBitmap failed".to_owned()));
        }
        let mask = GdiObject(mask.into());
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: HBITMAP(mask.0.0),
            hbmColor: HBITMAP(color.0.0),
        };
        // SAFETY: `info` names two live bitmaps of the same size; the icon copies them.
        let icon = unsafe { CreateIconIndirect(&info) }
            .map_err(|error| os_error("CreateIconIndirect", error.code().0))?;
        Ok(Self(icon))
    }
}

/// How much of each pixel the label's glyphs cover, `0..=255`, drawn by GDI in white on black.
fn text_coverage(size: usize, label: &str) -> Result<Vec<u8>, SystemError> {
    let (bitmap, bits) = dib(size)?;
    // SAFETY: a memory DC compatible with the screen; deleted by `MemoryDc`.
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return Err(SystemError::Failed("CreateCompatibleDC failed".to_owned()));
    }
    let mut memory = MemoryDc { dc, previous: None };
    // SAFETY: `bitmap` is a live DIB section; `memory` puts the old object back on drop.
    memory.previous = Some(unsafe { SelectObject(dc, bitmap.0) });
    // SAFETY: plain font creation; the face name is a static NUL-terminated string.
    let font = unsafe {
        CreateFontW(
            -badge_font_px(size, label),
            0,
            0,
            0,
            FW_BOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            w!("Segoe UI"),
        )
    };
    if font.is_invalid() {
        return Err(SystemError::Failed("CreateFontW failed".to_owned()));
    }
    let font = GdiObject(font.into());
    let side = i32::try_from(size).map_err(|_| SystemError::Failed("badge size".to_owned()))?;
    let mut text: Vec<u16> = label.encode_utf16().collect();
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: side,
        bottom: side,
    };
    // SAFETY: `dc` is the live memory DC with the DIB selected; `font` outlives its selection,
    // which is undone before it is deleted.
    unsafe {
        let previous_font = SelectObject(dc, font.0);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        SetBkMode(dc, TRANSPARENT);
        DrawTextW(
            dc,
            &mut text,
            &mut rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        let _ = GdiFlush();
        SelectObject(dc, previous_font);
    }
    // SAFETY: `bits` points to the DIB's `size * size` pixels, alive while `bitmap` is and
    // finished drawing after GdiFlush.
    let pixels = unsafe { std::slice::from_raw_parts(bits.cast_const(), size * size) };
    let coverage = pixels
        .iter()
        .map(|pixel| ((pixel >> 8) & 0xFF) as u8)
        .collect();
    drop(memory);
    drop(bitmap);
    Ok(coverage)
}
