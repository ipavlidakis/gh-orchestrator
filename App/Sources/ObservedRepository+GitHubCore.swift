import GHOrchestratorCore
import GitHubCoreModels

extension ObservedRepository {
    init(_ repository: GitHubRepository) {
        self.init(owner: repository.owner, name: repository.name)
    }

    var gitHubRepository: GitHubRepository? {
        GitHubRepository(owner: owner, name: name)
    }
}
