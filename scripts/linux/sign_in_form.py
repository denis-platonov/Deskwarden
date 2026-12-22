"""A made-up app with two boxes, for check-fill.sh. Says what is in them each
time that changes. `tk` and `gtk` look letters up in ways of their own."""

import sys


def say(name, password):
    print("%s|%s" % (name, password), flush=True)


if sys.argv[1] == "tk":
    import tkinter

    window = tkinter.Tk(className="Tkform")
    window.title("Sign in")
    boxes = [tkinter.Entry(window), tkinter.Entry(window, show="*")]
    for box in boxes:
        box.pack(padx=80, pady=30)
        box.bind("<KeyRelease>", lambda _: say(*[each.get() for each in boxes]))
    window.after(500, boxes[0].focus_force)
    window.mainloop()
else:
    import gi

    gi.require_version("Gtk", "3.0")
    from gi.repository import GLib, Gtk

    GLib.set_prgname("gtkform")
    window = Gtk.Window(title="Sign in")
    column = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=30, margin=60)
    boxes = [Gtk.Entry(), Gtk.Entry(visibility=False)]
    for box in boxes:
        column.add(box)
        box.connect("changed", lambda _: say(*[each.get_text() for each in boxes]))
    window.add(column)
    window.show_all()
    Gtk.main()
