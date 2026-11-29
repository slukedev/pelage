use crate::bindings::{
    ContentSizePolicy, DesktopChildSiteBridge, DesktopWindowXamlSource, GW_HWNDPREV, GetWindow,
    HWND, IClosable, IDesktopSiteBridge, RECT, Rect, RectInt32, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SetWindowPos, UIElement, XamlRoot, XamlSourceFocusNavigationReason,
    XamlSourceFocusNavigationRequest,
};
use crate::{Result, bootstrap};
use core::marker::PhantomData;
use windows_core::{EventRevoker, Interface, Param};

/// One XAML island: a `DesktopWindowXamlSource` whose child window lives
/// inside a parent HWND. Must be created, used and dropped on the UI thread
/// that owns [`WinUi`](crate::WinUi), and dropped before it.
pub struct Island {
    take_focus: Option<EventRevoker>,
    got_focus: Option<EventRevoker>,
    source: DesktopWindowXamlSource,
    bridge: IDesktopSiteBridge,
    hwnd: HWND,
    closed: bool,
    _not_send: PhantomData<*const ()>,
}

impl Island {
    /// Creates an island parented to `parent`, placed only by [`Island::move_and_resize`].
    /// [`Island::fill_parent`] makes it follow the parent's client area instead.
    pub fn new(parent: HWND) -> Result<Self> {
        bootstrap::ensure_initialized()?;
        let source = DesktopWindowXamlSource::new()?;
        source.Initialize(bootstrap::window_id_from_hwnd(parent)?)?;
        let child = source.SiteBridge()?;
        child.SetResizePolicy(ContentSizePolicy::None)?;
        let bridge: IDesktopSiteBridge = child.cast()?;
        let hwnd = bootstrap::hwnd_from_window_id(bridge.WindowId()?)?;
        Ok(Self {
            take_focus: None,
            got_focus: None,
            source,
            bridge,
            hwnd,
            closed: false,
            _not_send: PhantomData,
        })
    }

    /// Keeps the island's window the size of the parent's client area from now on.
    pub fn fill_parent(&self) -> Result<()> {
        let child: DesktopChildSiteBridge = self.source.SiteBridge()?;
        Ok(child.SetResizePolicy(ContentSizePolicy::ResizeContentToParentWindow)?)
    }

    pub fn set_content<P: Param<UIElement>>(&self, content: P) -> Result<()> {
        Ok(self.source.SetContent(content)?)
    }

    pub fn content(&self) -> Result<UIElement> {
        Ok(self.source.Content()?)
    }

    /// Positions the island in physical pixels relative to the parent's client area.
    pub fn move_and_resize(&self, rect: RECT) -> Result<()> {
        Ok(self.bridge.MoveAndResize(RectInt32 {
            x: rect.left,
            y: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        })?)
    }

    pub fn show(&self) -> Result<()> {
        Ok(self.bridge.Show()?)
    }

    pub fn hide(&self) -> Result<()> {
        Ok(self.bridge.Hide()?)
    }

    pub fn is_visible(&self) -> Result<bool> {
        Ok(self.bridge.IsVisible()?)
    }

    /// The island's child window, for z-ordering against sibling windows.
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn bring_to_top(&self) -> Result<()> {
        Ok(self.bridge.MoveInZOrderAtTop()?)
    }

    pub fn send_to_bottom(&self) -> Result<()> {
        Ok(self.bridge.MoveInZOrderAtBottom()?)
    }

    /// Places the island directly above `other`, a sibling window.
    pub fn move_above(&self, other: &Island) -> Result<()> {
        // SAFETY: `other.hwnd` is a live child window; GetWindow only reads the z-order list.
        let above = unsafe { GetWindow(other.hwnd, GW_HWNDPREV as u32) };
        if above.is_null() {
            return self.bring_to_top();
        }
        if above == self.hwnd {
            return Ok(());
        }
        self.place_after(above)
    }

    /// Places the island directly below `other`, a sibling window.
    pub fn move_below(&self, other: &Island) -> Result<()> {
        self.place_after(other.hwnd)
    }

    /// Places the island's window directly below `insert_after` in z-order.
    // HWND is an opaque handle that is never dereferenced here.
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    pub fn place_after(&self, insert_after: HWND) -> Result<()> {
        let flags = (SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) as u32;
        // SAFETY: both handles are plain window handles; SetWindowPos validates them.
        unsafe { SetWindowPos(self.hwnd, insert_after, 0, 0, 0, 0, flags) }.ok()?;
        Ok(())
    }

    /// The XAML root of the current content, needed for flyouts and dialogs.
    pub fn xaml_root(&self) -> Result<XamlRoot> {
        Ok(self.source.Content()?.XamlRoot()?)
    }

    pub fn has_focus(&self) -> Result<bool> {
        Ok(self.source.HasFocus()?)
    }

    /// Moves keyboard focus into the island, e.g. when the host tabs into it.
    /// `hint` is the previously focused rectangle in island coordinates.
    /// Returns whether XAML accepted focus.
    pub fn navigate_focus(
        &self,
        reason: XamlSourceFocusNavigationReason,
        hint: Option<RECT>,
    ) -> Result<bool> {
        let hint = hint.map_or(Rect::default(), |r| Rect {
            x: r.left as f32,
            y: r.top as f32,
            width: (r.right - r.left) as f32,
            height: (r.bottom - r.top) as f32,
        });
        let request = XamlSourceFocusNavigationRequest::CreateInstanceWithHintRect(reason, hint)?;
        Ok(self.source.NavigateFocus(&request)?.WasFocusMoved()?)
    }

    /// Called when focus leaves the island by keyboard navigation (Tab past
    /// the last element, for example); the host should focus its next element
    /// in the direction given by the reason. Replaces any previous handler.
    pub fn on_take_focus_requested<F>(&mut self, handler: F) -> Result<()>
    where
        F: Fn(XamlSourceFocusNavigationReason) + 'static,
    {
        self.take_focus = None;
        self.take_focus = Some(self.source.TakeFocusRequested(move |_, args| {
            if let Some(reason) = args
                .as_ref()
                .and_then(|args| args.Request().ok())
                .and_then(|request| request.Reason().ok())
            {
                handler(reason);
            }
        })?);
        Ok(())
    }

    /// Called when keyboard focus enters the island, by click, Tab or code. Replaces any previous
    /// handler.
    pub fn on_got_focus<F>(&mut self, handler: F) -> Result<()>
    where
        F: Fn() + 'static,
    {
        self.got_focus = None;
        self.got_focus = Some(self.source.GotFocus(move |_, _| handler())?);
        Ok(())
    }

    /// The underlying source, for APIs this wrapper does not cover.
    pub fn source(&self) -> &DesktopWindowXamlSource {
        &self.source
    }

    /// Closes the island now and reports failure; dropping it closes it too.
    pub fn close(mut self) -> Result<()> {
        self.shutdown()
    }

    fn shutdown(&mut self) -> Result<()> {
        if self.closed {
            return Ok(());
        }
        self.closed = true;
        self.take_focus = None;
        self.got_focus = None;
        self.source.cast::<IClosable>()?.Close()?;
        Ok(())
    }
}

impl Drop for Island {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}
