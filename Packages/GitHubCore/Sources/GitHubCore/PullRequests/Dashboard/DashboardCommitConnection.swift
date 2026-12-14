struct DashboardCommitConnection: Decodable {
    let nodes: [Node?]?

    struct Node: Decodable {
        let commit: Commit?
    }

    struct Commit: Decodable {
        let oid: String?
        let verdict: CheckRollupState

        enum CodingKeys: String, CodingKey { case oid, statusCheckRollup }

        init(from decoder: any Decoder) throws {
            let values = try decoder.container(keyedBy: CodingKeys.self)
            oid = try values.decodeIfPresent(String.self, forKey: .oid)
            if let rollup = try values.decodeIfPresent(Rollup.self, forKey: .statusCheckRollup) {
                verdict = switch rollup.state {
                case "SUCCESS": .passing
                case "EXPECTED", "PENDING": .pending
                case "ERROR", "FAILURE": .failing
                default: .unavailable
                }
            } else {
                verdict = values.contains(.statusCheckRollup) ? .none : .unavailable
            }
        }

        private struct Rollup: Decodable {
            let state: String?
        }
    }
}
