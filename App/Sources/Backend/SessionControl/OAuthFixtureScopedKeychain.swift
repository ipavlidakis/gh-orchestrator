#if OAUTH_KEYCHAIN_PROOF || RUST_BACKEND_FIXTURE_APP
import Darwin
import Foundation
import Security

enum ProofFailure: Error {
    case usage
    case unsafeDirectory
    case ownerBusy
    case operation(String, OSStatus)
    case unexpectedResult(String)
}

/// Held from before the first Security call until the worker has finished.
final class FixtureOwner: @unchecked Sendable {
    let directory: URL
    private let lock: Int32

    init(directory path: String, scratch scratchPath: String, artifacts artifactsPath: String) throws {
        let directory = URL(fileURLWithPath: path, isDirectory: true).resolvingSymlinksInPath()
        let scratch = URL(fileURLWithPath: scratchPath, isDirectory: true).resolvingSymlinksInPath()
        let artifacts = URL(fileURLWithPath: artifactsPath, isDirectory: true).resolvingSymlinksInPath()
        var metadata = stat()
        guard directory.path == path, directory.deletingLastPathComponent().path == scratch.path,
              directory.path.hasPrefix(artifacts.path + "/"), !path.contains("/Library/Keychains/"),
              directory.lastPathComponent.hasPrefix("oauth-keychain-proof-"),
              lstat(directory.path, &metadata) == 0,
              metadata.st_mode & S_IFMT == S_IFDIR, metadata.st_uid == geteuid(),
              metadata.st_mode & 0o077 == 0
        else { throw ProofFailure.unsafeDirectory }

        let lock = open(
            directory.appendingPathComponent("owner.lock").path,
            O_RDWR | O_CREAT | O_NOFOLLOW | O_CLOEXEC, 0o600
        )
        guard lock >= 0 else { throw ProofFailure.unsafeDirectory }
        do {
            guard fstat(lock, &metadata) == 0, metadata.st_mode & S_IFMT == S_IFREG,
                  metadata.st_uid == geteuid(), metadata.st_mode & 0o077 == 0, metadata.st_nlink == 1
            else { throw ProofFailure.unsafeDirectory }
            if flock(lock, LOCK_EX | LOCK_NB) != 0 {
                if errno == EWOULDBLOCK { throw ProofFailure.ownerBusy }
                throw ProofFailure.unsafeDirectory
            }
        } catch {
            close(lock)
            throw error
        }
        self.lock = lock
        self.directory = directory
    }

    deinit { close(lock) }
}

/// Each worker calls this adapter synchronously while holding the directory lock.
final class ScopedKeychain: FixturePublicationStore, @unchecked Sendable {
    enum Slot: String {
        case primary
        case decoy
    }

    private let keychain: SecKeychain
    private let owner: FixtureOwner

    init(in owner: FixtureOwner, slot: Slot, password: String, create: Bool) throws {
        let path = owner.directory.appendingPathComponent("\(slot.rawValue).keychain").path
        var metadata = stat()
        let exists = lstat(path, &metadata) == 0
        if create {
            guard !exists, errno == ENOENT else { throw ProofFailure.unsafeDirectory }
        } else {
            guard exists, metadata.st_mode & S_IFMT == S_IFREG,
                  metadata.st_uid == geteuid(), metadata.st_nlink == 1,
                  metadata.st_mode & 0o077 == 0
            else { throw ProofFailure.unsafeDirectory }
        }

        var reference: SecKeychain?
        let passwordBytes = Array(password.utf8)
        if create {
            try passwordBytes.withUnsafeBytes {
                try Self.requireSuccess(SecKeychainCreate(
                    path, UInt32($0.count), $0.baseAddress, false, nil, &reference
                ), "create")
            }
        } else {
            try Self.requireSuccess(SecKeychainOpen(path, &reference), "open")
        }
        guard let reference else { throw ProofFailure.unexpectedResult("keychain-reference") }
        var pathBuffer = [CChar](repeating: 0, count: Int(PATH_MAX))
        var pathLength = UInt32(pathBuffer.count)
        try Self.requireSuccess(SecKeychainGetPath(reference, &pathLength, &pathBuffer), "path")
        let openedPath = String(decoding: pathBuffer.prefix { $0 != 0 }.map(UInt8.init(bitPattern:)), as: UTF8.self)
        guard openedPath == path else { throw ProofFailure.unsafeDirectory }

        try passwordBytes.withUnsafeBytes {
            try Self.requireSuccess(SecKeychainUnlock(reference, UInt32($0.count), $0.baseAddress, true), "unlock")
        }
        keychain = reference
        self.owner = owner
    }

    func readData(service: String, account: String) throws -> Data? {
        let scope = scopedQuery(service: service, account: account)
        var matches = scope
        matches[kSecReturnPersistentRef as String] = true
        matches[kSecMatchLimit as String] = kSecMatchLimitAll
        var references: CFTypeRef?
        let matchStatus = SecItemCopyMatching(matches as CFDictionary, &references)
        if matchStatus == errSecItemNotFound { return nil }
        try Self.requireSuccess(matchStatus, "match")
        guard let items = references as? [Data], items.count == 1 else {
            throw ProofFailure.unexpectedResult("match")
        }

        var query = scope
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        try Self.requireSuccess(status, "read")
        guard let value = result as? Data else {
            throw ProofFailure.unexpectedResult("read")
        }
        return value
    }

    func writeData(_ data: Data, service: String, account: String) throws {
        // The source-identical legacy store still writes plain session JSON.
        // Preserve its update-then-add behavior through this scoped byte store.
        let status = update(data, service: service, account: account)
        if status == errSecItemNotFound {
            try Self.requireSuccess(add(data, service: service, account: account), "legacy-add")
        } else {
            try Self.requireSuccess(status, "legacy-update")
        }
    }

    func deleteData(service: String, account: String) throws {
        let status = SecItemDelete(scopedQuery(service: service, account: account) as CFDictionary)
        if status != errSecItemNotFound { try Self.requireSuccess(status, "delete") }
    }

    func publish(_ data: Data, replacingExisting: Bool) throws {
        let service = FixtureSlot.service
        let account = FixtureSlot.account
        let status = replacingExisting ? update(data, service: service, account: account) : add(data, service: service, account: account)
        try Self.requireSuccess(status, replacingExisting ? "publish-update" : "publish-add")
    }

    private func update(_ data: Data, service: String, account: String) -> OSStatus {
        SecItemUpdate(
            scopedQuery(service: service, account: account) as CFDictionary,
            [kSecValueData as String: data] as CFDictionary
        )
    }

    private func add(_ data: Data, service: String, account: String) -> OSStatus {
        var item = identity(service: service, account: account)
        item[kSecValueData as String] = data
        item[kSecUseKeychain as String] = keychain
        return SecItemAdd(item as CFDictionary, nil)
    }

    private func scopedQuery(service: String, account: String) -> [String: Any] {
        var query = identity(service: service, account: account)
        query[kSecMatchSearchList as String] = [keychain]
        return query
    }

    private func identity(service: String, account: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: account]
    }

    static func requireSuccess(_ status: OSStatus, _ operation: String) throws {
        guard status == errSecSuccess else { throw ProofFailure.operation(operation, status) }
    }
}

#if OAUTH_KEYCHAIN_PROOF
extension ScopedKeychain: KeychainPublicationDataStore {
    func image(service: String, account: String) throws -> KeychainPublicationImage? {
        try SecurityKeychainDataStore.image(matching: scopedQuery(service: service, account: account))
    }

    func publish(_ data: Data, replacing reference: Data?, service: String, account: String) throws {
        var creation = identity(service: service, account: account)
        creation[kSecUseKeychain as String] = keychain
        try SecurityKeychainDataStore.publish(
            data, replacing: reference, matching: scopedQuery(service: service, account: account), creating: creation
        )
    }
}
#endif
#endif
