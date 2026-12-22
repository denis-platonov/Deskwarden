// Puts a new copy of Deskwarden in the old one's place. `src/mac/update.rs` is
// its one caller, and `scripts/mac/touch-id.sh` builds it.
//
// The archive is Apple's own kind, which `scripts/mac/bundle.sh` makes: it
// keeps what a bundle needs kept and is unpacked here without starting
// another program. Its SHA-256 has been checked by then.

import AppKit
import AppleArchive
import Foundation
import Security
import System

private let notUnpacked: Int32 = -1
private let notOurs: Int32 = -2
private let notInstalled: Int32 = -3
private let notAllowed: Int32 = -4
private let notOpened: Int32 = -5

private func complain(_ what: String, _ error: Error? = nil) {
    let e = error.map { $0 as NSError }
    fputs("update: \(what) \(e.map { "\($0.domain) \($0.code)" } ?? "")\n", stderr)
}

private func unpack(_ archive: URL, into folder: URL) throws -> Bool {
    guard
        let file = ArchiveByteStream.fileStream(
            path: FilePath(archive.path), mode: .readOnly, options: [], permissions: FilePermissions(rawValue: 0o644))
    else { return false }
    defer { try? file.close() }
    guard let plain = ArchiveByteStream.decompressionStream(readingFrom: file) else { return false }
    defer { try? plain.close() }
    guard let entries = ArchiveStream.decodeStream(readingFrom: plain) else { return false }
    defer { try? entries.close() }
    guard let out = ArchiveStream.extractStream(extractingTo: FilePath(folder.path), flags: [.ignoreOperationNotPermitted])
    else { return false }
    defer { try? out.close() }
    _ = try ArchiveStream.process(readingFrom: entries, writingTo: out)
    return true
}

private func code(at app: URL) -> SecStaticCode? {
    var code: SecStaticCode?
    guard SecStaticCodeCreateWithPath(app as CFURL, [], &code) == errSecSuccess else { return nil }
    return code
}

private func team(of code: SecStaticCode) -> String? {
    var about: CFDictionary?
    guard SecCodeCopySigningInformation(code, SecCSFlags(rawValue: kSecCSSigningInformation), &about) == errSecSuccess
    else { return nil }
    return (about as? [String: Any])?[kSecCodeInfoTeamIdentifier as String] as? String
}

/// Whether `new` is whole, is the same app as `old`, and is the version that
/// was asked for. Once `old` is signed by a team, only that team's will do.
private func isOurs(_ new: URL, _ old: URL, _ version: String) -> Bool {
    guard let new = Bundle(url: new), let old = Bundle(url: old),
        let name = old.bundleIdentifier, new.bundleIdentifier == name,
        new.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String == version,
        let ours = code(at: old.bundleURL), let theirs = code(at: new.bundleURL)
    else { return false }
    let whole = SecCSFlags(rawValue: kSecCSStrictValidate | kSecCSCheckAllArchitectures | kSecCSCheckNestedCode)
    guard SecStaticCodeCheckValidity(theirs, whole, nil) == errSecSuccess else { return false }
    return team(of: ours).map { $0 == team(of: theirs) } ?? true
}

private func reopen(_ app: URL) -> Bool {
    final class Opened: @unchecked Sendable { var yes = false }
    let (opened, done) = (Opened(), DispatchSemaphore(value: 0))
    let how = NSWorkspace.OpenConfiguration()
    // This copy is still running, and quits once the other is up.
    how.createsNewApplicationInstance = true
    NSWorkspace.shared.openApplication(at: app, configuration: how) { running, error in
        if let error { complain("could not open", error) }
        opened.yes = running != nil
        done.signal()
    }
    return done.wait(timeout: .now() + 30) == .success && opened.yes
}

/// 0, or a negative number for what went wrong. Until the one step that swaps
/// the two, the old copy has not been touched. Blocks, so never on the
/// window's thread.
@_cdecl("deskwarden_replace_app")
public func replaceApp(
    _ archive: UnsafePointer<CChar>, _ app: UnsafePointer<CChar>, _ version: UnsafePointer<CChar>, _ open: Int32
) -> Int32 {
    let files = FileManager.default
    let app = URL(fileURLWithPath: String(cString: app))
    // Opened from its disk image, or from where macOS keeps a copy of a
    // download that has not been moved: neither can be replaced.
    if app.path.hasPrefix("/Volumes/") || app.path.contains("/AppTranslocation/") { return notInstalled }
    guard files.isWritableFile(atPath: app.deletingLastPathComponent().path) else { return notInstalled }
    let work: URL
    do {
        work = try files.url(for: .itemReplacementDirectory, in: .userDomainMask, appropriateFor: app, create: true)
    } catch {
        complain("nowhere to unpack", error)
        return notInstalled
    }
    defer { try? files.removeItem(at: work) }
    do {
        guard try unpack(URL(fileURLWithPath: String(cString: archive)), into: work) else {
            complain("not an archive")
            return notUnpacked
        }
    } catch {
        complain("could not unpack", error)
        return notUnpacked
    }
    let new = work.appendingPathComponent("Deskwarden.app")
    guard isOurs(new, app, String(cString: version)) else {
        complain("not the app that was asked for")
        return notOurs
    }
    do {
        _ = try files.replaceItemAt(app, withItemAt: new, options: .usingNewMetadataOnly)
    } catch {
        complain("could not replace", error)
        return notAllowed
    }
    return open == 0 || reopen(app) ? 0 : notOpened
}
