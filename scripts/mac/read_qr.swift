// Reading a QR code off the screens or out of a picture, for a one-time code.
// `src/mac/qr.rs` is its one caller, and `scripts/mac/touch-id.sh` builds it.
//
// A picture of a screen is looked at in memory and let go of. Nothing is
// written to disk and nothing is sent.

import CoreGraphics
import CoreImage
import Foundation
import ScreenCaptureKit

private let failed = -1
private let notAllowed = -2
private let tooOld = -3
private let notAPicture = -4

/// No screen, and no phone's photograph, is larger.
private let mostPixels: CGFloat = 134_000_000

/// Every code in `picture`, by what it says.
private func codes(in picture: CIImage) -> [String] {
    let context = CIContext(options: [.cacheIntermediates: false])
    let options = [CIDetectorAccuracy: CIDetectorAccuracyHigh]
    guard let detector = CIDetector(ofType: CIDetectorTypeQRCode, context: context, options: options) else { return [] }
    let read = { (image: CIImage) in detector.features(in: image).compactMap { ($0 as? CIQRCodeFeature)?.messageString } }
    let found = read(picture)
    let size = picture.extent
    // A code drawn small is found once its squares are larger.
    guard found.isEmpty, size.width * size.height * 9 <= mostPixels else { return found }
    return read(picture.samplingNearest().transformed(by: CGAffineTransform(scaleX: 3, y: 3)))
}

/// Writes each code into `out` as its length in four bytes, lowest first, and
/// its letters. Returns how many bytes that took.
private func give(_ codes: [String], _ out: UnsafeMutablePointer<UInt8>, _ room: Int) -> Int {
    var at = 0
    for code in Set(codes) {
        let letters = Array(code.utf8)
        guard at + 4 + letters.count <= room else { return failed }
        for shift in 0..<4 { out[at + shift] = UInt8((letters.count >> (8 * shift)) & 0xff) }
        for (i, letter) in letters.enumerated() { out[at + 4 + i] = letter }
        at += 4 + letters.count
    }
    return at
}

/// Filled in by macOS on a thread of its own, and read once it says so.
private final class Answer<T>: @unchecked Sendable {
    private let done = DispatchSemaphore(value: 0)
    private let lock = NSLock()
    private var value: T?

    func give(_ value: T?, _ error: Error?) {
        if let error = error as NSError? { fputs("QR: \(error.domain) \(error.code)\n", stderr) }
        lock.withLock { self.value = value }
        done.signal()
    }

    func wait() -> T? {
        guard done.wait(timeout: .now() + 10) == .success else { return nil }
        return lock.withLock { value }
    }
}

/// Reads the codes on every screen, as if this app's own windows were not
/// there. Blocks for as long as the pictures take, so never on the window's
/// thread. The first time, macOS asks the user whether this app may.
@_cdecl("deskwarden_qr_screens")
public func qrScreens(_ out: UnsafeMutablePointer<UInt8>, _ room: Int) -> Int {
    guard #available(macOS 14.0, *) else { return tooOld }
    guard CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess() else { return notAllowed }
    let sharing = Answer<SCShareableContent>()
    SCShareableContent.getExcludingDesktopWindows(false, onScreenWindowsOnly: true) { sharing.give($0, $1) }
    guard let content = sharing.wait() else { return failed }
    let ours = content.applications.filter { $0.processID == getpid() }
    var found: [String] = []
    var seen = 0
    for display in content.displays {
        let filter = SCContentFilter(display: display, excludingApplications: ours, exceptingWindows: [])
        let settings = SCStreamConfiguration()
        settings.width = Int(filter.contentRect.width * CGFloat(filter.pointPixelScale))
        settings.height = Int(filter.contentRect.height * CGFloat(filter.pointPixelScale))
        settings.showsCursor = false
        let taken = Answer<CGImage>()
        SCScreenshotManager.captureImage(contentFilter: filter, configuration: settings) { taken.give($0, $1) }
        guard let picture = taken.wait() else { continue }
        seen += 1
        found += autoreleasepool { codes(in: CIImage(cgImage: picture)) }
    }
    return seen == 0 ? failed : give(found, out, room)
}

/// Reads the codes in the picture at `path`.
@_cdecl("deskwarden_qr_file")
public func qrFile(_ path: UnsafePointer<CChar>, _ out: UnsafeMutablePointer<UInt8>, _ room: Int) -> Int {
    autoreleasepool {
        guard let picture = CIImage(contentsOf: URL(fileURLWithPath: String(cString: path))) else { return notAPicture }
        guard picture.extent.width * picture.extent.height <= mostPixels else { return notAPicture }
        return give(codes(in: picture), out, room)
    }
}
