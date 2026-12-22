// Reading a QR code with a camera, for a one-time code. `src/mac/camera.rs`
// is its one caller, and `scripts/mac/touch-id.sh` builds it.
//
// The camera is on between `deskwarden_camera_open` and
// `deskwarden_camera_close`. Only the newest picture is held, in memory, and
// it goes with the camera. Nothing is written to disk and nothing is sent.

import AVFoundation
import CoreMedia
import Foundation

private let waiting: Int32 = 0
private let running: Int32 = 1
private let failed: Int32 = -1
private let notAllowed: Int32 = -2
private let noCamera: Int32 = -3
private let lost: Int32 = -4
private let unwatched: Int32 = -5

/// With nobody taking its pictures for this long, it turns itself off: the
/// window is hidden, covered or stuck.
private let patience: TimeInterval = 3

/// The widest picture handed over: enough to aim by.
private let widest = 640

private func cameras() -> [AVCaptureDevice] {
    var kinds: [AVCaptureDevice.DeviceType] = [.builtInWideAngleCamera]
    if #available(macOS 14.0, *) { kinds += [.external, .continuityCamera] } else { kinds += [.externalUnknown] }
    return AVCaptureDevice.DiscoverySession(deviceTypes: kinds, mediaType: .video, position: .unspecified).devices
}

private final class Camera: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate, AVCaptureMetadataOutputObjectsDelegate,
    @unchecked Sendable
{
    private let session = AVCaptureSession()
    /// Everything but the reading of what is held below happens here.
    private let queue = DispatchQueue(label: "deskwarden.camera")
    private let lock = NSLock()
    private var state = waiting
    private var closed = false
    private var code: String?
    private var picture: [UInt8] = []
    private var width = 0
    private var height = 0
    private var fresh = false
    private var count = 0
    private var taken = Date()

    private func become(_ state: Int32) { lock.withLock { if self.state >= 0 { self.state = state } } }

    /// Asks the user the first time, and returns at once either way. Where
    /// there is no camera, nobody is asked for one.
    func open(_ which: Int) {
        queue.async { cameras().isEmpty ? self.become(noCamera) : self.ask(which) }
    }

    private func ask(_ which: Int) {
        AVCaptureDevice.requestAccess(for: .video) { allowed in
            self.queue.async {
                // Closed while macOS was asking.
                if self.lock.withLock({ self.closed }) { return }
                guard allowed else { return self.become(notAllowed) }
                self.start(which)
            }
        }
    }

    private func start(_ which: Int) {
        let all = cameras()
        guard !all.isEmpty else { return become(noCamera) }
        lock.withLock { (count, taken) = (all.count, Date()) }
        let first = AVCaptureDevice.default(for: .video).flatMap { one in all.firstIndex { $0.uniqueID == one.uniqueID } } ?? 0
        let camera = all[(first + which) % all.count]
        let pictures = AVCaptureVideoDataOutput()
        let codes = AVCaptureMetadataOutput()
        guard let input = try? AVCaptureDeviceInput(device: camera), session.canAddInput(input) else { return become(failed) }
        session.beginConfiguration()
        session.addInput(input)
        guard session.canAddOutput(pictures), session.canAddOutput(codes) else {
            session.commitConfiguration()
            return become(failed)
        }
        pictures.videoSettings = [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA]
        pictures.alwaysDiscardsLateVideoFrames = true
        pictures.setSampleBufferDelegate(self, queue: queue)
        session.addOutput(pictures)
        session.addOutput(codes)
        guard codes.availableMetadataObjectTypes.contains(.qr) else {
            session.commitConfiguration()
            return become(failed)
        }
        codes.setMetadataObjectsDelegate(self, queue: queue)
        codes.metadataObjectTypes = [.qr]
        session.commitConfiguration()
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(gone), name: .AVCaptureSessionRuntimeError, object: session)
        center.addObserver(self, selector: #selector(gone), name: .AVCaptureDeviceWasDisconnected, object: camera)
        session.startRunning()
        become(session.isRunning ? running : failed)
    }

    @objc private func gone() { become(lost) }

    func close() {
        lock.withLock {
            closed = true
            code = nil
            picture = []
            fresh = false
        }
        queue.async {
            NotificationCenter.default.removeObserver(self)
            if self.session.isRunning { self.session.stopRunning() }
        }
    }

    func metadataOutput(_: AVCaptureMetadataOutput, didOutput found: [AVMetadataObject], from _: AVCaptureConnection) {
        let words = found.compactMap { ($0 as? AVMetadataMachineReadableCodeObject)?.stringValue }
        guard let word = words.first(where: { $0.lowercased().hasPrefix("otpauth:") }) ?? words.first else { return }
        lock.withLock { if !closed { code = word } }
    }

    func captureOutput(_: AVCaptureOutput, didOutput sample: CMSampleBuffer, from _: AVCaptureConnection) {
        if lock.withLock({ Date().timeIntervalSince(taken) > patience }) {
            become(unwatched)
            return close()
        }
        guard let buffer = CMSampleBufferGetImageBuffer(sample) else { return }
        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        guard let base = CVPixelBufferGetBaseAddress(buffer)?.assumingMemoryBound(to: UInt8.self) else { return }
        let (wide, high, row) = (CVPixelBufferGetWidth(buffer), CVPixelBufferGetHeight(buffer), CVPixelBufferGetBytesPerRow(buffer))
        let step = max(1, (max(wide, high) + widest - 1) / widest)
        let (w, h) = (wide / step, high / step)
        var small = [UInt8](repeating: 0, count: w * h * 3)
        small.withUnsafeMutableBufferPointer { to in
            for y in 0..<h {
                for x in 0..<w {
                    let from = base + y * step * row + x * step * 4
                    let at = (y * w + x) * 3
                    to[at] = from[2]
                    to[at + 1] = from[1]
                    to[at + 2] = from[0]
                }
            }
        }
        lock.withLock {
            if closed { return }
            (picture, width, height, fresh) = (small, w, h, true)
        }
    }

    /// See `deskwarden_camera_take`.
    func take(_ out: UnsafeMutablePointer<UInt8>, _ room: Int, _ size: UnsafeMutablePointer<Int32>) -> Int32 {
        lock.withLock {
            taken = Date()
            (size[0], size[1], size[2], size[3]) = (0, 0, 0, Int32(count))
            if let letters = code.map({ Array($0.utf8) }), letters.count <= room {
                for (i, letter) in letters.enumerated() { out[i] = letter }
                size[2] = Int32(letters.count)
                code = nil
            } else if fresh, picture.count <= room {
                picture.withUnsafeBufferPointer { out.update(from: $0.baseAddress!, count: $0.count) }
                (size[0], size[1]) = (Int32(width), Int32(height))
                fresh = false
            }
            return state
        }
    }
}

/// Turns a camera on: the usual one, or the `which`th after it. Returns at
/// once; `deskwarden_camera_take` says how it went.
@_cdecl("deskwarden_camera_open")
public func cameraOpen(_ which: Int32) -> UnsafeMutableRawPointer {
    let camera = Camera()
    camera.open(Int(which))
    return Unmanaged.passRetained(camera).toOpaque()
}

/// 0 while it starts, 1 while it runs, or a negative number for why not. A
/// code that has been read goes in `out`, its length in `size[2]`; else the
/// newest picture not yet taken, three bytes a pixel, `size[0]` by `size[1]`.
/// `size[3]` is how many cameras there are.
@_cdecl("deskwarden_camera_take")
public func cameraTake(
    _ camera: UnsafeMutableRawPointer, _ out: UnsafeMutablePointer<UInt8>, _ room: Int, _ size: UnsafeMutablePointer<Int32>
) -> Int32 {
    Unmanaged<Camera>.fromOpaque(camera).takeUnretainedValue().take(out, room, size)
}

/// Turns it off, and lets go of it. Not to be used again.
@_cdecl("deskwarden_camera_close")
public func cameraClose(_ camera: UnsafeMutableRawPointer) {
    Unmanaged<Camera>.fromOpaque(camera).takeRetainedValue().close()
}
