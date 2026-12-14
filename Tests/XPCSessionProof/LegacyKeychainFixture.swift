import Foundation
import Security

// Compile alongside the released 0.6.0 Keychain and auth sources. The stock
// release bundle stays intact and runs from the same install path during rollback.
@main
struct LegacyKeychainFixture {
    private static let username = "gho-legacy-session-fixture"

    static func main() {
        do {
            try run()
        } catch GitHubCredentialStoreError.keychainFailure(let operation, let status) {
            print("FAIL legacy fixture Keychain \(operation) OSStatus=\(status)")
            exit(EXIT_FAILURE)
        } catch {
            let failure = error as NSError
            print("FAIL legacy fixture \(failure.domain)/\(failure.code)")
            exit(EXIT_FAILURE)
        }
    }

    private static func run() throws {
        var buffer = [CChar](repeating: 0, count: 128)
        var count = buffer.count
        let isVirtual = sysctlbyname("hw.model", &buffer, &count, nil, 0) == 0
            && String(decoding: buffer.prefix { $0 != 0 }.map(UInt8.init(bitPattern:)), as: UTF8.self)
                .hasPrefix("VirtualMac")
        guard isVirtual, SecKeychainSetUserInteractionAllowed(false) == errSecSuccess else {
            throw Failure.isolation
        }

        let store = KeychainGitHubCredentialStore()
        switch Array(CommandLine.arguments.dropFirst()) {
        case ["seed"]:
            guard try store.loadSession() == nil else { throw Failure.existingItem }
            try store.saveSession(GitHubSession(
                accessToken: UUID().uuidString, tokenType: "Bearer", scopes: ["repo"],
                refreshToken: UUID().uuidString,
                accessTokenExpirationDate: Date().addingTimeInterval(86_400),
                refreshTokenExpirationDate: Date().addingTimeInterval(172_800), username: username
            ))
            print("PASS 0.6.0 source seeded the deployed generic-password identity")
        case ["read"]:
            guard let saved = try store.loadSession(),
                  saved.username == username, saved.tokenType == "Bearer", saved.scopes == ["repo"],
                  UUID(uuidString: saved.accessToken) != nil,
                  let refresh = saved.refreshToken, UUID(uuidString: refresh) != nil,
                  saved.accessTokenExpirationDate != nil, saved.refreshTokenExpirationDate != nil
            else { throw Failure.incompatibleItem }
            print("PASS 0.6.0 source restored the deployed item with Keychain UI disabled")
        default:
            throw Failure.mode
        }
    }

    private enum Failure: Error {
        case isolation, existingItem, incompatibleItem, mode
    }
}
