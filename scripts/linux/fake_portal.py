#!/usr/bin/env python3
"""A minimal org.freedesktop.portal.Settings for headless screenshots.

usage: fake_portal.py light|dark

Owns org.freedesktop.portal.Desktop on the session bus and answers the appearance keys the
Linux backend reads, so a run under Xvfb gets a known color scheme, accent and contrast.
"""

import sys

from gi.repository import Gio, GLib

SCHEMES = {"dark": 1, "light": 2}
APPEARANCE = "org.freedesktop.appearance"
NODE = """<node><interface name="org.freedesktop.portal.Settings">
<method name="Read"><arg type="s" direction="in"/><arg type="s" direction="in"/>
<arg type="v" direction="out"/></method>
<method name="ReadOne"><arg type="s" direction="in"/><arg type="s" direction="in"/>
<arg type="v" direction="out"/></method>
<method name="ReadAll"><arg type="as" direction="in"/><arg type="a{sa{sv}}" direction="out"/></method>
<signal name="SettingChanged"><arg type="s"/><arg type="s"/><arg type="v"/></signal>
<property name="version" type="u" access="read"/>
</interface></node>"""


def values(scheme):
    return {
        (APPEARANCE, "color-scheme"): GLib.Variant("u", scheme),
        (APPEARANCE, "accent-color"): GLib.Variant("(ddd)", (0.208, 0.518, 0.894)),
        (APPEARANCE, "contrast"): GLib.Variant("u", 0),
    }


def serve(settings):
    def call(_conn, _sender, _path, _iface, method, params, invocation):
        if method in ("Read", "ReadOne"):
            value = settings.get(params.unpack())
            if value is None:
                invocation.return_dbus_error("org.freedesktop.portal.Error.NotFound", "not found")
            elif method == "Read":
                invocation.return_value(GLib.Variant("(v)", (GLib.Variant("v", value),)))
            else:
                invocation.return_value(GLib.Variant("(v)", (value,)))
            return
        out = {}
        for (namespace, key), value in settings.items():
            out.setdefault(namespace, {})[key] = value
        invocation.return_value(GLib.Variant("(a{sa{sv}})", (out,)))

    def prop(_conn, _sender, _path, _iface, _name):
        return GLib.Variant("u", 2)

    owned = False

    def acquired(conn, _name):
        nonlocal owned
        owned = True
        iface = Gio.DBusNodeInfo.new_for_xml(NODE).interfaces[0]
        conn.register_object("/org/freedesktop/portal/desktop", iface, call, prop, None)

    def lost(_conn, name):
        sys.exit(0 if owned else f"fake_portal: could not own {name}")

    Gio.bus_own_name(
        Gio.BusType.SESSION,
        "org.freedesktop.portal.Desktop",
        Gio.BusNameOwnerFlags.NONE,
        acquired,
        None,
        lost,
    )
    GLib.MainLoop().run()


if __name__ == "__main__":
    mode = sys.argv[1] if len(sys.argv) > 1 else ""
    if mode not in SCHEMES:
        sys.exit("usage: fake_portal.py light|dark")
    serve(values(SCHEMES[mode]))
