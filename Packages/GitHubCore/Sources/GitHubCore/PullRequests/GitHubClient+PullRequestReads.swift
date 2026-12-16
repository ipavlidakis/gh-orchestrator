import GitHubCoreModels
import Foundation

extension GitHubClient {
    /// Invalidates matching authenticated representations and in-flight reads for this pull request.
    ///
    /// Call before revalidating the resources affected by a write or refreshing a viewer section.
    /// Listing invalidation includes searches that can contain this pull request. Account and other
    /// repository reads retain their existing policy and throttle deadlines.
    public func invalidatePullRequestReads(_ address: PullRequestAddress, resources: Set<PRReadResource>) async {
        let operations = Dictionary(grouping: resources, by: \.operation)
        await api.invalidateAuthenticatedReads { key in
            let listing = key.operation == "pullRequestSearch" || key.operation == "listDashboardPullRequests"
            let matchingResources = listing ? (resources.contains(.listing) ? [.listing] : []) : operations[key.operation] ?? []
            guard !matchingResources.isEmpty else { return false }
            if key.operation == "pullRequestDiffPatches" {
                return key.url?.path.lowercased().hasSuffix("/repos/\(address.repository.fullName.lowercased())/pulls/\(address.number)/files") == true
            }
            guard let variables = pullRequestVariables(in: key) else { return false }
            if listing {
                guard let search = variables["searchQuery"] as? String else { return false }
                let repositories = search.lowercased().split(separator: " ").filter { $0.hasPrefix("repo:") }
                return repositories.isEmpty || repositories.contains("repo:\(address.repository.fullName.lowercased())")
            }
            if key.operation == "reviewThreadReplies", let id = variables["id"] as? String {
                return matchingResources.contains(.replies(threadID: id))
            }
            if key.operation == "pullRequestDiffCatalog", !matchingResources.contains(.fileCatalog),
               !matchingResources.contains(.fileCatalogPage(after: variables["after"] as? String)) { return false }
            return matchesPullRequest(address, variables: variables)
        }
    }

    func invalidatePullRequestPreflight(_ address: PullRequestAddress, operation: String) async {
        await api.invalidateAuthenticatedReads { key in
            guard key.operation == operation, let variables = pullRequestVariables(in: key) else { return false }
            return matchesPullRequest(address, variables: variables)
        }
    }

    func pullRequestVariables(in key: GitHubReadCoordinator.Key) -> [String: Any]? {
        guard let data = key.body, let body = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return nil }
        return body["variables"] as? [String: Any]
    }

    private func matchesPullRequest(_ address: PullRequestAddress, variables: [String: Any]) -> Bool {
        (variables["owner"] as? String)?.lowercased() == address.repository.owner.lowercased() &&
        (variables["name"] as? String)?.lowercased() == address.repository.name.lowercased() &&
        variables["number"] as? Int == address.number
    }
}
