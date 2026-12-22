// A made-up sign-in window for check-boxes.sh, awkward on purpose: a search box
// comes first, the username holds an old name, and the keyboard starts in the
// password. It writes what it holds, as its own code is told of it, to the file
// named by its first argument. With `full` after it, it takes the whole screen.

import AppKit

final class SignIn: NSObject, NSApplicationDelegate, NSTextFieldDelegate {
    let search = NSSearchField()
    let name = NSTextField(string: "old name")
    let password = NSSecureTextField()
    let button = NSButton(title: "Sign in", target: nil, action: nil)
    var told: Set<String> = []
    var window: NSWindow!

    func applicationDidFinishLaunching(_: Notification) {
        window = NSWindow(contentRect: NSRect(x: 200, y: 300, width: 400, height: 220),
                          styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
        window.title = "Sign in"
        button.isEnabled = false
        let rows: [NSControl] = [search, name, password, button]
        for (index, row) in rows.enumerated() {
            row.frame = NSRect(x: 40, y: 170 - index * 45, width: 320, height: 26)
            window.contentView!.addSubview(row)
        }
        for field in [search, name, password] { field.delegate = self }
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(password)
        NSApp.activate(ignoringOtherApps: true)
        if CommandLine.arguments.contains("full") {
            window.collectionBehavior = [.fullScreenPrimary]
            window.toggleFullScreen(nil)
        }
        write()
    }

    func controlTextDidChange(_ note: Notification) {
        if note.object as AnyObject === name { told.insert("name") }
        if note.object as AnyObject === password { told.insert("password") }
        button.isEnabled = told.count == 2
        write()
    }

    func write() {
        let words = [search.stringValue, name.stringValue, password.stringValue, button.isEnabled ? "on" : "off"]
        try? words.joined(separator: "|").write(toFile: CommandLine.arguments[1], atomically: true, encoding: .utf8)
    }
}

let app = NSApplication.shared
let signIn = SignIn()
app.delegate = signIn
app.setActivationPolicy(.regular)
app.run()
