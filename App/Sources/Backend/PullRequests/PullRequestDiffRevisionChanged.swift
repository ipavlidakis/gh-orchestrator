import Foundation

struct PullRequestDiffRevisionChanged: LocalizedError {
    var errorDescription: String? { "This PR changed on GitHub. Refresh files to load the current diff." }
}
