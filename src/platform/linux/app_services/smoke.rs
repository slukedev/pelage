//! Runs the services against a real session bus with stand-in servers. Ignored by default, as
//! it needs a bus of its own:
//!
//! ```sh
//! dbus-run-session -- cargo test --lib linux::app_services::smoke -- --ignored --test-threads 1
//! ```
//!
//! [`secure_storage`] also needs an unlocked keyring, such as GNOME Keyring's:
//!
//! ```sh
//! dbus-run-session -- sh -c 'printf x | gnome-keyring-daemon --unlock --components=secrets \
//!     && cargo test --lib linux::app_services::smoke::secure_storage -- --ignored'
//! ```

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use ashpd::zbus::{self, MessageStream, message::Type, zvariant};
use futures_util::StreamExt;

use super::{activation, awake, badge, bus, notify, reveal, secret, tray};
use crate::core::system::{
    Activation, Notification, NotificationAction, NotificationId, SystemError,
};

type Calls = Arc<Mutex<Vec<String>>>;

/// What a stand-in server answers.
enum Reply {
    Empty,
    U32(u32),
    Strings(Vec<&'static str>),
    Path(&'static str),
    /// A variant holding a `u32`, as `Properties.Get` answers.
    Variant(u32),
    /// `Properties.GetAll` with only `version`.
    Version(u32),
    /// The error `org.freedesktop.DBus.Error.Failed`.
    Failed,
    /// No answer at all, as a service that is still starting.
    Silence,
    /// A portal request's handle, then its `Response` signal with success.
    Request(String),
}

/// Owns `name` on a connection of its own and answers each method call with `answer`, which
/// records what it saw.
fn serve(
    name: &'static str,
    answer: impl Fn(&zbus::Message, &Calls) -> Reply + Send + 'static,
) -> Calls {
    serve_on(name, answer).0
}

/// [`serve`], with the connection that owns `name`, to send its signals from.
fn serve_on(
    name: &'static str,
    answer: impl Fn(&zbus::Message, &Calls) -> Reply + Send + 'static,
) -> (Calls, zbus::Connection) {
    let calls: Calls = Arc::default();
    let seen = Arc::clone(&calls);
    let (ready, started) = std::sync::mpsc::channel();
    thread::spawn(move || {
        zbus::block_on(async move {
            let connection = zbus::Connection::session().await.unwrap();
            connection.request_name(name).await.unwrap();
            let mut stream = MessageStream::from(&connection);
            ready.send(connection.clone()).unwrap();
            while let Some(Ok(message)) = stream.next().await {
                let header = message.header();
                if header.message_type() != Type::MethodCall {
                    continue;
                }
                match answer(&message, &seen) {
                    Reply::Empty => connection.reply(&header, &()).await.unwrap(),
                    Reply::U32(value) => connection.reply(&header, &value).await.unwrap(),
                    Reply::Strings(value) => connection.reply(&header, &value).await.unwrap(),
                    Reply::Path(path) => {
                        let path = zvariant::ObjectPath::try_from(path).unwrap();
                        connection.reply(&header, &path).await.unwrap()
                    }
                    Reply::Variant(value) => connection
                        .reply(&header, &zvariant::Value::from(value))
                        .await
                        .unwrap(),
                    Reply::Version(version) => {
                        let all = std::collections::HashMap::from([(
                            "version",
                            zvariant::Value::from(version),
                        )]);
                        connection.reply(&header, &all).await.unwrap()
                    }
                    Reply::Failed => connection
                        .reply_error(&header, "org.freedesktop.DBus.Error.Failed", &"no")
                        .await
                        .unwrap(),
                    Reply::Silence => {}
                    Reply::Request(handle) => {
                        let path = zvariant::ObjectPath::try_from(handle.as_str()).unwrap();
                        connection.reply(&header, &path).await.unwrap();
                        let results: std::collections::HashMap<&str, zvariant::Value<'_>> =
                            std::collections::HashMap::new();
                        connection
                            .emit_signal(
                                header.sender().cloned(),
                                &path,
                                "org.freedesktop.portal.Request",
                                "Response",
                                &(0u32, results),
                            )
                            .await
                            .unwrap();
                    }
                }
            }
        });
    });
    let connection = started.recv_timeout(Duration::from_secs(5)).unwrap();
    (calls, connection)
}

/// `future`'s output, or `None` after `seconds`.
async fn within<T>(seconds: u64, future: impl std::future::Future<Output = T>) -> Option<T> {
    use futures_util::future::{Either, select};
    let (done, expired) = futures_channel::oneshot::channel::<()>();
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(seconds));
        let _ = done.send(());
    });
    match select(std::pin::pin!(future), expired).await {
        Either::Left((output, _)) => Some(output),
        Either::Right(_) => None,
    }
}

/// What reached the activation queue, one line each, emptying it.
fn take_activations() -> Vec<String> {
    crate::core::system::take_all_activations()
        .into_iter()
        .map(|activation| match activation {
            Activation::Notification(response) => format!(
                "Notification {} {:?} {:?}",
                response.id, response.action, response.reply
            ),
            Activation::OpenUrls(urls) => {
                let urls: Vec<&str> = urls.iter().map(url::Url::as_str).collect();
                format!("OpenUrls {urls:?}")
            }
            other => format!("{other:?}"),
        })
        .collect()
}

/// Waits up to 5 s for `count` activations, then a little longer so any extra one, such as a
/// spoofed signal that slipped through, shows too.
async fn wait_for_activations(count: usize) -> Vec<String> {
    let mut seen = Vec::new();
    for _ in 0..50 {
        seen.extend(take_activations());
        if seen.len() >= count {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    thread::sleep(Duration::from_millis(300));
    seen.extend(take_activations());
    seen
}

fn member(message: &zbus::Message) -> String {
    message
        .header()
        .member()
        .map(|m| m.to_string())
        .unwrap_or_default()
}

#[test]
#[ignore = "needs a session bus: run under dbus-run-session"]
fn smoke() {
    zbus::block_on(async {
        let connection = bus::session().await.expect("a session bus");

        // Nothing serves anything yet.
        assert!(matches!(
            notify::backend(&connection).await,
            Err(SystemError::Unavailable(_))
        ));
        assert!(matches!(
            reveal::reveal(connection.clone(), Path::new("/tmp"), None).await,
            Err(SystemError::Unavailable(_))
        ));
        assert!(matches!(
            awake::inhibit("", "Smoke", "testing").await,
            Err(SystemError::Unavailable(_))
        ));
        // An activatable keyring daemon that must prompt to unlock answers `Denied`, or waits on
        // a prompter that cannot show.
        let loaded = within(10, secret::load("com.example.smoke", "ana")).await;
        assert!(
            matches!(
                loaded,
                None | Some(Err(SystemError::Unavailable(_) | SystemError::Denied))
            ),
            "{loaded:?}"
        );
        badge::update(&connection, "com.example.smoke", Some(3))
            .await
            .expect("a signal is sent");

        // A notification server that takes markup and actions.
        let (calls, server) = serve_on("org.freedesktop.Notifications", |message, calls| {
            let name = member(message);
            match name.as_str() {
                "GetCapabilities" => Reply::Strings(vec!["body", "body-markup", "actions"]),
                "Notify" => {
                    type Args<'a> = (
                        &'a str,
                        u32,
                        &'a str,
                        &'a str,
                        &'a str,
                        Vec<&'a str>,
                        std::collections::HashMap<&'a str, zvariant::Value<'a>>,
                        i32,
                    );
                    let body = message.body();
                    let args: Args<'_> = body.deserialize().unwrap();
                    calls.lock().unwrap().push(format!(
                        "Notify {} replaces={} {:?} {:?} sound={}{}",
                        args.0,
                        args.1,
                        args.3,
                        args.4,
                        !args.6.contains_key("suppress-sound"),
                        if args.5.is_empty() {
                            String::new()
                        } else {
                            format!(" actions={:?}", args.5)
                        }
                    ));
                    Reply::U32(if args.5.len() > 2 { 43 } else { 42 })
                }
                "CloseNotification" => {
                    let id: u32 = message.body().deserialize().unwrap();
                    calls.lock().unwrap().push(format!("Close {id}"));
                    Reply::Empty
                }
                _ => Reply::Empty,
            }
        });
        let backend = notify::backend(&connection).await.unwrap();
        assert_eq!(
            backend,
            notify::Backend::Server {
                markup: true,
                actions: true
            }
        );
        let note = Notification::new("Hi")
            .subtitle("From <Ana>")
            .body("Tom & Jerry")
            .id("n1")
            .silent()
            .prepare()
            .unwrap();
        notify::post(&connection, backend, &note, "com.example.smoke", "Smoke")
            .await
            .unwrap();
        notify::post(&connection, backend, &note, "com.example.smoke", "Smoke")
            .await
            .unwrap();
        let id = NotificationId::new("n1").unwrap();
        notify::withdraw(&connection, backend, &id).await.unwrap();
        notify::withdraw(&connection, backend, &id).await.unwrap();
        assert_eq!(
            *calls.lock().unwrap(),
            [
                "Notify Smoke replaces=0 \"Hi\" \"From &lt;Ana&gt;\\nTom &amp; Jerry\" sound=false \
                 actions=[\"default\", \"\"]",
                "Notify Smoke replaces=42 \"Hi\" \"From &lt;Ana&gt;\\nTom &amp; Jerry\" sound=false \
                 actions=[\"default\", \"\"]",
                "Close 42",
            ]
        );
        calls.lock().unwrap().clear();

        // Clicks: the server's `ActionInvoked` for a notification this process posted counts,
        // from the server alone; a spoofed one, or one for another id, does not.
        let asked = Notification::new("Lunch?")
            .id("n2")
            .action(NotificationAction::reply("reply", "Reply"))
            .action(NotificationAction::destructive("decline", "Decline"))
            .prepare()
            .unwrap();
        notify::post(&connection, backend, &asked, "com.example.smoke", "Smoke")
            .await
            .unwrap();
        assert_eq!(
            *calls.lock().unwrap(),
            ["Notify Smoke replaces=0 \"Lunch?\" \"\" sound=true \
              actions=[\"default\", \"\", \"reply\", \"Reply\", \"decline\", \"Decline\"]"]
        );
        take_activations();
        thread::spawn(|| zbus::block_on(activation::listen_for_clicks()));
        thread::sleep(Duration::from_millis(500));
        let spoofer = zbus::Connection::session().await.unwrap();
        let invoke = |from: &zbus::Connection, id: u32, action: &'static str| {
            let from = from.clone();
            async move {
                from.emit_signal(
                    None::<()>,
                    notify::SERVER_PATH,
                    notify::SERVER_NAME,
                    "ActionInvoked",
                    &(id, action),
                )
                .await
                .unwrap();
            }
        };
        invoke(&spoofer, 43, "decline").await;
        invoke(&server, 999, "decline").await;
        invoke(&server, 43, "reply").await;
        invoke(&server, 43, "default").await;
        let clicks = wait_for_activations(2).await;
        assert_eq!(
            clicks,
            [
                "Notification n2 Some(\"reply\") None",
                "Notification n2 None None",
            ]
        );

        // A file manager, which fails for paths with `gone` and never answers for `slow`.
        let shown = serve("org.freedesktop.FileManager1", |message, calls| {
            let (uris, _): (Vec<String>, String) = message.body().deserialize().unwrap();
            calls
                .lock()
                .unwrap()
                .push(format!("{} {uris:?}", member(message)));
            if uris.iter().any(|uri| uri.contains("gone")) {
                Reply::Failed
            } else if uris.iter().any(|uri| uri.contains("slow")) {
                Reply::Silence
            } else {
                Reply::Empty
            }
        });
        reveal::reveal(connection.clone(), Path::new("/tmp/a b#?%"), None)
            .await
            .unwrap();
        assert_eq!(
            *shown.lock().unwrap(),
            ["ShowItems [\"file:///tmp/a%20b%23%3F%25\"]"]
        );

        // A screen saver, used because no portal runs.
        let inhibited = serve("org.freedesktop.ScreenSaver", |message, calls| {
            let name = member(message);
            calls.lock().unwrap().push(name.clone());
            if name == "Inhibit" {
                Reply::U32(7)
            } else {
                Reply::Empty
            }
        });
        let held = awake::inhibit("", "Smoke", "testing").await.unwrap();
        assert_eq!(held, awake::Held::ScreenSaver(7));
        awake::uninhibit(held).await;
        assert_eq!(*inhibited.lock().unwrap(), ["Inhibit", "UnInhibit"]);

        // The portal, for a sandboxed app's notifications and for keeping awake.
        let (portal, portal_server) =
            serve_on("org.freedesktop.portal.Desktop", |message, calls| {
                let name = member(message);
                match name.as_str() {
                    "AddNotification" => {
                        type Args<'a> = (
                            &'a str,
                            std::collections::HashMap<&'a str, zvariant::Value<'a>>,
                        );
                        let body = message.body();
                        let (id, options): Args<'_> = body.deserialize().unwrap();
                        let mut keys: Vec<_> = options.keys().copied().collect();
                        keys.sort_unstable();
                        calls.lock().unwrap().push(format!("Add {id} {keys:?}"));
                        Reply::Empty
                    }
                    "RemoveNotification" => {
                        let id: String = message.body().deserialize().unwrap();
                        calls.lock().unwrap().push(format!("Remove {id}"));
                        Reply::Empty
                    }
                    "Inhibit" => {
                        let (window, flags, _): (
                            String,
                            u32,
                            std::collections::HashMap<String, zvariant::OwnedValue>,
                        ) = message.body().deserialize().unwrap();
                        calls
                            .lock()
                            .unwrap()
                            .push(format!("Inhibit {window:?} {flags}"));
                        Reply::Path("/org/freedesktop/portal/desktop/request/1_1/t1")
                    }
                    "Get" => Reply::Variant(4),
                    "GetAll" => Reply::Version(4),
                    "OpenDirectory" => {
                        let (_, fd, options): (
                            String,
                            zvariant::OwnedFd,
                            std::collections::HashMap<String, zvariant::OwnedValue>,
                        ) = message.body().deserialize().unwrap();
                        let raw = std::os::fd::AsRawFd::as_raw_fd(&fd);
                        let target = std::fs::read_link(format!("/proc/self/fd/{raw}")).unwrap();
                        // SAFETY: `raw` is open while `fd` lives.
                        let flags = unsafe { libc::fcntl(raw, libc::F_GETFL) };
                        calls.lock().unwrap().push(format!(
                            "OpenDirectory {} o_path={}",
                            target.display(),
                            flags & libc::O_PATH != 0
                        ));
                        let token = options
                            .get("handle_token")
                            .and_then(|token| String::try_from(token.try_clone().ok()?).ok())
                            .unwrap();
                        let sender = message.header().sender().unwrap().to_string();
                        let sender = sender.trim_start_matches(':').replace('.', "_");
                        Reply::Request(format!(
                            "/org/freedesktop/portal/desktop/request/{sender}/{token}"
                        ))
                    }
                    "Close" => {
                        let path = message
                            .header()
                            .path()
                            .map(|p| p.to_string())
                            .unwrap_or_default();
                        calls.lock().unwrap().push(format!("Close {path}"));
                        Reply::Empty
                    }
                    _ => Reply::Empty,
                }
            });
        let portal_backend = notify::Backend::Portal { version: 2 };
        notify::post(
            &connection,
            portal_backend,
            &note,
            "com.example.smoke",
            "Smoke",
        )
        .await
        .unwrap();
        notify::withdraw(&connection, portal_backend, &id)
            .await
            .unwrap();
        let held = awake::inhibit("x11:2a", "Smoke", "testing").await.unwrap();
        awake::uninhibit(held).await;
        assert_eq!(
            *portal.lock().unwrap(),
            [
                "Add n1 [\"body\", \"default-action\", \"priority\", \"sound\", \"title\"]",
                "Remove n1",
                "Inhibit \"x11:2a\" 8",
                "Close /org/freedesktop/portal/desktop/request/1_1/t1",
            ]
        );
        portal.lock().unwrap().clear();
        shown.lock().unwrap().clear();

        // The portal reports a click by the app's own id, with a reply's text.
        notify::post(
            &connection,
            portal_backend,
            &asked,
            "com.example.smoke",
            "Smoke",
        )
        .await
        .unwrap();
        assert_eq!(
            *portal.lock().unwrap(),
            ["Add n2 [\"buttons\", \"default-action\", \"priority\", \"title\"]"]
        );
        portal.lock().unwrap().clear();
        let reply = [zvariant::Value::from("On my way")];
        for from in [&spoofer, &portal_server] {
            from.emit_signal(
                None::<()>,
                bus::PORTAL_PATH,
                notify::PORTAL_INTERFACE,
                "ActionInvoked",
                &("n2", "reply", &reply[..]),
            )
            .await
            .unwrap();
        }
        assert_eq!(
            wait_for_activations(1).await,
            ["Notification n2 Some(\"reply\") Some(\"On my way\")"]
        );

        // A file manager that is slow to start still gets the request, and the portal is not
        // asked as well.
        reveal::reveal(connection.clone(), Path::new("/tmp/slow"), None)
            .await
            .unwrap();
        assert_eq!(*shown.lock().unwrap(), ["ShowItems [\"file:///tmp/slow\"]"]);
        assert!(portal.lock().unwrap().is_empty());

        // One that fails hands over to the portal, which gets an `O_PATH` handle, so a FIFO
        // without a writer is never opened.
        let dir = std::env::temp_dir().join(format!("ngpui-smoke-gone-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fifo = dir.join("pipe");
        let _ = std::fs::remove_file(&fifo);
        let name = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        // SAFETY: `name` is a NUL-terminated path that outlives the call.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let revealed = reveal::reveal(connection.clone(), &fifo, None).await;
        let _ = std::fs::remove_file(&fifo);
        let _ = std::fs::remove_dir(&dir);
        revealed.unwrap();
        let calls = portal.lock().unwrap().clone();
        assert_eq!(
            calls.last().map(String::as_str),
            Some(format!("OpenDirectory {} o_path=true", fifo.display()).as_str()),
            "{calls:?}"
        );
    });
}

#[test]
#[ignore = "needs a session bus: run under dbus-run-session"]
fn single_instance() {
    use crate::core::system::{Target, dbus_name, dbus_path};
    use crate::system::Instance;

    zbus::block_on(async {
        let first = bus::session().await.expect("a session bus");
        let second = zbus::Connection::session().await.unwrap();
        let (name, path) = (
            dbus_name("com.example.Smoke"),
            dbus_path("com.example.Smoke"),
        );
        take_activations();
        let link = Target::Url(url::Url::parse("fieldnotes://note/42").unwrap());
        let file = Target::File("/tmp/My Notes.fnote".into());
        assert_eq!(
            activation::claim_on(&first, &name, &path, &[]).await,
            Ok(Instance::Primary)
        );
        assert_eq!(
            activation::claim_on(&second, &name, &path, &[link, file]).await,
            Ok(Instance::Forwarded)
        );
        assert_eq!(
            activation::claim_on(&second, &name, &path, &[]).await,
            Ok(Instance::Forwarded)
        );
        assert_eq!(
            wait_for_activations(3).await,
            [
                "OpenUrls [\"fieldnotes://note/42\"]",
                "OpenFiles([\"/tmp/My Notes.fnote\"])",
                "Reopen",
            ]
        );
    });
}

#[test]
#[ignore = "needs a session bus with an unlocked Secret Service"]
fn secure_storage() {
    use crate::core::system::Secret;
    use futures_util::future::join_all;

    zbus::block_on(async {
        let service = "com.example.smoke.secure";
        let accounts: Vec<String> = (0..4).map(|n| format!("account-{n}")).collect();
        let saves =
            accounts.iter().map(|account| {
                let secret = Secret::from(account.as_bytes().to_vec());
                async move {
                    secret::save(service, account, &secret, "com.example.smoke", "Smoke").await
                }
            });
        for saved in join_all(saves).await {
            saved.unwrap();
        }
        for account in &accounts {
            let loaded = secret::load(service, account).await.unwrap().unwrap();
            assert_eq!(loaded.expose(), account.as_bytes());
        }
        let replaced = Secret::from(b"new".to_vec());
        secret::save(
            service,
            &accounts[0],
            &replaced,
            "com.example.smoke",
            "Smoke",
        )
        .await
        .unwrap();
        let loaded = secret::load(service, &accounts[0]).await.unwrap().unwrap();
        assert_eq!(loaded.expose(), b"new");
        for account in &accounts {
            assert!(secret::delete(service, account).await.unwrap());
            assert!(!secret::delete(service, account).await.unwrap());
            assert!(secret::load(service, account).await.unwrap().is_none());
        }
    });
}

#[test]
#[ignore = "needs a session bus with an unlocked Secret Service"]
fn secure_storage_blocks_on_other_threads() {
    use crate::core::system::Secret;

    let service = "com.example.smoke.blocking";
    let threads: Vec<_> = (0..4)
        .map(|n| {
            std::thread::spawn(move || {
                let account = format!("account-{n}");
                let secret = Secret::from(account.clone().into_bytes());
                super::secure_save_blocking(service, &account, &secret).unwrap();
                let loaded = super::secure_load_blocking(service, &account).unwrap();
                assert_eq!(loaded.unwrap().expose(), account.as_bytes());
                assert!(super::secure_delete_blocking(service, &account).unwrap());
                assert!(
                    super::secure_load_blocking(service, &account)
                        .unwrap()
                        .is_none()
                );
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
}

#[test]
#[ignore = "needs a session bus: run under dbus-run-session"]
fn tray() {
    use crate::core::system::{Tray, TrayEvent, TrayIcon, TrayMenuItem};

    zbus::block_on(async {
        let connection = bus::session().await.expect("a session bus");
        let watcher = serve("org.kde.StatusNotifierWatcher", |message, calls| {
            if member(message) == "RegisterStatusNotifierItem" {
                let service: String = message.body().deserialize().unwrap();
                calls.lock().unwrap().push(service);
            }
            Reply::Empty
        });

        let mut png = Vec::new();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let shown = Tray::new(TrayIcon::png(png))
            .tooltip("Smoke")
            .menu([
                TrayMenuItem::action("open", "Open_Smoke"),
                TrayMenuItem::separator(),
                TrayMenuItem::action("quit", "Quit"),
            ])
            .prepare()
            .unwrap();
        let (events, mut received) = futures_channel::mpsc::unbounded();
        let name = tray::item_name(std::process::id(), 99);
        tray::serve_and_register(&connection, &shown, events, &name)
            .await
            .expect("the item is served and registered");
        assert_eq!(*watcher.lock().unwrap(), std::slice::from_ref(&name));

        // What a host does: read the item, lay out its menu and click a row.
        let host = zbus::Connection::session().await.unwrap();
        let item = zbus::Proxy::new(
            &host,
            name.as_str(),
            "/StatusNotifierItem",
            "org.kde.StatusNotifierItem",
        )
        .await
        .unwrap();
        let pixmaps: Vec<(i32, i32, Vec<u8>)> = item.get_property("IconPixmap").await.unwrap();
        assert_eq!(pixmaps, [(2, 2, [255, 255, 0, 0].repeat(4))]);
        let tooltip: (String, Vec<(i32, i32, Vec<u8>)>, String, String) =
            item.get_property("ToolTip").await.unwrap();
        assert_eq!(tooltip.2, "Smoke");
        let menu_path: zvariant::OwnedObjectPath = item.get_property("Menu").await.unwrap();
        assert_eq!(menu_path.as_str(), "/MenuBar");

        let menu = zbus::Proxy::new(&host, name.as_str(), "/MenuBar", "com.canonical.dbusmenu")
            .await
            .unwrap();
        let (revision, layout): (u32, tray::Layout) = menu
            .call("GetLayout", &(0i32, -1i32, Vec::<String>::new()))
            .await
            .unwrap();
        assert_eq!(revision, 1);
        assert_eq!(layout, tray::layout(shown.menu_items()));
        let label: zvariant::OwnedValue = menu.call("GetProperty", &(1i32, "label")).await.unwrap();
        assert_eq!(String::try_from(label).unwrap(), "Open__Smoke");

        let () = menu
            .call(
                "Event",
                &(3i32, "clicked", zvariant::Value::from(0i32), 0u32),
            )
            .await
            .unwrap();
        let () = item.call("Activate", &(0i32, 0i32)).await.unwrap();
        assert_eq!(
            received.next().await,
            Some(TrayEvent::Action("quit".into()))
        );
        assert_eq!(received.next().await, Some(TrayEvent::Activated));

        tray::withdraw(&connection, &name).await;
        let names = zbus::fdo::DBusProxy::new(&host).await.unwrap();
        let owned = names
            .name_has_owner(name.as_str().try_into().unwrap())
            .await
            .unwrap();
        assert!(!owned, "the name is released");
    });
}
