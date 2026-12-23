"""Plays a desktop's tray for check-tray.sh: says who puts an icon in it, and
what the icon and its menu are."""

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

NAME = "org.kde.StatusNotifierWatcher"


class Watcher(dbus.service.Object):
    @dbus.service.method(NAME, in_signature="s", sender_keyword="sender")
    def RegisterStatusNotifierItem(self, service, sender=None):
        GLib.idle_add(look, sender)

    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="ss", out_signature="v")
    def Get(self, interface, name):
        return True


def look(item):
    icon = dbus.Interface(bus.get_object(item, "/StatusNotifierItem"), "org.freedesktop.DBus.Properties")
    every = icon.GetAll("org.kde.StatusNotifierItem")
    print("item", item, every["Title"], every["Menu"], [(int(w), int(h), len(b)) for w, h, b in every["IconPixmap"]], flush=True)
    menu(item)
    bus.add_signal_receiver(lambda *_: menu(item), "LayoutUpdated", "com.canonical.dbusmenu", item)


def menu(item):
    rows = dbus.Interface(bus.get_object(item, "/MenuBar"), "com.canonical.dbusmenu")
    _, (_, _, all) = rows.GetLayout(0, -1, dbus.Array([], "s"))
    line = lambda row: "--" if "type" in row[1] else str(row[1]["label"]) + ("" if row[1]["enabled"] else " (off)")
    print("menu", " | ".join(line(row) for row in all), flush=True)


dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
name = dbus.service.BusName(NAME, bus)
Watcher(bus, "/StatusNotifierWatcher")
print("ready", flush=True)
GLib.MainLoop().run()
