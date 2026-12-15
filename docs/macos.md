# macOS

Interactive controls are real AppKit views hosted over GPUI's window, and the window's chrome is
AppKit's own. macOS 26 or later on Apple silicon.

## Shared API on macOS

| Shared API | macOS |
|---|---|
| `native_scroll` | GPUI scrolls the content under the system's scroll bars, an `NSScrollView`'s own scrollers. `on_refresh` and `refreshing` are ignored: the Mac has no pull to refresh, so give the action a Refresh command in the menu bar or the toolbar, as Mail does |
| `present_sheet` | A GPUI window attached to the main window with `beginSheet:`, sized to its content up to 85% of the screen's height: the title in bold on the content's margin, the content, and Cancel and the primary action (the default button) along the bottom. Escape and ⌘. answer Cancel, Return the primary action. A subtitle sits under the title in secondary text; with no primary action the title is centered. `push_page` slides a page over the root, as System Settings pushes its panes, with a back button beside the page's title; ⌘[ pops it. A page's own `cancel` and `primary` replace the bottom buttons while it shows |
| `native_titled_menu_button` | `NSPopUpButton` pulling down, its title on the face |
| `FormRow::choice` | An accent `checkmark` symbol on the chosen row and no chevron |
| `NativeSidebar` | `NSSplitView` with an `NSOutlineView` source list. `on_menu` is the row's right-click menu; `set_inspector` opens a trailing inspector (`NSSplitViewItem` inspector). `on_search` is ignored: put the field in the toolbar with `ToolbarItem::search`, where Mail, Notes and Finder keep theirs. `set_hidden` collapses the sidebar and hides the toolbar's sidebar button for a full-window first run; `show_content` and the content back do nothing, since the sidebar sits beside the content |

## macOS-only components

These exist only on macOS and are re-exported from the crate root there. App code that uses them
needs a `#[cfg(target_os = "macos")]`, as any platform-only module does.

| Component | AppKit |
|---|---|
| `set_toolbar`, `set_customizable_toolbar` with `ToolbarItem` | `NSToolbar`: symbol buttons, segmented groups (`ToolbarItem::group`, select one or many), a search field (`ToolbarItem::search`, `set_toolbar_search_active`), pull-down menus (`ToolbarItem::menu`), a share button (`ToolbarItem::share`, an `NSSharingServicePicker`), any view, separators that track the split view's dividers, and spaces. The user can arrange a customizable toolbar; AppKit keeps the arrangement |
| `present_popover` with `native_anchor` | `NSPopover` pointing at a GPUI element; transient, semitransient or app-defined behavior, any arrow edge. Its anchor follows the element while it shows |
| `present_appkit_sheet` | An AppKit window attached as a sheet with `beginSheet:completionHandler:` |
| `present_share_picker`, `airdrop` | `NSSharingServicePicker` and AirDrop |
| `quick_look` and kin | The Quick Look panel, full screen and Markup |
| `window_tabs`, `add_tab` | Native window tabs |
| `native_tooltip`, `native_callout`, `cursor_region` | AppKit tooltips, callouts and cursor rects over GPUI elements |
| `materials` | `NSVisualEffectView` materials and Liquid Glass (`NSGlassEffectView`) |
| `services_selection` | The Services menu over GPUI's selection |
