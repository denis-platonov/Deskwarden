// Touch ID for Deskwarden: the one part of the Mac app that has to be Swift,
// because Apple offers the Secure Enclave without a paid developer account
// only through CryptoKit. `src/mac/touch.rs` is its one caller, and
// `scripts/mac/touch-id.sh` builds it.
//
// Wrapping makes a new key inside the Secure Enclave, which the enclave will
// use only after a fingerprint it knows now: adding or removing one ends the
// key. What is returned is the enclave's own encrypted copy of that key, which
// no other Mac can use, and the secret sealed to its public half. Wrapping
// therefore asks nobody anything, and unwrapping asks for a finger.

import CryptoKit
import Foundation
import LocalAuthentication
import Security

private let magic = Data("DWTI1".utf8)
private let purpose = Data("deskwarden touch id 1".utf8)
/// An uncompressed P-256 public key.
private let publicLength = 65

private let failed = -1
private let cancelled = -2

private func complain(_ what: String, _ error: Error) {
    let e = error as NSError
    fputs("Touch ID: \(what): \(e.domain) \(e.code)\n", stderr)
}

/// Whether the person at the keyboard ended it, rather than something failing.
private func wasCancelled(_ error: Error) -> Bool {
    var next: NSError? = error as NSError
    while let e = next {
        if e.domain == LAError.errorDomain {
            let ends: [LAError.Code] = [.userCancel, .systemCancel, .appCancel, .userFallback]
            return ends.contains { $0.rawValue == e.code }
        }
        next = e.userInfo[NSUnderlyingErrorKey] as? NSError
    }
    return false
}

private func sealingKey(_ shared: SharedSecret, _ ephemeral: Data, _ enclave: Data) -> SymmetricKey {
    shared.hkdfDerivedSymmetricKey(
        using: SHA256.self, salt: ephemeral + enclave, sharedInfo: purpose, outputByteCount: 32)
}

private func give(_ data: Data, _ out: UnsafeMutablePointer<UInt8>, _ room: Int) -> Int {
    guard data.count <= room else { return failed }
    data.copyBytes(to: out, count: data.count)
    return data.count
}

/// 1 when this Mac has a Secure Enclave.
@_cdecl("deskwarden_touch_enclave")
public func touchEnclave() -> Int32 {
    SecureEnclave.isAvailable ? 1 : 0
}

/// 1 when a finger can be asked for now: there is a sensor, a fingerprint is
/// enrolled, and it is not locked out or behind a closed lid.
@_cdecl("deskwarden_touch_ready")
public func touchReady() -> Int32 {
    guard SecureEnclave.isAvailable else { return 0 }
    return LAContext().canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil) ? 1 : 0
}

/// Seals `secret` into `out` and returns the length, or a negative number.
/// `guarded` 0 leaves the fingerprint out, for the check CI can run.
@_cdecl("deskwarden_touch_wrap")
public func touchWrap(
    _ secret: UnsafePointer<UInt8>, _ length: Int, _ guarded: Int32,
    _ out: UnsafeMutablePointer<UInt8>, _ room: Int
) -> Int {
    do {
        let flags: SecAccessControlCreateFlags = guarded == 0 ? [.privateKeyUsage] : [.privateKeyUsage, .biometryCurrentSet]
        var refusal: Unmanaged<CFError>?
        guard let access = SecAccessControlCreateWithFlags(
            nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly, flags, &refusal)
        else {
            if let error = refusal?.takeRetainedValue() { complain("no access control", error) }
            return failed
        }
        let key = try SecureEnclave.P256.KeyAgreement.PrivateKey(accessControl: access)
        let ephemeral = P256.KeyAgreement.PrivateKey()
        let ours = ephemeral.publicKey.x963Representation
        let shared = try ephemeral.sharedSecretFromKeyAgreement(with: key.publicKey)
        let kept = key.dataRepresentation
        guard let size = UInt16(exactly: kept.count) else { return failed }
        var record = magic
        record.append(UInt8(size >> 8))
        record.append(UInt8(size & 0xff))
        record.append(kept)
        record.append(ours)
        let box = try ChaChaPoly.seal(
            UnsafeRawBufferPointer(start: secret, count: length),
            using: sealingKey(shared, ours, key.publicKey.x963Representation), authenticating: record)
        record.append(box.combined)
        return give(record, out, room)
    } catch {
        complain("could not seal", error)
        return failed
    }
}

/// Asks for a finger, saying `reason`, and opens what `touchWrap` made.
/// Blocks until it is answered, so never on the window's thread.
@_cdecl("deskwarden_touch_unwrap")
public func touchUnwrap(
    _ sealed: UnsafePointer<UInt8>, _ length: Int, _ reason: UnsafePointer<CChar>,
    _ out: UnsafeMutablePointer<UInt8>, _ room: Int
) -> Int {
    let record = Data(bytes: sealed, count: length)
    let head = magic.count + 2
    guard record.count > head, record.prefix(magic.count) == magic else { return failed }
    let size = Int(record[magic.count]) << 8 | Int(record[magic.count + 1])
    let body = head + size + publicLength
    guard record.count > body else { return failed }
    let ours = record.subdata(in: (head + size)..<body)
    do {
        let asking = LAContext()
        asking.localizedReason = String(cString: reason)
        let key = try SecureEnclave.P256.KeyAgreement.PrivateKey(
            dataRepresentation: record.subdata(in: head..<(head + size)), authenticationContext: asking)
        let shared = try key.sharedSecretFromKeyAgreement(with: P256.KeyAgreement.PublicKey(x963Representation: ours))
        var opened = try ChaChaPoly.open(
            ChaChaPoly.SealedBox(combined: record.subdata(in: body..<record.count)),
            using: sealingKey(shared, ours, key.publicKey.x963Representation),
            authenticating: record.subdata(in: 0..<body))
        defer { opened.resetBytes(in: 0..<opened.count) }
        return give(opened, out, room)
    } catch {
        complain("could not open", error)
        return wasCancelled(error) ? cancelled : failed
    }
}
