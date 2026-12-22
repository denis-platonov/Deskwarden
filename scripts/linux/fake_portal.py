"""Plays the desktop's portals for check.sh: the first file asked for is the
first argument, the second a saved one, the third is cancelled, and the
screen's picture is the second argument."""

import sys

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

FILE, SCREEN = sys.argv[1], sys.argv[2]
CHOOSER = "org.freedesktop.portal.FileChooser"
SHOT = "org.freedesktop.portal.Screenshot"
PAGE = "org.freedesktop.portal.OpenURI"


def address(path):
    return GLib.filename_to_uri(path, None)


class Request(dbus.service.Object):
    @dbus.service.signal("org.freedesktop.portal.Request", signature="ua{sv}")
    def Response(self, ended, results):
        pass


class Portal(dbus.service.Object):
    asked = 0

    def answer(self, sender, options, ended, results):
        path = "/org/freedesktop/portal/desktop/request/%s/%s" % (sender[1:].replace(".", "_"), options["handle_token"])
        # As a fast desktop does: before the question's own reply.
        Request(bus, path).Response(ended, results)
        return dbus.ObjectPath(path)

    def choose(self, sender, options):
        self.asked += 1
        print(self.asked, dict(options), flush=True)
        if self.asked == 3:
            return self.answer(sender, options, 1, dbus.Dictionary({}, signature="sv"))
        return self.answer(sender, options, 0, {"uris": dbus.Array([address(FILE)], signature="s")})

    @dbus.service.method(CHOOSER, in_signature="ssa{sv}", out_signature="o", sender_keyword="sender")
    def OpenFile(self, parent, title, options, sender=None):
        return self.choose(sender, options)

    @dbus.service.method(CHOOSER, in_signature="ssa{sv}", out_signature="o", sender_keyword="sender")
    def SaveFile(self, parent, title, options, sender=None):
        return self.choose(sender, options)

    @dbus.service.method(SHOT, in_signature="sa{sv}", out_signature="o", sender_keyword="sender")
    def Screenshot(self, parent, options, sender=None):
        return self.answer(sender, options, 0, {"uri": address(SCREEN)})

    @dbus.service.method(PAGE, in_signature="ssa{sv}", out_signature="o", sender_keyword="sender")
    def OpenURI(self, parent, address, options, sender=None):
        print("opened", address, flush=True)
        return self.answer(sender, options, 0, dbus.Dictionary({}, signature="sv"))


dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
name = dbus.service.BusName("org.freedesktop.portal.Desktop", bus)
portal = Portal(bus, "/org/freedesktop/portal/desktop")
print("ready", flush=True)
GLib.MainLoop().run()
