import Foundation

struct XPCPeerIdentity: Sendable {
    let identifier: String
    let requirement: String

    init?(bundle: Bundle = .main) {
        guard
            let identifier = bundle.object(forInfoDictionaryKey: "XPCPeerBundleIdentifier") as? String,
            identifier.wholeMatch(of: /[A-Za-z0-9.-]+/) != nil,
            let team = bundle.object(forInfoDictionaryKey: "XPCSigningTeamIdentifier") as? String,
            team.wholeMatch(of: /[A-Z0-9]{10}/) != nil
        else {
            return nil
        }

        self.identifier = identifier
        requirement = """
            anchor apple generic and identifier "\(identifier)" and certificate leaf[subject.OU] = "\(team)"
            """
    }
}
