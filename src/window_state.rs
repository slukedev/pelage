//! A window's frame kept between launches: its size, position, the display it was on, and
//! whether it was maximized or full screen.
//!
//! ```no_run
//! # use gpui::{App, AppContext, Window, WindowOptions};
//! # struct Main;
//! # impl gpui::Render for Main {
//! #     fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement { gpui::div() }
//! # }
//! # fn open(cx: &mut App) {
//! let options = pelage::window_state::restore("main", WindowOptions::default(), cx);
//! cx.open_window(options, |window, cx| {
//!     cx.new(|cx| {
//!         pelage::window_state::remember("main", window, cx).detach();
//!         Main
//!     })
//! })
//! .ok();
//! # }
//! ```
//!
//! Each frame is a few lines in the app's config folder (`window-state/<id>`). Saving runs on
//! the background executor. [`restore`] reads its file at once so the window opens where it was:
//! call it at launch, as [`app_dirs`](crate::system::app_dirs) is. A frame is clamped to the
//! displays there are now: a display that is gone puts the window on the main one, and a window
//! larger than its display shrinks to fit. Wayland places windows itself, so there only the size
//! and the maximized and full screen states come back. iOS and Android own their windows' frames:
//! [`restore`] leaves the options as they are and [`save`] is unsupported.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, Bounds, Context, Pixels, Subscription, Task, Window, WindowBounds, WindowOptions, point,
    px, size,
};

use crate::core::system::SystemError;

/// How long a window rests after moving or resizing before its frame is written.
const SETTLE: Duration = Duration::from_millis(500);
const ID_MAX_BYTES: usize = 64;
/// A window never comes back smaller than this.
const MIN_SIDE: f32 = 100.;

/// How a window was shown.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum WindowShow {
    Windowed,
    Maximized,
    Fullscreen,
}

/// A saved frame. `bounds` is the windowed frame, kept while maximized or full screen so the
/// window returns to it.
#[derive(Clone, PartialEq, Debug)]
pub struct WindowFrame {
    pub show: WindowShow,
    pub bounds: Bounds<Pixels>,
    /// The display's id from the OS, when it has one.
    pub display: Option<String>,
}

/// A display a frame can land on: its id from the OS and the area windows may use.
#[derive(Clone, PartialEq, Debug)]
pub struct DisplayArea {
    pub uuid: Option<String>,
    pub visible: Bounds<Pixels>,
}

impl WindowFrame {
    /// The window's frame now.
    pub fn of(window: &Window, cx: &App) -> Self {
        let (show, bounds) = match window.window_bounds() {
            WindowBounds::Windowed(bounds) => (WindowShow::Windowed, bounds),
            WindowBounds::Maximized(bounds) => (WindowShow::Maximized, bounds),
            WindowBounds::Fullscreen(bounds) => (WindowShow::Fullscreen, bounds),
        };
        Self {
            show,
            bounds,
            display: window
                .display(cx)
                .and_then(|display| display.uuid().ok())
                .map(|uuid| uuid.to_string()),
        }
    }

    /// The frame as a few lines of text.
    pub fn encode(&self) -> String {
        let show = match self.show {
            WindowShow::Windowed => "windowed",
            WindowShow::Maximized => "maximized",
            WindowShow::Fullscreen => "fullscreen",
        };
        let b = self.bounds;
        let mut out = format!(
            "pelage-window 1\nshow {show}\nbounds {} {} {} {}\n",
            f32::from(b.origin.x),
            f32::from(b.origin.y),
            f32::from(b.size.width),
            f32::from(b.size.height)
        );
        if let Some(display) = &self.display {
            out.push_str(&format!("display {display}\n"));
        }
        out
    }

    /// Reads [`encode`](Self::encode)'s text; anything malformed is `None`.
    pub fn decode(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        if lines.next()? != "pelage-window 1" {
            return None;
        }
        let (mut show, mut bounds, mut display) = (None, None, None);
        for line in lines {
            let (key, value) = line.split_once(' ')?;
            match key {
                "show" => {
                    show = Some(match value {
                        "windowed" => WindowShow::Windowed,
                        "maximized" => WindowShow::Maximized,
                        "fullscreen" => WindowShow::Fullscreen,
                        _ => return None,
                    });
                }
                "bounds" => {
                    let numbers: Vec<f32> = value
                        .split(' ')
                        .map(str::parse)
                        .collect::<Result<_, _>>()
                        .ok()?;
                    let [x, y, w, h] = numbers[..] else {
                        return None;
                    };
                    if !numbers.iter().all(|n| n.is_finite()) || w <= 0. || h <= 0. {
                        return None;
                    }
                    bounds = Some(Bounds::new(point(px(x), px(y)), size(px(w), px(h))));
                }
                "display" if !value.is_empty() && value.len() <= 64 => {
                    display = Some(value.to_owned());
                }
                _ => {}
            }
        }
        Some(Self {
            show: show?,
            bounds: bounds?,
            display,
        })
    }

    /// The frame moved onto the displays there are now: its own display when it is still there,
    /// else the one it overlaps most, else the first (the main one). The windowed frame shrinks
    /// to fit the display's visible area and moves inside it. Answers the frame and the index of
    /// its display; `None` with no displays.
    pub fn clamped(&self, displays: &[DisplayArea]) -> Option<(Self, usize)> {
        let index = self
            .display
            .as_ref()
            .and_then(|uuid| displays.iter().position(|d| d.uuid.as_ref() == Some(uuid)))
            .or_else(|| {
                displays
                    .iter()
                    .enumerate()
                    .map(|(i, d)| (i, overlap(d.visible, self.bounds)))
                    .filter(|(_, area)| *area > 0.)
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i)
            })
            .or_else(|| (!displays.is_empty()).then_some(0))?;
        let area = &displays[index];
        let visible = area.visible;
        let fit = |want: Pixels, room: Pixels| {
            px(f32::from(want)
                .min(f32::from(room))
                .max(MIN_SIDE.min(f32::from(room))))
        };
        let width = fit(self.bounds.size.width, visible.size.width);
        let height = fit(self.bounds.size.height, visible.size.height);
        let place = |at: Pixels, start: Pixels, room: Pixels, side: Pixels| {
            let last = f32::from(start) + f32::from(room) - f32::from(side);
            px(f32::from(at).clamp(f32::from(start), last.max(f32::from(start))))
        };
        let origin = point(
            place(
                self.bounds.origin.x,
                visible.origin.x,
                visible.size.width,
                width,
            ),
            place(
                self.bounds.origin.y,
                visible.origin.y,
                visible.size.height,
                height,
            ),
        );
        Some((
            Self {
                show: self.show,
                bounds: Bounds::new(origin, size(width, height)),
                display: area.uuid.clone(),
            },
            index,
        ))
    }

    fn window_bounds(&self) -> WindowBounds {
        match self.show {
            WindowShow::Windowed => WindowBounds::Windowed(self.bounds),
            WindowShow::Maximized => WindowBounds::Maximized(self.bounds),
            WindowShow::Fullscreen => WindowBounds::Fullscreen(self.bounds),
        }
    }
}

fn overlap(a: Bounds<Pixels>, b: Bounds<Pixels>) -> f32 {
    let i = a.intersect(&b);
    f32::from(i.size.width).max(0.) * f32::from(i.size.height).max(0.)
}

fn check_id(id: &str) -> Result<(), SystemError> {
    let ok = !id.is_empty()
        && id.len() <= ID_MAX_BYTES
        && !id.starts_with('.')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    if ok {
        Ok(())
    } else {
        Err(SystemError::InvalidInput(
            "a window id is 1 to 64 ASCII letters, digits, '-', '_' or '.'",
        ))
    }
}

fn path(id: &str) -> Result<PathBuf, SystemError> {
    check_id(id)?;
    if cfg!(any(target_os = "ios", target_os = "android")) {
        return Err(SystemError::Unsupported);
    }
    Ok(crate::system::app_dirs()?
        .config
        .join("window-state")
        .join(id))
}

/// `options` with the window's saved frame, clamped to the displays there are now. Unchanged
/// when nothing is saved under `id`, the file cannot be read, or on iOS and Android.
pub fn restore(id: &str, mut options: WindowOptions, cx: &App) -> WindowOptions {
    let Ok(path) = path(id) else {
        return options;
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                log::warn!("pelage: the {id} window's frame is unreadable: {error}");
            }
            return options;
        }
    };
    let Some(frame) = WindowFrame::decode(&text) else {
        log::warn!("pelage: the {id} window's saved frame is malformed; ignoring it");
        return options;
    };
    let displays = cx.displays();
    let areas: Vec<DisplayArea> = displays
        .iter()
        .map(|display| DisplayArea {
            uuid: display.uuid().ok().map(|uuid| uuid.to_string()),
            visible: display.visible_bounds(),
        })
        .collect();
    if let Some((frame, index)) = frame.clamped(&areas) {
        options.window_bounds = Some(frame.window_bounds());
        options.display_id = Some(displays[index].id());
    }
    options
}

/// Writes the window's frame now, on the background executor.
pub fn save(id: &str, window: &Window, cx: &App) -> Task<Result<(), SystemError>> {
    let path = match path(id) {
        Ok(path) => path,
        Err(error) => return Task::ready(Err(error)),
    };
    let text = WindowFrame::of(window, cx).encode();
    cx.background_executor()
        .spawn(async move { write(&path, &text) })
}

fn write(path: &std::path::Path, text: &str) -> Result<(), SystemError> {
    let failed = |error: std::io::Error| SystemError::Failed(error.to_string());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    // Written beside and renamed over, so a crash mid-write leaves the last frame whole.
    let staged = path.with_extension("new");
    std::fs::write(&staged, text).map_err(failed)?;
    std::fs::rename(&staged, path).map_err(failed)
}

/// Saves the window's frame whenever it settles after a move, resize, maximize or full screen
/// change, until the subscription is dropped.
pub fn remember<V: 'static>(id: &str, window: &mut Window, cx: &mut Context<V>) -> Subscription {
    let id = id.to_owned();
    let pending: Rc<RefCell<Option<Task<()>>>> = Rc::default();
    cx.observe_window_bounds(window, move |_, window, cx| {
        let timer = cx.background_executor().timer(SETTLE);
        let (id, handle) = (id.clone(), window.window_handle());
        *pending.borrow_mut() = Some(cx.spawn(async move |_, cx| {
            timer.await;
            let saving = handle.update(cx, |_, window, cx| save(&id, window, cx));
            if let Ok(saving) = saving {
                if let Err(error) = saving.await {
                    log::warn!("pelage: the {id} window's frame was not saved: {error}");
                }
            }
        }));
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    fn frame(bounds: Bounds<Pixels>, display: Option<&str>) -> WindowFrame {
        WindowFrame {
            show: WindowShow::Maximized,
            bounds,
            display: display.map(str::to_owned),
        }
    }

    fn area(uuid: &str, visible: Bounds<Pixels>) -> DisplayArea {
        DisplayArea {
            uuid: Some(uuid.into()),
            visible,
        }
    }

    #[test]
    fn a_frame_reads_back_what_it_wrote() {
        let saved = frame(rect(10., -20., 800., 600.5), Some("abc-1"));
        assert_eq!(WindowFrame::decode(&saved.encode()), Some(saved));
        let plain = WindowFrame {
            show: WindowShow::Windowed,
            ..frame(rect(0., 0., 1., 1.), None)
        };
        assert_eq!(WindowFrame::decode(&plain.encode()), Some(plain));
    }

    #[test]
    fn malformed_frames_are_ignored() {
        for text in [
            "",
            "pelage-window 2\nshow windowed\nbounds 0 0 1 1\n",
            "pelage-window 1\nshow sideways\nbounds 0 0 1 1\n",
            "pelage-window 1\nshow windowed\nbounds 0 0 -1 1\n",
            "pelage-window 1\nshow windowed\nbounds 0 0 NaN 1\n",
            "pelage-window 1\nshow windowed\nbounds 0 0 1\n",
            "pelage-window 1\nshow windowed\n",
        ] {
            assert_eq!(WindowFrame::decode(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_frame_stays_on_its_display_when_it_fits() {
        let displays = [
            area("left", rect(0., 0., 1000., 800.)),
            area("right", rect(1000., 0., 1000., 800.)),
        ];
        let saved = frame(rect(1100., 50., 600., 400.), Some("right"));
        assert_eq!(saved.clamped(&displays), Some((saved.clone(), 1)));
    }

    #[test]
    fn a_gone_display_puts_the_window_on_the_main_one() {
        let displays = [area("main", rect(0., 0., 1000., 800.))];
        let saved = frame(rect(3000., 50., 600., 400.), Some("unplugged"));
        let (clamped, index) = saved.clamped(&displays).unwrap();
        assert_eq!(index, 0);
        assert_eq!(clamped.bounds, rect(400., 50., 600., 400.));
        assert_eq!(clamped.display.as_deref(), Some("main"));
    }

    #[test]
    fn without_its_display_a_frame_goes_where_it_overlaps_most() {
        let displays = [
            area("a", rect(0., 0., 1000., 800.)),
            area("b", rect(1000., 0., 1000., 800.)),
        ];
        let saved = frame(rect(900., 0., 600., 400.), None);
        assert_eq!(saved.clamped(&displays).unwrap().1, 1);
    }

    #[test]
    fn a_window_larger_than_its_display_shrinks_into_it() {
        let displays = [area("small", rect(0., 25., 800., 575.))];
        let saved = frame(rect(-50., -50., 2000., 1500.), Some("small"));
        let (clamped, _) = saved.clamped(&displays).unwrap();
        assert_eq!(clamped.bounds, rect(0., 25., 800., 575.));
        assert_eq!(clamped.show, WindowShow::Maximized);
        assert_eq!(saved.clamped(&[]), None);
    }

    #[test]
    fn ids_name_a_file_and_nothing_else() {
        assert!(check_id("main").is_ok());
        assert!(check_id("viewer.2").is_ok());
        for bad in ["", "..", "a/b", ".hidden", &"x".repeat(65)] {
            assert!(check_id(bad).is_err(), "{bad}");
        }
    }
}
