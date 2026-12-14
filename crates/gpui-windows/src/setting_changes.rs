use std::cell::RefCell;

type SettingChanged = Box<dyn FnMut(&str)>;

thread_local! {
    static HOOK: RefCell<Option<SettingChanged>> = const { RefCell::new(None) };
}

/// Sets what a window on this thread calls with the area `WM_SETTINGCHANGE` names (`intl` for
/// the region's formats, `ImmersiveColorSet` for colours), and returns the previous hook. The
/// message is sent to each top-level window, so one change can call it once per window.
///
/// It runs inside the window procedure: queue work for later rather than doing it there.
pub fn set_setting_change_hook(hook: SettingChanged) -> Option<SettingChanged> {
    HOOK.replace(Some(hook))
}

/// The hook is taken out while it runs, so a nested settings message skips it.
pub(crate) fn setting_changed(area: &str) {
    let Some(mut hook) = HOOK.take() else {
        return;
    };
    hook(area);
    HOOK.with_borrow_mut(|slot| {
        if slot.is_none() {
            *slot = Some(hook);
        }
    });
}
