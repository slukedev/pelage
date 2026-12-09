//! The status item as a StatusNotifierItem with a `com.canonical.dbusmenu` menu, both served on
//! the shared session connection: what Plasma, Cinnamon, XFCE, Budgie, Sway's bars and GNOME
//! with the AppIndicator extension show in their tray.
//!
//! The item registers with `org.kde.StatusNotifierWatcher`, and again whenever a watcher takes
//! the name, so a panel that restarts finds it. Method calls arrive on zbus's executor; they
//! read the shared state under a lock and send events on a channel, never calling into GPUI.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use ashpd::zbus::{
    self, fdo,
    object_server::SignalEmitter,
    zvariant::{OwnedObjectPath, OwnedValue, Type, Value},
};
use futures_util::StreamExt;
use gpui::{App, BackgroundExecutor, Task};
use serde::{Deserialize, Serialize};

use super::bus;
use crate::core::system::{RgbaIcon, SystemError, Tray, TrayEvent, TrayMenuItem};
use crate::system::{PlatformTray, TrayEvents};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";

/// What the item shows, shared between the app and the interfaces zbus serves.
struct Shown {
    id: String,
    title: String,
    tooltip: String,
    pixmap: Pixmap,
    menu: Vec<TrayMenuItem>,
    revision: u32,
}

type Pixmap = (i32, i32, Vec<u8>);

type SharedShown = Arc<Mutex<Shown>>;

fn lock(shown: &SharedShown) -> std::sync::MutexGuard<'_, Shown> {
    shown.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The icon as the spec's `IconPixmap` wants it: ARGB32, each pixel's bytes in network order.
pub(super) fn argb_pixmap(icon: &RgbaIcon) -> Pixmap {
    let argb = icon
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| [a, r, g, b])
        .collect();
    (icon.width as i32, icon.height as i32, argb)
}

/// A dbusmenu label: `_` marks a mnemonic there, so a literal one is doubled.
pub(super) fn menu_label(title: &str) -> String {
    title.replace('_', "__")
}

struct Item {
    shown: SharedShown,
    events: TrayEvents,
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> String {
        lock(&self.shown).id.clone()
    }

    #[zbus(property)]
    fn title(&self) -> String {
        lock(&self.shown).title.clone()
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Pixmap> {
        vec![lock(&self.shown).pixmap.clone()]
    }

    #[zbus(property)]
    fn overlay_icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn overlay_icon_pixmap(&self) -> Vec<Pixmap> {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn attention_icon_pixmap(&self) -> Vec<Pixmap> {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_movie_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Vec<Pixmap>, String, String) {
        let shown = lock(&self.shown);
        (
            String::new(),
            Vec::new(),
            shown.tooltip.clone(),
            String::new(),
        )
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from(MENU_PATH).expect("a valid object path")
    }

    fn activate(&self, _x: i32, _y: i32) {
        let _ = self.events.unbounded_send(TrayEvent::Activated);
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    /// Hosts show the dbusmenu themselves; one that asks the item to is not served.
    fn context_menu(&self, _x: i32, _y: i32) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported(
            "the menu is served as com.canonical.dbusmenu".into(),
        ))
    }

    #[zbus(signal)]
    async fn new_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_title(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

/// One dbusmenu node: id, properties, children.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Type, Value, OwnedValue)]
pub(super) struct Layout {
    id: i32,
    properties: HashMap<String, OwnedValue>,
    children: Vec<OwnedValue>,
}

fn owned(value: Value<'_>) -> OwnedValue {
    value
        .try_to_owned()
        .expect("plain values hold no file descriptors")
}

/// A menu row's dbusmenu properties. Row `n` of the menu has id `n + 1`; the root is 0.
pub(super) fn row_properties(item: &TrayMenuItem) -> HashMap<String, OwnedValue> {
    let mut properties = HashMap::new();
    match item {
        TrayMenuItem::Separator => {
            properties.insert("type".into(), owned(Value::from("separator")));
        }
        TrayMenuItem::Action {
            title,
            enabled,
            checked,
            ..
        } => {
            properties.insert("label".into(), owned(Value::from(menu_label(title))));
            properties.insert("enabled".into(), owned(Value::from(*enabled)));
            if *checked {
                properties.insert("toggle-type".into(), owned(Value::from("checkmark")));
                properties.insert("toggle-state".into(), owned(Value::from(1i32)));
            }
        }
    }
    properties
}

/// The whole menu as dbusmenu's layout: the root and one child per row.
pub(super) fn layout(menu: &[TrayMenuItem]) -> Layout {
    let children = menu
        .iter()
        .enumerate()
        .map(|(index, item)| {
            owned(Value::from(Layout {
                id: index as i32 + 1,
                properties: row_properties(item),
                children: Vec::new(),
            }))
        })
        .collect();
    Layout {
        id: 0,
        properties: HashMap::from([("children-display".to_owned(), owned(Value::from("submenu")))]),
        children,
    }
}

/// The action id of row `id`, when it is a command that can be chosen.
pub(super) fn action_of(menu: &[TrayMenuItem], id: i32) -> Option<String> {
    let index = usize::try_from(id.checked_sub(1)?).ok()?;
    match menu.get(index)? {
        TrayMenuItem::Action {
            id, enabled: true, ..
        } => Some(id.clone()),
        _ => None,
    }
}

struct Menu {
    shown: SharedShown,
    events: TrayEvents,
}

impl Menu {
    fn clicked(&self, id: i32, event: &str) {
        if event != "clicked" {
            return;
        }
        if let Some(action) = action_of(&lock(&self.shown).menu, id) {
            let _ = self.events.unbounded_send(TrayEvent::Action(action));
        }
    }

    fn properties_of(&self, id: i32) -> Option<HashMap<String, OwnedValue>> {
        let shown = lock(&self.shown);
        if id == 0 {
            return Some(layout(&[]).properties);
        }
        let index = usize::try_from(id.checked_sub(1)?).ok()?;
        shown.menu.get(index).map(row_properties)
    }
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    /// The menu is flat, so any parent but the root has no children.
    fn get_layout(
        &self,
        parent_id: i32,
        _recursion_depth: i32,
        _property_names: Vec<String>,
    ) -> fdo::Result<(u32, Layout)> {
        let shown = lock(&self.shown);
        let whole = layout(&shown.menu);
        if parent_id == 0 {
            return Ok((shown.revision, whole));
        }
        let index = usize::try_from(parent_id - 1)
            .ok()
            .filter(|index| *index < shown.menu.len())
            .ok_or_else(|| fdo::Error::InvalidArgs("no such menu item".into()))?;
        Ok((
            shown.revision,
            Layout {
                id: parent_id,
                properties: row_properties(&shown.menu[index]),
                children: Vec::new(),
            },
        ))
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        _property_names: Vec<String>,
    ) -> Vec<(i32, HashMap<String, OwnedValue>)> {
        let ids = if ids.is_empty() {
            (0..=lock(&self.shown).menu.len() as i32).collect()
        } else {
            ids
        };
        ids.into_iter()
            .filter_map(|id| self.properties_of(id).map(|properties| (id, properties)))
            .collect()
    }

    fn get_property(&self, id: i32, name: &str) -> fdo::Result<OwnedValue> {
        self.properties_of(id)
            .and_then(|mut properties| properties.remove(name))
            .ok_or_else(|| fdo::Error::InvalidArgs("no such menu item or property".into()))
    }

    fn event(&self, id: i32, event_id: &str, _data: Value<'_>, _timestamp: u32) {
        self.clicked(id, event_id);
    }

    fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
        for (id, event, _, _) in &events {
            self.clicked(*id, event);
        }
        Vec::new()
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }

    #[zbus(signal)]
    async fn layout_updated(
        emitter: &SignalEmitter<'_>,
        revision: u32,
        parent: i32,
    ) -> zbus::Result<()>;
}

/// A served item: its name on the bus, the state its interfaces read, and the task that
/// registers it again when a watcher appears.
struct LinuxTray {
    connection: zbus::Connection,
    name: String,
    shown: SharedShown,
    executor: BackgroundExecutor,
    _reregister: Task<()>,
}

/// `org.kde.StatusNotifierItem-<pid>-<n>`, the name the spec asks an item to own.
pub(super) fn item_name(pid: u32, n: u32) -> String {
    format!("org.kde.StatusNotifierItem-{pid}-{n}")
}

fn decoded(tray: &Tray) -> Result<Pixmap, SystemError> {
    tray.icon().decode().map(|icon| argb_pixmap(&icon))
}

async fn register(connection: &zbus::Connection, name: &str) -> Result<(), SystemError> {
    connection
        .call_method(
            Some(WATCHER),
            WATCHER_PATH,
            Some(WATCHER),
            "RegisterStatusNotifierItem",
            &name,
        )
        .await
        .map(drop)
        .map_err(|error| bus::bus_error(&error, "a StatusNotifierItem host"))
}

/// What the item shows first: the app's id and name, and `tray`.
fn first_shown(tray: &Tray) -> Result<SharedShown, SystemError> {
    let info = crate::system::app_info();
    Ok(Arc::new(Mutex::new(Shown {
        id: info.id,
        title: info.name,
        tooltip: tray.tooltip_text().to_owned(),
        pixmap: decoded(tray)?,
        menu: tray.menu_items().to_vec(),
        revision: 1,
    })))
}

/// Serves the item and its menu on `connection` under `name`. One item per connection: the
/// spec puts it at a fixed path.
async fn serve(
    connection: &zbus::Connection,
    shown: &SharedShown,
    events: TrayEvents,
    name: &str,
) -> Result<(), SystemError> {
    let failed = |error: zbus::Error| bus::bus_error(&error, "the session bus");
    let server = connection.object_server();
    let item = Item {
        shown: shown.clone(),
        events: events.clone(),
    };
    if !server.at(ITEM_PATH, item).await.map_err(failed)? {
        return Err(SystemError::Failed(
            "the app already shows a tray item".into(),
        ));
    }
    let menu = Menu {
        shown: shown.clone(),
        events,
    };
    if let Err(error) = server.at(MENU_PATH, menu).await {
        let _ = server.remove::<Item, _>(ITEM_PATH).await;
        return Err(failed(error));
    }
    if let Err(error) = connection.request_name(name).await {
        withdraw(connection, name).await;
        return Err(failed(error));
    }
    Ok(())
}

#[cfg(test)]
/// Serves the item and registers it with the watcher; withdraws it again when the watcher does
/// not take it.
pub(super) async fn serve_and_register(
    connection: &zbus::Connection,
    shown: &Tray,
    events: TrayEvents,
    name: &str,
) -> Result<(), SystemError> {
    serve(connection, &first_shown(shown)?, events, name).await?;
    if let Err(error) = register(connection, name).await {
        withdraw(connection, name).await;
        return Err(error);
    }
    Ok(())
}

/// Tells hosts the icon, tooltip and menu changed.
async fn announce(connection: &zbus::Connection, revision: u32) -> Result<(), SystemError> {
    let signal = |error: zbus::Error| bus::bus_error(&error, "the session bus");
    let item = SignalEmitter::new(connection, ITEM_PATH).map_err(signal)?;
    Item::new_icon(&item).await.map_err(signal)?;
    Item::new_tool_tip(&item).await.map_err(signal)?;
    let menu = SignalEmitter::new(connection, MENU_PATH).map_err(signal)?;
    Menu::layout_updated(&menu, revision, 0)
        .await
        .map_err(signal)
}

pub(super) fn show(
    tray: Tray,
    events: TrayEvents,
    cx: &App,
) -> Task<Result<Box<dyn PlatformTray>, SystemError>> {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let executor = cx.background_executor().clone();
    let shown = cx.background_executor().spawn(async move {
        let shown = first_shown(&tray)?;
        let name = item_name(std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let connection = bus::within(&executor, bus::CALL_TIMEOUT * 3, "the session bus", async {
            let connection = bus::session().await?;
            serve(&connection, &shown, events, &name).await?;
            Ok(connection)
        })
        .await?;
        let registered = bus::within(
            &executor,
            bus::CALL_TIMEOUT,
            "a StatusNotifierItem host",
            register(&connection, &name),
        )
        .await;
        if let Err(error) = registered {
            withdraw(&connection, &name).await;
            return Err(error);
        }
        let reregister = executor.spawn(reregister(connection.clone(), name.clone()));
        Ok(LinuxTray {
            connection,
            name,
            shown,
            executor,
            _reregister: reregister,
        })
    });
    cx.spawn(async move |_| {
        shown
            .await
            .map(|tray| Box::new(tray) as Box<dyn PlatformTray>)
    })
}

/// Registers the item again each time a watcher takes the name: a panel that restarts forgets
/// every item.
async fn reregister(connection: zbus::Connection, name: String) {
    let Ok(proxy) = fdo::DBusProxy::new(&connection).await else {
        return;
    };
    let Ok(mut changes) = proxy
        .receive_name_owner_changed_with_args(&[(0, WATCHER)])
        .await
    else {
        return;
    };
    while let Some(change) = changes.next().await {
        let owned = change.args().is_ok_and(|args| args.new_owner().is_some());
        if !owned {
            continue;
        }
        if let Err(error) = register(&connection, &name).await {
            log::warn!("pelage::system: the tray item did not register again: {error}");
        }
    }
}

pub(super) async fn withdraw(connection: &zbus::Connection, name: &str) {
    let server = connection.object_server();
    let _ = server.remove::<Item, _>(ITEM_PATH).await;
    let _ = server.remove::<Menu, _>(MENU_PATH).await;
    let _ = connection.release_name(name).await;
}

impl PlatformTray for LinuxTray {
    fn update(&self, tray: Tray, cx: &App) -> Task<Result<(), SystemError>> {
        let shown = self.shown.clone();
        let connection = self.connection.clone();
        let executor = cx.background_executor().clone();
        cx.background_executor().spawn(async move {
            let pixmap = decoded(&tray)?;
            let revision = {
                let mut shown = lock(&shown);
                shown.pixmap = pixmap;
                shown.tooltip = tray.tooltip_text().to_owned();
                shown.menu = tray.menu_items().to_vec();
                shown.revision = shown.revision.wrapping_add(1);
                shown.revision
            };
            bus::within(
                &executor,
                bus::CALL_TIMEOUT,
                "the session bus",
                announce(&connection, revision),
            )
            .await
        })
    }
}

impl Drop for LinuxTray {
    fn drop(&mut self) {
        let connection = self.connection.clone();
        let name = std::mem::take(&mut self.name);
        self.executor
            .spawn(async move { withdraw(&connection, &name).await })
            .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_become_argb_in_network_order() {
        let icon = RgbaIcon {
            width: 2,
            height: 1,
            rgba: vec![1, 2, 3, 4, 5, 6, 7, 8],
        };
        assert_eq!(argb_pixmap(&icon), (2, 1, vec![4, 1, 2, 3, 8, 5, 6, 7]));
    }

    #[test]
    fn underscores_are_not_mnemonics() {
        assert_eq!(menu_label("Open my_file"), "Open my__file");
    }

    #[test]
    fn the_item_name_follows_the_spec() {
        let name = item_name(42, 1);
        assert_eq!(name, "org.kde.StatusNotifierItem-42-1");
        assert!(zbus::names::WellKnownName::try_from(name.as_str()).is_ok());
    }

    fn menu() -> Vec<TrayMenuItem> {
        vec![
            TrayMenuItem::action("open", "Open"),
            TrayMenuItem::separator(),
            TrayMenuItem::action("sync", "Sync").checked(true),
            TrayMenuItem::action("off", "Off").enabled(false),
        ]
    }

    #[test]
    fn rows_are_numbered_from_one_under_the_root() {
        let layout = layout(&menu());
        assert_eq!(layout.id, 0);
        assert_eq!(layout.children.len(), 4);
        let first = Layout::try_from(layout.children[0].clone()).unwrap();
        assert_eq!(first.id, 1);
        assert_eq!(
            first.properties.get("label"),
            Some(&owned(Value::from("Open")))
        );
    }

    #[test]
    fn separators_and_checks_use_dbusmenu_properties() {
        let rows = menu();
        assert_eq!(
            row_properties(&rows[1]).get("type"),
            Some(&owned(Value::from("separator")))
        );
        let checked = row_properties(&rows[2]);
        assert_eq!(
            checked.get("toggle-type"),
            Some(&owned(Value::from("checkmark")))
        );
        assert_eq!(checked.get("toggle-state"), Some(&owned(Value::from(1i32))));
        assert_eq!(
            row_properties(&rows[3]).get("enabled"),
            Some(&owned(Value::from(false)))
        );
    }

    #[test]
    fn only_enabled_commands_answer_with_their_id() {
        let rows = menu();
        assert_eq!(action_of(&rows, 1).as_deref(), Some("open"));
        assert_eq!(action_of(&rows, 2), None);
        assert_eq!(action_of(&rows, 3).as_deref(), Some("sync"));
        assert_eq!(action_of(&rows, 4), None);
        assert_eq!(action_of(&rows, 0), None);
        assert_eq!(action_of(&rows, 5), None);
        assert_eq!(action_of(&rows, i32::MIN), None);
    }
}
