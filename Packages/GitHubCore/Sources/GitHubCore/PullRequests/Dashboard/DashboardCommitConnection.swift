import GitHubCoreModels
struct DashboardCommitConnection: Decodable {
    let nodes: [Node?]?

    struct Node: Decodable {
        let commit: Commit?
    }

    struct Commit: Decodable {
        let oid: String?
        let rollup: RollupPresence

        enum RollupPresence: Sendable {
            case omitted, absent, reported(String?)
        }

        var verdict: CheckRollupState {
            switch rollup {
            case .reported("SUCCESS"): .passing
            case .reported("EXPECTED"), .reported("PENDING"): .pending
            case .reported("ERROR"), .reported("FAILURE"): .failing
            case .absent: .none
            default: .unavailable
            }
        }

        enum CodingKeys: String, CodingKey { case oid, statusCheckRollup }

        init(from decoder: any Decoder) throws {
            let values = try decoder.container(keyedBy: CodingKeys.self)
            oid = try values.decodeIfPresent(String.self, forKey: .oid)
            if let rollup = try values.decodeIfPresent(Rollup.self, forKey: .statusCheckRollup) {
                self.rollup = .reported(rollup.state)
            } else {
                rollup = values.contains(.statusCheckRollup) ? .absent : .omitted
            }
        }

        private struct Rollup: Decodable {
            let state: String?
        }
    }
}
