//! A plain Win32 window hosting one WinUI island with a counting button.
//!
//! Framework-dependent: needs Microsoft.WindowsAppRuntime.Bootstrap.dll next
//! to the executable and the Windows App Runtime 2.7 installed.

#[cfg(windows)]
fn main() {
    if let Err(error) = app::run() {
        eprintln!("hello: {error}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod app {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow,
        DispatchMessageW, GetClientRect, GetMessageW, IDC_ARROW, LoadCursorW, MSG, PostQuitMessage,
        RegisterClassW, SW_SHOW, ShowWindow, TranslateMessage, WM_CLOSE, WM_DESTROY, WM_SIZE,
        WNDCLASSW, WS_CLIPCHILDREN, WS_OVERLAPPEDWINDOW,
    };
    use windows::core::w;
    use windows_core::{EventRevoker, Interface};
    use winui::bindings::{
        Button, ButtonBase, ContentControl, FrameworkElement, HorizontalAlignment,
        VerticalAlignment,
    };

    thread_local! {
        static ISLAND: RefCell<Option<winui::Island>> = const { RefCell::new(None) };
    }

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        // The manifest already asks for per-monitor v2, which makes this fail with access denied;
        // it matters only for a copy of the exe that lost its manifest.
        // SAFETY: called once at startup before any window exists.
        let _ =
            unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };

        let runtime = winui::WinUi::init(winui::Options::default())?;
        let hwnd = create_window()?;

        // Every XAML object must be released before `runtime` shuts XAML down,
        // so the button lives only inside `build_island`.
        let click = build_island(hwnd)?;

        // SAFETY: `hwnd` is the window created above.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };

        let mut msg = MSG::default();
        // SAFETY: standard message loop on the thread that owns the window.
        while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
            // SAFETY: windows 0.62 MSG has the same layout as winui::MSG.
            if unsafe { winui::pre_translate_raw((&msg as *const MSG).cast()) } {
                continue;
            }
            // SAFETY: `msg` was filled in by GetMessageW.
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        drop(click);
        ISLAND.with_borrow_mut(|slot| slot.take());
        drop(runtime);
        Ok(())
    }

    fn build_island(hwnd: HWND) -> Result<EventRevoker, winui::Error> {
        let island = winui::Island::new(hwnd.0)?;
        let button = Button::new()?;
        let clicks = Rc::new(Cell::new(0u32));
        button
            .cast::<ContentControl>()?
            .SetContent(&winui::boxed_str("Click me")?)?;
        let element = button.cast::<FrameworkElement>()?;
        element.SetHorizontalAlignment(HorizontalAlignment::Center)?;
        element.SetVerticalAlignment(VerticalAlignment::Center)?;
        let click = button.cast::<ButtonBase>()?.Click(move |sender, _| {
            clicks.set(clicks.get() + 1);
            let label = format!("Clicked {} times", clicks.get());
            if let Some(content) = sender
                .as_ref()
                .and_then(|s| s.cast::<ContentControl>().ok())
                && let Ok(boxed) = winui::boxed_str(&label)
            {
                let _ = content.SetContent(&boxed);
            }
        })?;
        island.set_content(&button)?;
        island.fill_parent()?;
        island.move_and_resize(client_rect(hwnd))?;
        island.show()?;
        ISLAND.with_borrow_mut(|slot| *slot = Some(island));
        Ok(click)
    }

    fn create_window() -> windows::core::Result<HWND> {
        // SAFETY: plain Win32 window class registration and creation.
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wndproc),
                hInstance: instance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: w!("NativeGpuiWinUiHello"),
                ..Default::default()
            };
            RegisterClassW(&class);
            CreateWindowExW(
                Default::default(),
                w!("NativeGpuiWinUiHello"),
                w!("WinUI island"),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                640,
                400,
                None,
                None,
                Some(instance.into()),
                None,
            )
        }
    }

    fn client_rect(hwnd: HWND) -> winui::RECT {
        let mut rect = RECT::default();
        // SAFETY: `hwnd` is a live window and `rect` a valid out pointer.
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
        winui::RECT {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }

    extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_SIZE => {
                ISLAND.with_borrow(|island| {
                    if let Some(island) = island {
                        let _ = island.move_and_resize(client_rect(hwnd));
                    }
                });
                LRESULT(0)
            }
            WM_CLOSE => {
                // An island closes while its parent window still exists.
                if let Some(island) = ISLAND.with_borrow_mut(Option::take)
                    && let Err(error) = island.close()
                {
                    eprintln!("hello: closing the island: {error}");
                }
                // SAFETY: `hwnd` is this window, destroyed once on its own thread.
                let _ = unsafe { DestroyWindow(hwnd) };
                LRESULT(0)
            }
            WM_DESTROY => {
                // SAFETY: posts WM_QUIT to this thread's queue.
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            // SAFETY: default handling for every other message.
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }
}
