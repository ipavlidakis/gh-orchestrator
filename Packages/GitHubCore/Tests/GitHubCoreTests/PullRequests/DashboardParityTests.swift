import Foundation
import GitHubCore
import Testing

struct DashboardParityTests {
    private typealias Listing = @Sendable (GitHubClient, DashboardListingRequest) async throws -> DashboardListing

#if RUST_DASHBOARD_FIXTURE
    @Test
    func rustBackendReplaysSharedFixture() async throws {
        try await replaySuite { try await RustDashboardFixture.load($0, $1) }
    }
#else
    @Test
    func swiftBackendReplaysSharedFixture() async throws {
        try await replaySuite { try await $0.loadDashboard($1) }
    }
#endif

    private func replaySuite(listing: @escaping Listing) async throws {
        let (fixture, bodies) = try DashboardParityFixture.load()
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        let emitReport = ProcessInfo.processInfo.environment["DASHBOARD_PARITY_REPORT"] == "1"
        for scenario in fixture.scenarios {
            let samples = try await replay(scenario, fixture: fixture, bodies: bodies, listing: listing)
            if emitReport {
                for sample in samples {
                    print("DASHBOARD_PARITY \(String(decoding: try encoder.encode(sample), as: UTF8.self))")
                }
            }
        }
    }

    private func replay(
        _ scenario: DashboardParityFixture.Scenario, fixture: DashboardParityFixture, bodies: [String: Data],
        listing: @escaping Listing
    ) async throws -> [DashboardParityOutput] {
        let transport = DashboardParityTransport(bodies: bodies)
        let credentials = SwitchingActionsCredentials()
        if scenario.startsSignedOut != true {
            credentials.setToken("fixture-first-account")
        }
        let fixedNow = Date(timeIntervalSince1970: TimeInterval(fixture.clockEpoch))
        let baseURL = URL(string: "https://api.example.test")!
        let client = GitHubClient(
            transport: transport, credentialSource: credentials, apiBaseURL: baseURL,
            graphQLURL: baseURL.appendingPathComponent("graphql"), now: { fixedNow }, readPolicy: .standard,
            sleep: { _ in
                Issue.record("A fixture unexpectedly entered rate-limit recovery sleep")
                throw CancellationError()
            }
        )
        let request = try scenario.request()
        let limits = PullRequestSnapshotQueryLimits(
            searchResultLimit: scenario.pageSize, reviewThreadLimit: fixture.detailLimits.threads,
            reviewThreadCommentLimit: fixture.detailLimits.comments, checkContextLimit: fixture.detailLimits.checkContexts
        )
        var rows: [DashboardListing.Row] = []
        var samples: [DashboardParityOutput] = []
        for step in scenario.steps {
            if step.before == .switchAccount {
                credentials.setToken("fixture-second-account")
            }
            await transport.begin(step)
            let start = ContinuousClock.now
            let result = try await perform(
                step, request: request, limits: limits, rows: rows,
                client: client, transport: transport, credentials: credentials, listing: listing
            )
            let elapsed = start.duration(to: .now).components
            if case .listing(let listing) = result { rows = listing.rows }
            let calls = await transport.finish()
            samples.append(DashboardParityOutput(
                scenario: scenario.id, step: step.id, result: result,
                elapsedMs: Double(elapsed.seconds) * 1_000 + Double(elapsed.attoseconds) / 1e15, calls: calls
            ))
        }
        return samples
    }

    private func perform(
        _ step: DashboardParityFixture.Step, request: DashboardListingRequest, limits: PullRequestSnapshotQueryLimits,
        rows: [DashboardListing.Row], client: GitHubClient, transport: DashboardParityTransport,
        credentials: SwitchingActionsCredentials, listing: @escaping Listing
    ) async throws -> DashboardParityOutput.Result {
        let pending = Task { () throws -> DashboardParityOutput.Result in
            do {
                switch step.action {
                case .list:
                    return .listing(try await listing(client, request))
                case .comments:
                    let row = try #require(rows.first { $0.id == step.address })
                    return .comments(try await client.loadDashboardReviewComments(for: row.revision, queryLimits: limits))
                case .checks:
                    let row = try #require(rows.first { $0.id == step.address })
                    return .checks(try await client.loadDashboardChecks(
                        for: row.revision, verdict: row.checkRollupState, queryLimits: limits
                    ))
                }
            } catch {
                guard let failure = DashboardParityOutput.Failure(error) else { throw error }
                return .error(failure)
            }
        }
        do {
            if let event = step.during {
                let deadline = ContinuousClock.now + .seconds(5)
                while await !transport.isHoldingResponse {
                    try #require(ContinuousClock.now < deadline, "The request did not reach the response gate")
                    try await Task.sleep(for: .milliseconds(5))
                }
                switch event {
                case .cancel: pending.cancel()
                case .switchAccount: credentials.setToken("fixture-second-account")
                }
                await transport.releaseResponse()
            }
            return try await pending.value
        } catch {
            pending.cancel()
            await transport.releaseResponse()
            throw error
        }
    }
}
