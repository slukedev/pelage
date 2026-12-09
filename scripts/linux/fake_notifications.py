#!/usr/bin/env python3
"""A minimal org.freedesktop.Notifications server that clicks for you, for headless runs.

usage: fake_notifications.py [ACTION [SECONDS]]

Owns org.freedesktop.Notifications on the session bus, offers the `actions` capability and
answers each Notify with a new id. With ACTION, it emits ActionInvoked for that action SECONDS
(default 1) after a notification that offers it arrives, as a user's click would. ACTION may be
`default`, a click on the notification itself. Prints one line per call, without the text the
app sent.
"""

import sys

from gi.repository import Gio, GLib

NODE = """<node><interface name="org.freedesktop.Notifications">
<method name="GetCapabilities"><arg type="as" direction="out"/></method>
<method name="Notify"><arg type="s" direction="in"/><arg type="u" direction="in"/>
<arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/>
<arg type="as" direction="in"/><arg type="a{sv}" direction="in"/><arg type="i" direction="in"/>
<arg type="u" direction="out"/></method>
<method name="CloseNotification"><arg type="u" direction="in"/></method>
<method name="GetServerInformation"><arg type="s" direction="out"/><arg type="s" direction="out"/>
<arg type="s" direction="out"/><arg type="s" direction="out"/></method>
<signal name="ActionInvoked"><arg type="u"/><arg type="s"/></signal>
<signal name="NotificationClosed"><arg type="u"/><arg type="u"/></signal>
</interface></node>"""
PATH = "/org/freedesktop/Notifications"
INTERFACE = "org.freedesktop.Notifications"


def main():
    click = sys.argv[1] if len(sys.argv) > 1 else None
    delay = float(sys.argv[2]) if len(sys.argv) > 2 else 1.0
    next_id = 0
    connection = None

    def emit(signal, args):
        connection.emit_signal(None, PATH, INTERFACE, signal, args)
        print(f"{signal} {args.unpack()}", flush=True)
        return GLib.SOURCE_REMOVE

    def call(_conn, _sender, _path, _iface, method, params, invocation):
        nonlocal next_id
        if method == "GetCapabilities":
            invocation.return_value(GLib.Variant("(as)", (["body", "body-markup", "actions"],)))
        elif method == "GetServerInformation":
            invocation.return_value(GLib.Variant("(ssss)", ("fake", "pelage", "1", "1.2")))
        elif method == "Notify":
            app, replaces, _icon, _summary, _body, actions, _hints, _timeout = params.unpack()
            next_id += 1
            server_id = replaces or next_id
            ids = actions[0::2]
            print(f"Notify app={app} id={server_id} actions={ids}", flush=True)
            invocation.return_value(GLib.Variant("(u)", (server_id,)))
            if click in ids:
                args = GLib.Variant("(us)", (server_id, click))
                GLib.timeout_add(int(delay * 1000), emit, "ActionInvoked", args)
        elif method == "CloseNotification":
            (server_id,) = params.unpack()
            invocation.return_value(None)
            emit("NotificationClosed", GLib.Variant("(uu)", (server_id, 3)))

    def acquired(conn, _name):
        nonlocal connection
        connection = conn
        iface = Gio.DBusNodeInfo.new_for_xml(NODE).interfaces[0]
        conn.register_object(PATH, iface, call, None, None)

    def lost(_conn, _name):
        print("fake_notifications: org.freedesktop.Notifications is taken", file=sys.stderr)
        sys.exit(1)

    Gio.bus_own_name(
        Gio.BusType.SESSION,
        "org.freedesktop.Notifications",
        Gio.BusNameOwnerFlags.NONE,
        None,
        acquired,
        lost,
    )
    GLib.MainLoop().run()


if __name__ == "__main__":
    main()
