import Foundation
import GitHubCore

extension PullRequestAddress {
    var url: URL { URL(string: "https://github.com/\(repository.fullName)/pull/\(number)")! }
}
