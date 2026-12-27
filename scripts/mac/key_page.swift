// Opens the page of the user's server that asks a security key, in the
// window macOS has for signing in, and hands back the address it returns to.
// `src/mac/key_page.rs` is its one caller, always on the main thread, and
// `scripts/mac/touch-id.sh` builds it.
//
// That address is ours for as long as the window is open and no longer:
// nothing is registered, and no other app is asked to open it.

import AppKit
import AuthenticationServices

private final class KeyPage: NSObject, ASWebAuthenticationPresentationContextProviding {
    static var open: KeyPage?

    var session: ASWebAuthenticationSession?
    /// Empty when the user closed the window.
    var came: String?

    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        NSApp.keyWindow ?? NSApp.windows.first ?? ASPresentationAnchor()
    }
}

/// Closes the page that is open, if one is, and opens `address`.
@_cdecl("deskwarden_key_open")
public func deskwardenKeyOpen(_ address: UnsafePointer<CChar>) -> Bool {
    guard let url = URL(string: String(cString: address)) else { return false }
    KeyPage.open?.session?.cancel()
    let page = KeyPage()
    page.session = ASWebAuthenticationSession(url: url, callbackURLScheme: "bitwarden") { back, _ in
        page.came = back?.absoluteString ?? ""
    }
    page.session?.presentationContextProvider = page
    // Asks nothing of the browser's cookies, so macOS does not ask the user.
    page.session?.prefersEphemeralWebBrowserSession = true
    KeyPage.open = page
    return page.session?.start() ?? false
}

/// The length of what the page came back with, copied to `out`: 0 when the
/// user closed it, -1 while it is still open.
@_cdecl("deskwarden_key_take")
public func deskwardenKeyTake(_ out: UnsafeMutablePointer<UInt8>, _ room: Int) -> Int {
    guard let page = KeyPage.open, let came = page.came else { return -1 }
    KeyPage.open = nil
    let bytes = Array(came.utf8)
    guard bytes.count <= room else { return 0 }
    out.update(from: bytes, count: bytes.count)
    return bytes.count
}
