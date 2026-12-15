import Foundation
@testable import GitHubCore
import Testing

@MainActor
struct BackendReadPolicyParityTests {
    private typealias Fixture = BackendReadPolicyParityFixture

    @Test
    func swiftBackendReplaysReadPolicyFixture() async throws {
        let directory = try #require(Bundle.module.resourceURL).appendingPathComponent("Fixtures/BackendReadPolicyParity")
        let fixture = try JSONDecoder().decode(
            Fixture.self, from: Data(contentsOf: directory.appendingPathComponent("scenarios.json"))
        )
        try #require(fixture.version == 1)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        let emitReport = ProcessInfo.processInfo.environment["BACKEND_READ_POLICY_PARITY_REPORT"] == "1"
        for scenario in fixture.scenarios {
            let read = GitHubReadFixture()
            read.clock.advance(by: Double(fixture.clockEpoch) - read.clock.now().timeIntervalSince1970)
            let transport = BackendReadPolicyParityTransport(fixture: fixture, clock: read.clock)
            let policy = try #require(fixture.policies[scenario.policy])
            let client = GitHubClient(
                transport: transport, credentialSource: read.credentials, apiBaseURL: fixture.origin,
                graphQLURL: fixture.origin.appendingPathComponent("graphql"), now: read.clock.now,
                readPolicy: policy.domain, sleep: read.clock.sleep
            )
            for step in scenario.steps {
                read.clock.advance(by: Double(step.advanceSeconds ?? 0))
                if step.invalidateAuthenticated == true { await client.invalidateReads() }
                let alreadyRecorded = read.clock.recordedDelays().count
                let startedAtMs = epochMilliseconds(read.clock.now())
                await transport.begin(step)
                let result = try await perform(step, fixture: fixture, client: client)
                let sample = Sample(
                    scenario: scenario.id, step: step.id, result: result,
                    startedAtMs: startedAtMs, finishedAtMs: epochMilliseconds(read.clock.now()),
                    sleepsMs: read.clock.recordedDelays().dropFirst(alreadyRecorded).map {
                        Int($0.components.seconds * 1_000 + $0.components.attoseconds / 1_000_000_000_000_000)
                    },
                    calls: try await transport.finish()
                )
                if emitReport {
                    print("BACKEND_READ_POLICY_PARITY \(String(decoding: try encoder.encode(sample), as: UTF8.self))")
                }
                #expect(result == step.result, "\(scenario.id)/\(step.id)")
            }
        }
    }

    private func epochMilliseconds(_ date: Date) -> Int {
        Int((date.timeIntervalSince1970 * 1_000).rounded())
    }

    private func perform(_ step: Fixture.Step, fixture: Fixture, client: GitHubClient) async throws -> Fixture.Result {
        do {
            let user: GitHubReadFixture.User
            switch (step.kind, step.scope) {
            case (.rest, .authenticated):
                user = try await client.api.get(step.target, operation: "fixtureUser")
            case (.rest, .publicAccess):
                user = try await client.api.getPublic(step.target, operation: "fixtureUser")
            case (.graphQL, .authenticated):
                let result: Viewer = try await client.api.graphQL(
                    operation: "fixtureViewer", query: fixture.graphQL.query, variables: fixture.graphQL.variables
                )
                user = result.viewer
            case (.graphQL, .publicAccess):
                throw ParityFixtureError.unsupportedOperation
            }
            return Fixture.Result(code: "user", login: user.login)
        } catch GitHubAPIClientError.invalidResponse(let message) {
            return Fixture.Result(code: "invalidResponse", message: message)
        } catch GitHubAPIClientError.requestFailed(let status, let message) {
            return Fixture.Result(code: "httpFailure", status: status, message: message)
        } catch GitHubAPIClientError.rateLimited(let rate) {
            return Fixture.Result(
                code: "rateLimited", status: rate.statusCode, message: rate.message, rateKind: rate.kind.rawValue,
                resource: rate.resource, retryAt: Int(rate.retryAt.timeIntervalSince1970)
            )
        }
    }

    private struct Viewer: Decodable {
        let viewer: GitHubReadFixture.User
    }

    private enum ParityFixtureError: Error { case unsupportedOperation }

    private struct Sample: Encodable {
        let version = 1
        let scenario: String
        let step: String
        let result: Fixture.Result
        let startedAtMs: Int
        let finishedAtMs: Int
        let sleepsMs: [Int]
        let calls: [BackendReadPolicyParityTransport.Call]

        var httpRequestCount: Int { calls.count }
        var decodedResponseBytes: Int { calls.reduce(0) { $0 + $1.decodedResponseBytes } }

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: CodingKeys.self)
            try container.encode(version, forKey: .version)
            try container.encode(scenario, forKey: .scenario)
            try container.encode(step, forKey: .step)
            try container.encode(result, forKey: .result)
            try container.encode(startedAtMs, forKey: .startedAtMs)
            try container.encode(finishedAtMs, forKey: .finishedAtMs)
            try container.encode(sleepsMs, forKey: .sleepsMs)
            try container.encode(calls, forKey: .calls)
            try container.encode(httpRequestCount, forKey: .httpRequestCount)
            try container.encode(decodedResponseBytes, forKey: .decodedResponseBytes)
        }

        private enum CodingKeys: String, CodingKey {
            case version, scenario, step, result, startedAtMs, finishedAtMs, sleepsMs
            case calls, httpRequestCount, decodedResponseBytes
        }
    }
}
