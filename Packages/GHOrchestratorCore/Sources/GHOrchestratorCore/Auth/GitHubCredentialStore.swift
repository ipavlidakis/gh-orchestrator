import Foundation
import Security

public protocol GitHubCredentialStore: Sendable {
    func loadSession() throws -> GitHubSession?
    func saveSession(_ session: GitHubSession) throws
    func deleteSession() throws
}

public struct KeychainGitHubCredentialStore: GitHubCredentialStore {
    public static let defaultService = "GHOrchestrator.github.com"
    public static let defaultAccount = "oauth-session"

    private let keychain: any KeychainDataStore
    private let encoder: JSONEncoder
    private let decoder: JSONDecoder
    private let service: String
    private let account: String

    public init(
        service: String = KeychainGitHubCredentialStore.defaultService,
        account: String = KeychainGitHubCredentialStore.defaultAccount
    ) {
        self.init(
            keychain: SecurityKeychainDataStore(),
            service: service,
            account: account,
            encoder: JSONEncoder(),
            decoder: JSONDecoder()
        )
    }

    init(
        keychain: any KeychainDataStore,
        service: String,
        account: String,
        encoder: JSONEncoder,
        decoder: JSONDecoder
    ) {
        self.keychain = keychain
        self.service = service
        self.account = account
        self.encoder = encoder
        self.decoder = decoder
    }

    public func loadSession() throws -> GitHubSession? {
        guard let data = try keychain.readData(service: service, account: account) else {
            return nil
        }

        do {
            return try decoder.decode(GitHubSession.self, from: data)
        } catch {
            throw GitHubCredentialStoreError.decodingFailed(message: error.localizedDescription)
        }
    }

    public func saveSession(_ session: GitHubSession) throws {
        let data: Data

        do {
            data = try encoder.encode(session)
        } catch {
            throw GitHubCredentialStoreError.encodingFailed(message: error.localizedDescription)
        }

        try keychain.writeData(data, service: service, account: account)
    }

    public func deleteSession() throws {
        try keychain.deleteData(service: service, account: account)
    }

    /// Holds the previous item identity and its replacement in memory until authorization is admitted.
    public struct Publication: Sendable {
        fileprivate let service: String
        fileprivate let account: String
        fileprivate let baseline: KeychainPublicationImage?
        fileprivate let replacement: Data
    }

    /// Prepares an OAuth receipt in the same JSON record used by earlier versions of the app.
    public func preparePublication(_ session: GitHubSession, receipt: UUID) throws -> Publication {
        guard let publicationStore = keychain as? any KeychainPublicationDataStore else {
            throw GitHubCredentialStoreError.publicationConflict
        }
        let baseline = try publicationStore.image(service: service, account: account)
        let encoded = try encoder.encode(session)
        guard var fields = try JSONSerialization.jsonObject(with: encoded) as? [String: Any] else {
            throw GitHubCredentialStoreError.publicationConflict
        }
        fields["oauthPublicationReceipt"] = receipt.uuidString
        return Publication(service: service, account: account, baseline: baseline,
                           replacement: try JSONSerialization.data(withJSONObject: fields))
    }

    /// Publishes once after checking the original item and the caller's current authorization.
    public func publish(_ publication: Publication, authorizing authorize: () throws -> Void) throws {
        guard let publicationStore = keychain as? any KeychainPublicationDataStore,
              publication.service == service, publication.account == account,
              try publicationStore.image(service: service, account: account) == publication.baseline else {
            throw GitHubCredentialStoreError.publicationConflict
        }
        try authorize()
        try publicationStore.publish(publication.replacement, replacing: publication.baseline?.reference,
                                     service: service, account: account)
    }

    /// Confirms both the receipt and the session using a fresh read of the legacy item.
    public func provesPublication(_ receipt: UUID, session: GitHubSession) throws -> Bool {
        struct Receipt: Decodable { let oauthPublicationReceipt: UUID? }
        guard let publicationStore = keychain as? any KeychainPublicationDataStore,
              let data = try publicationStore.image(service: service, account: account)?.data,
              try decoder.decode(Receipt.self, from: data).oauthPublicationReceipt == receipt else { return false }
        return try decoder.decode(GitHubSession.self, from: data) == session
    }
}

public enum GitHubCredentialStoreError: Equatable, LocalizedError, Sendable {
    case encodingFailed(message: String)
    case decodingFailed(message: String)
    case keychainFailure(operation: String, status: Int32)
    case publicationConflict

    public var errorDescription: String? {
        switch self {
        case .encodingFailed(let message):
            return "Unable to encode the GitHub session for secure storage: \(message)"
        case .decodingFailed(let message):
            return "Unable to decode the stored GitHub session from Keychain: \(message)"
        case .keychainFailure(let operation, let status):
            return "Keychain \(operation) failed with OSStatus \(status)."
        case .publicationConflict:
            return "The saved GitHub session changed or could not be identified unambiguously."
        }
    }
}

protocol KeychainDataStore: Sendable {
    func readData(service: String, account: String) throws -> Data?
    func writeData(_ data: Data, service: String, account: String) throws
    func deleteData(service: String, account: String) throws
}

struct KeychainPublicationImage: Equatable, Sendable {
    let reference: Data
    let data: Data
}

protocol KeychainPublicationDataStore: KeychainDataStore {
    func image(service: String, account: String) throws -> KeychainPublicationImage?
    func publish(_ data: Data, replacing reference: Data?, service: String, account: String) throws
}

struct SecurityKeychainDataStore: KeychainPublicationDataStore {
    func image(service: String, account: String) throws -> KeychainPublicationImage? {
        try Self.image(matching: keychainQuery(service: service, account: account))
    }

    static func image(
        matching identity: [String: Any],
        copyMatching: (CFDictionary, UnsafeMutablePointer<CFTypeRef?>?) -> OSStatus = SecItemCopyMatching
    ) throws -> KeychainPublicationImage? {
        var referenceQuery = identity
        referenceQuery[kSecReturnPersistentRef as String] = true
        referenceQuery[kSecMatchLimit as String] = kSecMatchLimitAll
        var result: CFTypeRef?
        let status = copyMatching(referenceQuery as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess else {
            throw GitHubCredentialStoreError.keychainFailure(operation: "read", status: status)
        }
        guard let references = result as? [Data], references.count == 1, let reference = references.first else {
            throw GitHubCredentialStoreError.publicationConflict
        }

        var dataQuery = identity
        dataQuery[kSecMatchItemList as String] = [reference]
        dataQuery[kSecMatchLimit as String] = kSecMatchLimitOne
        dataQuery[kSecReturnData as String] = true
        var password: CFTypeRef?
        let readStatus = copyMatching(dataQuery as CFDictionary, &password)
        guard readStatus == errSecSuccess else {
            throw GitHubCredentialStoreError.keychainFailure(operation: "read", status: readStatus)
        }
        guard let data = password as? Data else { throw GitHubCredentialStoreError.publicationConflict }
        return KeychainPublicationImage(reference: reference, data: data)
    }

    func publish(_ data: Data, replacing reference: Data?, service: String, account: String) throws {
        let identity = keychainQuery(service: service, account: account)
        try Self.publish(data, replacing: reference, matching: identity, creating: identity)
    }

    static func publish(
        _ data: Data, replacing reference: Data?, matching: [String: Any], creating: [String: Any],
        update: (CFDictionary, CFDictionary) -> OSStatus = SecItemUpdate,
        add: (CFDictionary, UnsafeMutablePointer<CFTypeRef?>?) -> OSStatus = SecItemAdd
    ) throws {
        let status: OSStatus
        if let reference {
            var query = matching
            query[kSecMatchItemList as String] = [reference]
            status = update(query as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        } else {
            var item = creating
            item[kSecValueData as String] = data
            status = add(item as CFDictionary, nil)
        }
        guard status == errSecSuccess else {
            throw GitHubCredentialStoreError.keychainFailure(operation: "publish", status: status)
        }
    }

    func readData(service: String, account: String) throws -> Data? {
        let query = keychainQuery(service: service, account: account)
            .merging([kSecReturnData as String: true, kSecMatchLimit as String: kSecMatchLimitOne]) { _, newValue in
                newValue
            }

        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)

        switch status {
        case errSecSuccess:
            return item as? Data
        case errSecItemNotFound:
            return nil
        default:
            throw GitHubCredentialStoreError.keychainFailure(operation: "read", status: status)
        }
    }

    func writeData(_ data: Data, service: String, account: String) throws {
        let query = keychainQuery(service: service, account: account)
        let attributesToUpdate = [kSecValueData as String: data]

        let updateStatus = SecItemUpdate(query as CFDictionary, attributesToUpdate as CFDictionary)

        switch updateStatus {
        case errSecSuccess:
            return
        case errSecItemNotFound:
            var item = query
            item[kSecValueData as String] = data

            let addStatus = SecItemAdd(item as CFDictionary, nil)
            guard addStatus == errSecSuccess else {
                throw GitHubCredentialStoreError.keychainFailure(operation: "write", status: addStatus)
            }
        default:
            throw GitHubCredentialStoreError.keychainFailure(operation: "write", status: updateStatus)
        }
    }

    func deleteData(service: String, account: String) throws {
        let status = SecItemDelete(keychainQuery(service: service, account: account) as CFDictionary)

        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw GitHubCredentialStoreError.keychainFailure(operation: "delete", status: status)
        }
    }

    private func keychainQuery(service: String, account: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
    }
}
