import Foundation
import LocalAuthentication
import Security

/// Secrets in the iOS Keychain, on this device only.
///
/// Protected ones are handed out after Face ID, Touch ID or the passcode, and
/// iOS deletes them when the passcode is removed. A device without a passcode
/// cannot hold such an item. It gets an ordinary one, and only after the person
/// agreed to that on the sign-in screen.
///
/// Adapted from Proton Read. See NOTICE.md.
final class KeychainSecretStore: SecretStore, @unchecked Sendable {
    private let service = "io.narl.protonsift"
    private let lock = NSLock()
    private var context = LAContext()
    private var withoutPasscode = false

    static var deviceHasPasscode: Bool {
        LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: nil)
    }

    /// Set by the person, for a device without a passcode.
    var allowWithoutPasscode: Bool {
        get { lock.withLock { withoutPasscode } }
        set { lock.withLock { withoutPasscode = newValue } }
    }

    /// Ask again next time. Without this, one answer would last as long as the
    /// process.
    func forgetPresence() {
        lock.withLock {
            context.invalidate()
            context = LAContext()
        }
    }

    private func query(_ name: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: name,
        ]
    }

    func get(name: String, protected: Bool) throws -> String? {
        var item = query(name)
        item[kSecReturnData as String] = true
        item[kSecMatchLimit as String] = kSecMatchLimitOne
        // Both protected secrets are read with one question.
        if protected { item[kSecUseAuthenticationContext as String] = lock.withLock { context } }
        var result: CFTypeRef?
        let status = SecItemCopyMatching(item as CFDictionary, &result)
        switch status {
        case errSecSuccess:
            return (result as? Data).flatMap { String(data: $0, encoding: .utf8) }
        case errSecItemNotFound:
            return nil
        case errSecUserCanceled, errSecAuthFailed:
            forgetPresence()
            throw SiftError.Failed(detail: "Not unlocked.")
        default:
            throw failure(status)
        }
    }

    func set(name: String, value: String, protected: Bool) throws {
        let data = Data(value.utf8)
        if !protected {
            // In place, so that a renewed session is never missing in between.
            let update = SecItemUpdate(query(name) as CFDictionary, [kSecValueData as String: data] as CFDictionary)
            if update == errSecSuccess { return }
            guard update == errSecItemNotFound else { throw failure(update) }
        }
        // Protected ones are replaced: an update would keep the old item's
        // protection, and ask for presence.
        try delete(name: name, protected: protected)
        var item = query(name)
        item[kSecValueData as String] = data
        if protected && Self.deviceHasPasscode {
            guard let access = SecAccessControlCreateWithFlags(
                nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly, .userPresence, nil)
            else { throw failure(errSecParam) }
            item[kSecAttrAccessControl as String] = access
        } else {
            guard !protected || allowWithoutPasscode else {
                throw SiftError.Failed(detail: "Set a passcode on this device first.")
            }
            item[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        }
        let status = SecItemAdd(item as CFDictionary, nil)
        guard status == errSecSuccess else { throw failure(status) }
    }

    func delete(name: String, protected: Bool) throws {
        let status = SecItemDelete(query(name) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else { throw failure(status) }
    }

    private func failure(_ status: OSStatus) -> SiftError {
        .Failed(detail: "The keychain did not answer (\(status)). Try again.")
    }
}
