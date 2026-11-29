//! File dialogs, links and the colour picker through xdg-desktop-portal, on the background
//! executor and parented to the window where the display server allows it.
//!
//! On X11 the portal gets the window's XID. On Wayland it would need an xdg-foreign handle,
//! which GPUI does not expose, so dialogs there open unparented (still modal to the portal).

use std::path::PathBuf;

use ashpd::WindowIdentifier;
use ashpd::desktop::Color;
use ashpd::desktop::file_chooser::{FileFilter as PortalFilter, SelectedFiles};
use ashpd::desktop::open_uri::OpenFileRequest;
use gpui::{App, Hsla, Task, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub use crate::core::dialogs::{
    DialogError, FileFilter, OPENABLE_SCHEMES, OpenOptions, SaveOptions, openable_scheme,
};

fn parent(window: &Window) -> Option<u64> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Xlib(xlib) => Some(xlib.window as u64),
        RawWindowHandle::Xcb(xcb) => Some(u64::from(xcb.window.get())),
        _ => None,
    }
}

fn identifier(xid: Option<u64>) -> Option<WindowIdentifier> {
    xid.and_then(|xid| std::os::raw::c_ulong::try_from(xid).ok())
        .map(WindowIdentifier::from_xid)
}

fn portal_error(error: ashpd::Error) -> DialogError {
    match error {
        ashpd::Error::PortalNotFound(_) => DialogError::Unavailable(
            "xdg-desktop-portal with a FileChooser backend (xdg-desktop-portal-gnome, -kde or -gtk)"
                .into(),
        ),
        other => DialogError::Failed(other.to_string()),
    }
}

fn filters(filters: &[FileFilter]) -> Vec<PortalFilter> {
    filters
        .iter()
        .filter(|f| !f.name.is_empty())
        .map(|f| {
            let filter = f
                .patterns
                .iter()
                .fold(PortalFilter::new(&f.name), |filter, p| filter.glob(p));
            f.mime_types
                .iter()
                .fold(filter, |filter, m| filter.mimetype(m))
        })
        .collect()
}

/// Local paths from the portal's `file://` URIs; anything else is dropped.
fn paths(files: &SelectedFiles) -> Vec<PathBuf> {
    files
        .uris()
        .iter()
        .filter_map(|uri| url::Url::parse(uri.as_str()).ok())
        .filter(|uri| uri.scheme() == "file")
        .filter_map(|uri| uri.to_file_path().ok())
        .collect()
}

/// The chosen files, or none when the user cancels.
pub fn open_files(
    window: &Window,
    cx: &App,
    options: OpenOptions,
) -> Task<Result<Vec<PathBuf>, DialogError>> {
    let xid = parent(window);
    cx.background_executor().spawn(async move {
        let mut request = SelectedFiles::open_file()
            .identifier(identifier(xid))
            .modal(true)
            .title(options.title.as_deref())
            .accept_label(options.accept_label.as_deref())
            .multiple(options.multiple)
            .directory(options.directories)
            .filters(filters(&options.filters));
        if let Some(folder) = &options.folder {
            request = request.current_folder(folder).map_err(portal_error)?;
        }
        let response = request.send().await.map_err(portal_error)?;
        match response.response() {
            Ok(files) => Ok(paths(&files)),
            Err(ashpd::Error::Response(_)) => Ok(Vec::new()),
            Err(error) => Err(portal_error(error)),
        }
    })
}

/// The path to save to, or `None` when the user cancels.
pub fn save_file(
    window: &Window,
    cx: &App,
    options: SaveOptions,
) -> Task<Result<Option<PathBuf>, DialogError>> {
    let xid = parent(window);
    cx.background_executor().spawn(async move {
        let mut request = SelectedFiles::save_file()
            .identifier(identifier(xid))
            .modal(true)
            .title(options.title.as_deref())
            .accept_label(options.accept_label.as_deref())
            .current_name(options.name.as_deref())
            .filters(filters(&options.filters));
        if let Some(folder) = &options.folder {
            request = request.current_folder(folder).map_err(portal_error)?;
        }
        let response = request.send().await.map_err(portal_error)?;
        match response.response() {
            Ok(files) => Ok(paths(&files).into_iter().next()),
            Err(ashpd::Error::Response(_)) => Ok(None),
            Err(error) => Err(portal_error(error)),
        }
    })
}

/// Opens an `http`, `https` or `mailto` link in the user's handler for it.
pub fn open_url(window: &Window, cx: &App, url: &str) -> Task<Result<(), DialogError>> {
    open_url_allowing(window, cx, url, &OPENABLE_SCHEMES)
}

/// As [`open_url`], with the app's own list of schemes it may open.
pub fn open_url_allowing(
    window: &Window,
    cx: &App,
    url: &str,
    schemes: &[&str],
) -> Task<Result<(), DialogError>> {
    let xid = parent(window);
    let checked = openable_scheme(url, schemes)
        .ok_or_else(|| DialogError::Refused(format!("{url:?} is not a link the app may open")))
        .and_then(|_| {
            ashpd::Uri::parse(url.trim()).map_err(|e| DialogError::Refused(e.to_string()))
        });
    cx.background_executor().spawn(async move {
        let uri = checked?;
        OpenFileRequest::default()
            .identifier(identifier(xid))
            .ask(false)
            .send_uri(&uri)
            .await
            .map_err(portal_error)?;
        Ok(())
    })
}

/// A colour the user picks from anywhere on screen, through the Screenshot portal; `None` when
/// they cancel.
pub fn pick_color(window: &Window, cx: &App) -> Task<Result<Option<Hsla>, DialogError>> {
    let xid = parent(window);
    cx.background_executor().spawn(async move {
        let request = Color::pick()
            .identifier(identifier(xid))
            .send()
            .await
            .map_err(portal_error)?;
        match request.response() {
            Ok(color) => Ok(picked(color.red(), color.green(), color.blue())),
            Err(ashpd::Error::Response(_)) => Ok(None),
            Err(error) => Err(portal_error(error)),
        }
    })
}

/// A portal colour, clamped into sRGB's unit cube; a non-finite channel is no colour.
pub(crate) fn picked(r: f64, g: f64, b: f64) -> Option<Hsla> {
    let channel = |v: f64| v.is_finite().then(|| v.clamp(0., 1.) as f32);
    Some(
        gpui::Rgba {
            r: channel(r)?,
            g: channel(g)?,
            b: channel(b)?,
            a: 1.,
        }
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_colour_is_clamped_and_nan_is_none() {
        let white = picked(1.2, 1., 1.).unwrap().to_rgb();
        assert_eq!((white.r, white.g, white.b), (1., 1., 1.));
        assert!(picked(f64::NAN, 0., 0.).is_none());
    }

    #[test]
    fn unnamed_filters_are_dropped() {
        let kept = filters(&[
            FileFilter::new("Images")
                .pattern("*.png")
                .mime_type("image/jpeg"),
            FileFilter::new("").pattern("*"),
        ]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].pattern_filters(), ["*.png"]);
        assert_eq!(kept[0].mimetype_filters(), ["image/jpeg"]);
    }
}
