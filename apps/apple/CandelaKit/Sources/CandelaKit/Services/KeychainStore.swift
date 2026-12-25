import Foundation
import Security
import CandelaCore

/// Keeps the refresh token in the Keychain, one item per server. Only this
/// device sees it (`ThisDeviceOnly`), and it is readable after the first unlock
/// so a session can resume in the background.
public final class KeychainStore: SecretStore, @unchecked Sendable {
    private let service = "app.candela.refresh-token"

    public init() {}

    private func query(_ server: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: service,
         kSecAttrAccount as String: server]
    }

    public func load(server: String) throws -> String? {
        var q = query(server)
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        let status = SecItemCopyMatching(q as CFDictionary, &item)
        switch status {
        case errSecSuccess:
            guard let data = item as? Data else { return nil }
            return String(data: data, encoding: .utf8)
        case errSecItemNotFound:
            return nil
        default:
            throw StoreError.Failed(message: Self.message(status))
        }
    }

    public func save(server: String, token: String) throws {
        let data = Data(token.utf8)
        let update = [kSecValueData as String: data]
        var status = SecItemUpdate(query(server) as CFDictionary, update as CFDictionary)
        if status == errSecItemNotFound {
            var add = query(server)
            add[kSecValueData as String] = data
            add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            status = SecItemAdd(add as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw StoreError.Failed(message: Self.message(status)) }
    }

    public func clear(server: String) throws {
        let status = SecItemDelete(query(server) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw StoreError.Failed(message: Self.message(status))
        }
    }

    private static func message(_ status: OSStatus) -> String {
        (SecCopyErrorMessageString(status, nil) as String?) ?? "Keychain error \(status)"
    }
}
