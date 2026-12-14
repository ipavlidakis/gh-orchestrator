import Foundation
import XCTest
@testable import GitHubCore

@MainActor
final class GitHubSharedReadTests: XCTestCase {
    private let fixture = GitHubReadFixture()

    func testViewerSessionSharesEquivalentPullRequestReadsWithTheRuntime() async throws {
        let transport = GitHubReadFixture.GatedTransport()
        defer { Task { await transport.close() } }
        let client = fixture.client(transport)
        let viewer = try await client.authenticatedSessionClient()
        let address = try XCTUnwrap(PullRequestAddress(
            repository: GitHubRepository(owner: "a", name: "b")!, number: 1
        ))
        let first = Task { try await viewer.pullRequestSummary(address) }
        let second = Task { try await client.pullRequestSummary(address) }
        try await fixture.eventually { await client.api.reads.pendingSubscriberCount == 2 }
        try await fixture.eventually { await transport.requests.count >= 1 }
        let response = """
        {"data":{"repository":{"pullRequest":{"id":"PR1","title":"Shared summary","body":"","bodyHTML":"",
          "state":"OPEN","isDraft":false,"createdAt":"2026-10-09T00:00:00Z","headRefName":"feature","baseRefName":"main",
          "additions":1,"deletions":0,"mergeable":"MERGEABLE","commits":{"nodes":[]}}}}}
        """
        try await transport.complete(0, with: .init(data: Data(response.utf8)))
        await transport.close()
        let titles = try await [first.value.title, second.value.title]
        XCTAssertEqual(titles, ["Shared summary", "Shared summary"])
        let requests = await transport.requests
        XCTAssertEqual(requests.count, 1)
    }

    func testCancellingOneSubscriberKeepsTheSharedReadForTheOther() async throws {
        let transport = GitHubReadFixture.GatedTransport()
        defer { Task { await transport.close() } }
        let client = fixture.client(transport)
        let first = Task { try await client.authenticatedUser() }
        let second = Task { try await client.authenticatedUser() }
        try await fixture.eventually { await client.api.reads.pendingSubscriberCount == 2 }
        try await fixture.eventually { await transport.requests.count >= 1 }

        first.cancel()
        do {
            _ = try await first.value
            XCTFail("Expected the first subscriber to cancel before transport completes")
        } catch is CancellationError {}

        try await transport.complete(0, with: .init(data: try GitHubAPIFixture().data("authenticated_user")))
        await transport.close()
        let user = try await second.value
        let requests = await transport.requests
        XCTAssertEqual(user.login, "octocat")
        XCTAssertEqual(requests.count, 1)
    }

    func testInvalidationCancelsAndLateCompletionCannotReplaceFreshRepresentation() async throws {
        let transport = GitHubReadFixture.GatedTransport()
        let metrics = GitHubAPIFixture.RecordingMetrics()
        defer { Task { await transport.close() } }
        let client = fixture.client(transport, metrics: metrics)
        let old = Task { try await self.user(client) }
        try await fixture.eventually { await transport.requests.count == 1 }

        await client.invalidateReads()
        do {
            _ = try await old.value
            XCTFail("Expected invalidation to cancel the old subscriber")
        } catch is CancellationError {}

        let fresh = Task { try await self.user(client) }
        try await fixture.eventually { await transport.requests.count == 2 }
        try await transport.complete(1, with: reply(login: "fresh", etag: "fresh"))
        let freshUser = try await fresh.value
        XCTAssertEqual(freshUser.login, "fresh")

        try await transport.complete(0, with: reply(login: "obsolete", etag: "obsolete"))
        try await fixture.eventually { await metrics.records.count == 2 }
        let revalidated = Task { try await self.user(client) }
        try await fixture.eventually { await transport.requests.count == 3 }
        let requests = await transport.requests
        XCTAssertNil(requests[1].value(forHTTPHeaderField: "If-None-Match"))
        XCTAssertEqual(requests[2].value(forHTTPHeaderField: "If-None-Match"), #""fresh""#)
        try await transport.complete(2, with: .init(statusCode: 304))
        let revalidatedUser = try await revalidated.value
        XCTAssertEqual(revalidatedUser, freshUser)

        await client.invalidateReads()
        let forced = Task { try await self.user(client) }
        try await fixture.eventually { await transport.requests.count == 4 }
        let forcedRequest = await transport.requests[3]
        XCTAssertNil(forcedRequest.value(forHTTPHeaderField: "If-None-Match"))
        try await transport.complete(3, with: reply(login: "forced", etag: "forced"))
        let forcedUser = try await forced.value
        XCTAssertEqual(forcedUser.login, "forced")
    }

    func testSameLoginTokenRotationDoesNotShareAnOldFlightOrValidator() async throws {
        let transport = GitHubReadFixture.GatedTransport()
        defer { Task { await transport.close() } }
        let client = fixture.client(transport)
        let seed = Task { try await self.user(client) }
        try await fixture.eventually { await transport.requests.count == 1 }
        try await transport.complete(0, with: reply(login: "fixture", etag: "private"))
        _ = try await seed.value

        let old = Task { try await self.user(client) }
        try await fixture.eventually { await transport.requests.count == 2 }
        fixture.credentials.use(token: "rotated-token")
        let rotated = Task { try await self.user(client) }
        try await fixture.eventually { await transport.requests.count == 3 }

        let requests = await transport.requests
        XCTAssertEqual(requests[1].value(forHTTPHeaderField: "If-None-Match"), #""private""#)
        XCTAssertEqual(requests[2].value(forHTTPHeaderField: "Authorization"), "Bearer rotated-token")
        XCTAssertNil(requests[2].value(forHTTPHeaderField: "If-None-Match"))
        do {
            _ = try await old.value
            XCTFail("Expected the old credential scope to cancel")
        } catch is CancellationError {}
        try await transport.complete(2, with: reply(login: "fixture", etag: "rotated"))
        try await transport.complete(1, with: .init(statusCode: 304))
        _ = try await rotated.value
    }

    func testSessionUpdateCancelsOnlyAuthenticatedWorkAfterPersistenceSucceeds() async throws {
        let transport = GitHubReadFixture.GatedTransport()
        let metrics = GitHubAPIFixture.RecordingMetrics()
        defer { Task { await transport.close() } }
        let client = fixture.client(transport, metrics: metrics)
        let seedPublic = Task {
            try await client.api.getPublic("/user", operation: "publicUser") as GitHubReadFixture.User
        }
        try await fixture.eventually { await transport.requests.count == 1 }
        try await transport.complete(0, with: reply(login: "public", etag: "public"))
        _ = try await seedPublic.value

        let signedIn = Task { try await self.user(client) }
        try await fixture.eventually { await transport.requests.count == 2 }
        do {
            try await client.replaceAuthenticatedSession(with: nil) { _ in throw URLError(.cannotWriteToFile) }
            XCTFail("Expected the persistence failure to reach the caller.")
        } catch let error as URLError {
            XCTAssertEqual(error.code, .cannotWriteToFile)
        }
        try await transport.complete(1, with: reply(login: "signed-in", etag: "private"))
        let user = try await signedIn.value
        XCTAssertEqual(user.login, "signed-in")

        let publicRead = Task {
            try await client.api.getPublic("/user", operation: "publicUser") as GitHubReadFixture.User
        }
        try await fixture.eventually { await transport.requests.count == 3 }
        let oldRead = Task { try await self.user(client) }
        try await fixture.eventually { await transport.requests.count == 4 }
        try await client.replaceAuthenticatedSession(with: nil, persist: fixture.credentials.replace)

        let requests = await transport.requests
        XCTAssertNil(requests[2].value(forHTTPHeaderField: "Authorization"))
        XCTAssertEqual(requests[2].value(forHTTPHeaderField: "If-None-Match"), #""public""#)
        XCTAssertEqual(requests[3].value(forHTTPHeaderField: "If-None-Match"), #""private""#)
        try await transport.complete(2, with: .init(statusCode: 304))
        try await transport.complete(3, with: reply(login: "outdated", etag: "outdated"))
        let publicUser = try await publicRead.value
        XCTAssertEqual(publicUser.login, "public")
        do {
            _ = try await oldRead.value
            XCTFail("Expected sign-out to cancel the old subscriber.")
        } catch is CancellationError {}
        try await fixture.eventually { await metrics.records.count == 4 }
        let records = await metrics.records
        XCTAssertEqual(records.filter(\.isAuthenticated).map(\.isFromCurrentSession), [false, false])
        XCTAssertEqual(records.filter { !$0.isAuthenticated }.map(\.isFromCurrentSession), [true, true])
    }

    func testDirectWriteKeepsOutcomeAfterReplacementAndRetiresOnlyOldDiagnostics() async throws {
        let transport = GitHubReadFixture.GatedTransport()
        let metrics = GitHubAPIFixture.RecordingMetrics()
        defer { Task { await transport.close() } }
        let client = fixture.client(transport, metrics: metrics)
        let repository = try XCTUnwrap(GitHubRepository(owner: "fixture", name: "project"))
        let pinned = try await client.api.pinCredentials().client
        let write = Task { try await pinned.rerunWorkflowJob(repository: repository, jobID: 1) }
        try await fixture.eventually { await transport.requests.count == 1 }

        let replacement = GitHubSession(accessToken: "second-token", tokenType: "Bearer", username: "second")
        let credentials = fixture.credentials
        try await client.replaceAuthenticatedSession(with: replacement) { credentials.replace(with: $0) }
        let newRead = Task { try await client.authenticatedUser() }
        try await fixture.eventually { await transport.requests.count == 2 }
        try await transport.complete(1, with: reply(login: "second", etag: "current"))
        let newUser = try await newRead.value
        XCTAssertEqual(newUser.login, "second")

        try await transport.complete(0, with: .init(statusCode: 201))
        try await write.value
        let requests = await transport.requests
        XCTAssertEqual(requests.map(\.httpMethod), ["POST", "GET"])
        XCTAssertEqual(requests.map { $0.value(forHTTPHeaderField: "Authorization") },
                       ["Bearer first-token", "Bearer second-token"])
        let records = await metrics.records
        XCTAssertEqual(records.map(\.operation), ["authenticatedUser", "rerunWorkflowJob"])
        XCTAssertEqual(records.map(\.isFromCurrentSession), [true, false])
    }

    func testSelectiveInvalidationPreservesOtherSubscribersAndValidators() async throws {
        let transport = GitHubReadFixture.GatedTransport()
        defer { Task { await transport.close() } }
        let client = fixture.client(transport)
        let seed = Task { try await self.user(client) }
        try await fixture.eventually { await transport.requests.count == 1 }
        try await transport.complete(0, with: reply(login: "before", etag: "before"))
        _ = try await seed.value

        let stale = Task { try await self.user(client) }
        try await fixture.eventually { await transport.requests.count == 2 }
        let unrelated = Task {
            try await client.api.get("/other", operation: "other") as GitHubReadFixture.User
        }
        try await fixture.eventually { await transport.requests.count == 3 }
        await client.api.reads.invalidateAuthenticatedReads { $0.operation == "authenticatedUser" }
        do {
            _ = try await stale.value
            XCTFail("Expected only the matching subscriber to cancel")
        } catch is CancellationError {}

        let fresh = Task { try await self.user(client) }
        try await fixture.eventually { await transport.requests.count == 4 }
        let requests = await transport.requests
        XCTAssertEqual(requests[1].value(forHTTPHeaderField: "If-None-Match"), #""before""#)
        XCTAssertNil(requests[3].value(forHTTPHeaderField: "If-None-Match"))
        try await transport.complete(3, with: reply(login: "fresh", etag: "fresh"))
        try await transport.complete(2, with: reply(login: "unrelated", etag: "other"))
        try await transport.complete(1, with: reply(login: "stale", etag: "stale"))
        let freshUser = try await fresh.value
        let unrelatedUser = try await unrelated.value
        XCTAssertEqual(freshUser.login, "fresh")
        XCTAssertEqual(unrelatedUser.login, "unrelated")

        let revalidated = Task {
            try await client.api.get("/other", operation: "other") as GitHubReadFixture.User
        }
        try await fixture.eventually { await transport.requests.count == 5 }
        let validator = await transport.requests[4].value(forHTTPHeaderField: "If-None-Match")
        XCTAssertEqual(validator, #""other""#)
        try await transport.complete(4, with: .init(statusCode: 304))
        let revalidatedUser = try await revalidated.value
        XCTAssertEqual(revalidatedUser, unrelatedUser)
    }

    func testRepositoryPaginationPinsCredentialsDespiteAnAccountChange() async throws {
        let transport = GitHubReadFixture.GatedTransport()
        defer { Task { await transport.close() } }
        let client = fixture.client(transport)
        let list = Task { try await client.listRepositories() }
        try await fixture.eventually { await transport.requests.count == 1 }
        fixture.credentials.use(token: "second-token", login: "second")
        let page = (1...100).map { ["full_name": "fixture/repo-\($0)"] }
        try await transport.complete(0, with: .init(data: JSONEncoder().encode(page)))

        try await fixture.eventually { await transport.requests.count == 2 }
        let secondPage = await transport.requests[1]
        XCTAssertEqual(secondPage.value(forHTTPHeaderField: "Authorization"), "Bearer first-token")
        XCTAssertTrue(secondPage.url?.query?.hasSuffix("page=2") == true)
        try await transport.complete(1, with: .init(data: Data(#"[{"full_name":"fixture/final"}]"#.utf8)))
        let repositories = try await list.value
        XCTAssertEqual(repositories.count, 101)

        let next = Task { try await self.user(client) }
        try await fixture.eventually { await transport.requests.count == 3 }
        let nextRequest = await transport.requests[2]
        XCTAssertEqual(nextRequest.value(forHTTPHeaderField: "Authorization"), "Bearer second-token")
        try await transport.complete(2, with: reply(login: "second", etag: "second"))
        let nextUser = try await next.value
        XCTAssertEqual(nextUser.login, "second")
    }

    func testCompoundScopePinsIndependentTypedReads() async throws {
        let body = try GitHubAPIFixture().data("authenticated_user")
        let transport = GitHubAPIFixture.Transport(replies: Array(repeating: .init(data: body), count: 3))
        let client = fixture.client(transport)
        let credentials = fixture.credentials

        try await client.withAuthenticatedReads { scoped in
            _ = try await scoped.authenticatedUser()
            credentials.use(token: "second-token", login: "second")
            _ = try await scoped.authenticatedUser()
        }
        _ = try await client.authenticatedUser()
        let requests = await transport.requests
        XCTAssertEqual(requests.map { $0.value(forHTTPHeaderField: "Authorization") }, [
            "Bearer first-token", "Bearer first-token", "Bearer second-token",
        ])
    }

    func testCredentialLeaseReconnectReusesValidatorsWithoutJoiningRetiredWork() async throws {
        let transport = GitHubReadFixture.GatedTransport()
        let metrics = GitHubAPIFixture.RecordingMetrics()
        let credentials = LeasedCredentials()
        let account = UUID()
        credentials.install(token: "first-token", account: account)
        defer { Task { await transport.close() } }
        let client = fixture.client(transport, metrics: metrics, credentialSource: credentials)
        let oldClient = try await client.authenticatedSessionClient()

        let seed = Task { try await self.user(oldClient) }
        try await fixture.eventually { await transport.requests.count == 1 }
        try await transport.complete(0, with: reply(login: "cached", etag: "live"))
        let seeded = try await seed.value
        XCTAssertEqual(seeded.login, "cached")

        let retired = Task { try await self.user(oldClient) }
        try await fixture.eventually { await transport.requests.count == 2 }
        credentials.install(token: "first-token", account: account)
        let replacement = Task { try await self.user(client) }
        try await fixture.eventually { await transport.requests.count == 3 }
        let revalidation = await transport.requests[2]
        XCTAssertEqual(revalidation.value(forHTTPHeaderField: "If-None-Match"), #""live""#)
        try await transport.complete(2, with: .init(statusCode: 304))
        let restored = try await replacement.value
        XCTAssertEqual(restored, seeded)

        try await transport.complete(1, with: reply(login: "outdated", etag: "outdated"))
        do {
            _ = try await retired.value
            XCTFail("The retired lease published its response.")
        } catch is CancellationError {}
        do {
            _ = try await user(oldClient)
            XCTFail("The retired client started a new request.")
        } catch is CancellationError {}
        let beforeRetirement = await metrics.records
        XCTAssertEqual(beforeRetirement.map(\.statusCode), [200, 304])
        XCTAssertTrue(beforeRetirement.allSatisfy(\.isFromCurrentSession))

        let nextAccount = UUID()
        credentials.install(token: "second-token", account: nextAccount)
        await client.retireAuthenticatedSession(cacheIdentity: account)
        let fresh = Task { try await self.user(client) }
        try await fixture.eventually { await transport.requests.count == 4 }
        let accountRequest = await transport.requests[3]
        XCTAssertNil(accountRequest.value(forHTTPHeaderField: "If-None-Match"))
        XCTAssertEqual(accountRequest.value(forHTTPHeaderField: "Authorization"), "Bearer second-token")
        try await transport.complete(3, with: reply(login: "next", etag: "next"))
        _ = try await fresh.value
        await client.retireAuthenticatedSession(cacheIdentity: account)
        let records = await metrics.records
        XCTAssertEqual(records.map(\.isFromCurrentSession), [false, false, true])
    }

    private func user(_ client: GitHubClient) async throws -> GitHubReadFixture.User {
        try await client.api.get("/user", operation: "authenticatedUser")
    }

    private func reply(login: String, etag: String) -> GitHubAPIFixture.Transport.Reply {
        .init(data: Data(#"{"login":"\#(login)"}"#.utf8), headers: ["ETag": "\"\(etag)\""])
    }

    private final class LeasedCredentials: GitHubCredentialSource, @unchecked Sendable {
        private let lock = NSLock()
        private var current: (id: UUID, snapshot: GitHubCredentialSnapshot)?

        func install(token: String, account: UUID) {
            let id = UUID()
            let lease = GitHubCredentialSnapshot.Lease { [weak self] in
                self?.isCurrent(id) == true
            }
            let session = GitHubSession(accessToken: token, tokenType: "Bearer")
            lock.withLock {
                current = (id, GitHubCredentialSnapshot(session: session, cacheIdentity: account, lease: lease))
            }
        }

        func loadSession() throws -> GitHubSession? {
            lock.withLock { current?.snapshot.session }
        }

        func loadCredentialSnapshot() throws -> GitHubCredentialSnapshot? {
            lock.withLock { current?.snapshot }
        }

        private func isCurrent(_ id: UUID) -> Bool {
            lock.withLock { current?.id == id }
        }
    }
}
