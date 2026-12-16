import Foundation

/// The distinct GitHub Actions resources for on-demand PR check details.
public enum ActionsCheckTarget: Hashable, Sendable, Codable {
    /// An Actions job and, when known from the displayed check, its workflow run.
    case job(id: Int, runID: Int?)
    /// A workflow run selected in the expanded dashboard.
    case run(id: Int)

    package init?(actionsJobURL url: URL, repository: GitHubRepository) {
        guard let components = URLComponents(url: url, resolvingAgainstBaseURL: false),
              components.scheme == "https", components.host?.lowercased() == "github.com",
              components.port == nil || components.port == 443,
              components.user == nil, components.password == nil else { return nil }

        let parts = components.percentEncodedPath.split(separator: "/", omittingEmptySubsequences: false)
        guard parts.count >= 5, parts[0].isEmpty,
              "\(parts[1])/\(parts[2])".lowercased() == repository.normalizedLookupKey,
              let last = parts.last, let jobID = Self.positiveID(last) else { return nil }
        // GitHub also links a check to /owner/repo/runs/<jobID> without a workflow ID.
        if parts.count == 5, parts[3] == "runs" {
            self = .job(id: jobID, runID: nil)
            return
        }
        guard ["job", "jobs"].contains(parts[parts.count - 2]) else { return nil }
        switch parts.count {
        case 7 where parts[3] == "runs":
            guard let runID = Self.positiveID(parts[4]) else { return nil }
            self = .job(id: jobID, runID: runID)
        case 8 where parts[3] == "actions" && parts[4] == "runs":
            guard let runID = Self.positiveID(parts[5]) else { return nil }
            self = .job(id: jobID, runID: runID)
        default:
            return nil
        }
    }

    private static func positiveID(_ value: Substring) -> Int? {
        guard value.allSatisfy({ $0.isASCII && $0.isNumber }), let id = Int(value), id > 0 else { return nil }
        return id
    }
}
