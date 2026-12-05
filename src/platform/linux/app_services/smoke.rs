//! Runs the services against a real session bus with stand-in servers. Ignored by default, as
//! it needs a bus of its own:
//!
//! ```sh
//! dbus-run-session -- cargo test --lib linux::app_services::smoke -- --ignored --test-threads 1
//! ```

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use ashpd::zbus::{self, MessageStream, message::Type, zvariant};
use futures_util::StreamExt;

use super::{awake, badge, bus, notify, reveal, secret};
use crate::core::system::{Notification, NotificationId, SystemError};

type Calls = Arc<Mutex<Vec<String>>>;

/// What a stand-in server answers.
enum Reply {
    Empty,
    U32(u32),
    Strings(Vec<&'static str>),
    Path(&'static str),
}

/// Owns `name` on a connection of its own and answers each method call with `answer`, which
/// records what it saw.
fn serve(
    name: &'static str,
    answer: impl Fn(&zbus::Message, &Calls) -> Reply + Send + 'static,
) -> Calls {
    let calls: Calls = Arc::default();
    let seen = Arc::clone(&calls);
    let (ready, started) = std::sync::mpsc::channel();
    thread::spawn(move || {
        zbus::block_on(async move {
            let connection = zbus::Connection::session().await.unwrap();
            connection.request_name(name).await.unwrap();
            let mut stream = MessageStream::from(&connection);
            ready.send(()).unwrap();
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
                }
            }
        });
    });
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    calls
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
        assert!(matches!(
            secret::load("com.example.smoke", "ana").await,
            Err(SystemError::Unavailable(_))
        ));
        badge::update(&connection, "com.example.smoke", Some(3))
            .await
            .expect("a signal is sent");

        // A notification server that takes markup.
        let calls = serve("org.freedesktop.Notifications", |message, calls| {
            let name = member(message);
            match name.as_str() {
                "GetCapabilities" => Reply::Strings(vec!["body", "body-markup"]),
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
                        "Notify {} replaces={} {:?} {:?} sound={}",
                        args.0,
                        args.1,
                        args.3,
                        args.4,
                        !args.6.contains_key("suppress-sound")
                    ));
                    Reply::U32(42)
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
        assert_eq!(backend, notify::Backend::Server { markup: true });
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
                "Notify Smoke replaces=0 \"Hi\" \"From &lt;Ana&gt;\\nTom &amp; Jerry\" sound=false",
                "Notify Smoke replaces=42 \"Hi\" \"From &lt;Ana&gt;\\nTom &amp; Jerry\" sound=false",
                "Close 42",
            ]
        );

        // A file manager.
        let shown = serve("org.freedesktop.FileManager1", |message, calls| {
            let (uris, _): (Vec<String>, String) = message.body().deserialize().unwrap();
            calls
                .lock()
                .unwrap()
                .push(format!("{} {uris:?}", member(message)));
            Reply::Empty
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
        let portal = serve("org.freedesktop.portal.Desktop", |message, calls| {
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
                "Add n1 [\"body\", \"priority\", \"sound\", \"title\"]",
                "Remove n1",
                "Inhibit \"x11:2a\" 8",
                "Close /org/freedesktop/portal/desktop/request/1_1/t1",
            ]
        );
    });
}
