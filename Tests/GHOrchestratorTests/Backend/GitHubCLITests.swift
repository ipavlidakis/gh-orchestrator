import Foundation
@testable import GHOrchestrator
import GitHubCoreModels
import Synchronization
import Testing

/// Every test uses a fake `gh`. None of them looks for the installed one.
struct GitHubCLITests {
    private static let token = "gho_synthetic-cli.token_1"

    @Test func readsTheTokenWithAFixedCommandAndEnvironment() async throws {
        setenv("GH_TOKEN", "must-not-reach-gh", 1)
        setenv("GITHUB_TOKEN", "must-not-reach-gh", 1)
        setenv("GH_DEBUG", "api", 1)
        defer { for name in ["GH_TOKEN", "GITHUB_TOKEN", "GH_DEBUG"] { unsetenv(name) } }
        let gh = try FakeGH("""
        echo "$*" > "$here/arguments"; /usr/bin/env > "$here/environment"
        /usr/bin/head -c 12000 /dev/zero >&2
        echo \(Self.token)
        """)
        defer { gh.remove() }
        #expect(try await gh.cli().token() == Self.token)
        #expect(try gh.read("arguments") == "auth token --hostname github.com\n")
        let environment = try gh.read("environment")
        #expect(!environment.contains("must-not-reach-gh"))
        #expect(environment.contains("GH_DEBUG=\n") && environment.contains("GH_PROMPT_DISABLED=1\n"))
    }

    @Test(arguments: [
        ("echo 'no oauth token found for github.com' >&2; exit 1", GitHubCLI.Failure.loggedOut),
        ("echo 'unknown command \"token\" for \"gh auth\"' >&2; exit 1", .outdated),
        ("echo 'unknown flag: --hostname' >&2; exit 1", .outdated),
        ("echo \(token) >&2; echo \(token); exit 1", .unusable),
        ("exec /bin/sleep 30", .timedOut),
        ("/bin/sleep 30 & exit 0", .timedOut),
        ("exec /usr/bin/head -c 200000 /dev/zero", .unusable),
        ("exec /usr/bin/head -c 200000 /dev/zero >&2", .unusable),
        ("exit 0", .unusable),
        ("echo short", .unusable),
        ("echo \(token); echo \(token)", .unusable),
        ("echo 'token with spaces'", .unusable),
        ("kill -9 $$", .unusable)
    ])
    func reportsATypedFailureWithoutOutput(script: String, expected: GitHubCLI.Failure) async throws {
        let gh = try FakeGH(script)
        defer { gh.remove() }
        let started = ContinuousClock.now
        await #expect(throws: expected) { try await gh.cli(timeout: 1).token() }
        #expect(ContinuousClock.now - started < .seconds(5))
        let published = try JSONEncoder().encode(RustFrontendBackendFailure(expected))
        #expect(!String(decoding: published, as: UTF8.self).contains(Self.token))
    }

    @Test func reportsAMissingExecutable() async {
        await #expect(throws: GitHubCLI.Failure.missing) {
            try await GitHubCLI(executables: ["/nonexistent/gh"]).token()
        }
    }

    @Test func everyConnectionStartsANewGenerationAndNothingOutlivesTheLaunch() async throws {
        let store = GitHubCLICredentialStore()
        #expect(store.needsToken && store.loadSession() == nil)
        let broker = XPCSessionBroker(credentials: .init(store: store))
        var generations: Set<UUID> = [await broker.accountGeneration]
        for login in ["first", "second", "second"] {
            let session = GitHubCoreModels.GitHubSession(accessToken: Self.token, tokenType: "Bearer", username: login)
            try await broker.commitAuthorization(session, using: broker.beginAuthorization())
            #expect(store.loadSession()?.username == login)
            generations.insert(await broker.accountGeneration)
        }
        #expect(generations.count == 4)
        // A new launch has nothing to restore and must read gh.
        #expect(GitHubCLICredentialStore().needsToken)
        try await broker.signOut()
        #expect(store.needsToken)
    }

    @Test func theRetiredSessionIsDeletedOncePerLaunchAndAFailureIsRetriedAtTheNextLaunch() async throws {
        let attempts = Mutex(0)
        func launch(failing: Bool) -> RetiredOAuthSession {
            RetiredOAuthSession {
                attempts.withLock { $0 += 1 }
                if failing { throw CancellationError() }
            }
        }
        for (failing, total) in [(true, 1), (false, 2)] {
            let retired = launch(failing: failing)
            #expect(attempts.withLock { $0 } == total - 1)
            await retired.remove()?.value
            #expect(retired.remove() == nil)
            #expect(attempts.withLock { $0 } == total)
        }
    }

    private struct FakeGH {
        let folder: URL

        init(_ script: String) throws {
            folder = FileManager.default.temporaryDirectory.appending(path: "fake-gh-\(UUID())")
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
            let path = folder.appending(path: "gh")
            try "#!/bin/sh\nhere=$(/usr/bin/dirname \"$0\")\n\(script)\n".write(to: path, atomically: true, encoding: .utf8)
            try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: path.path)
        }

        func cli(timeout: TimeInterval = 10) -> GitHubCLI {
            GitHubCLI(executables: [folder.appending(path: "gh").path], timeout: timeout)
        }

        func read(_ name: String) throws -> String {
            try String(contentsOf: folder.appending(path: name), encoding: .utf8)
        }

        func remove() { try? FileManager.default.removeItem(at: folder) }
    }
}
