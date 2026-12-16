import GitHubCoreModels
import Foundation


/// Selects the GitHub data needed to monitor one repository. Open pull requests are always read.
public struct NotificationRepositoryRequest: Sendable {
    public let repository: GitHubRepository
    public let signals: Set<NotificationSignal>
    let workflowNames: Set<String>
    let jobNamesByWorkflow: [String: Set<String>]

    /// Supplies enabled signals and optional workflow and job name filters.
    /// Empty filter sets match all names. Names are matched case-insensitively after trimming whitespace.
    public init(
        repository: GitHubRepository,
        signals: Set<NotificationSignal>,
        workflowNames: Set<String> = [],
        jobNamesByWorkflow: [String: Set<String>] = [:]
    ) {
        self.repository = repository
        self.signals = signals
        self.workflowNames = Set(workflowNames.map { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() })
        self.jobNamesByWorkflow = jobNamesByWorkflow.reduce(into: [:]) { filters, entry in
            let workflow = entry.key.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            filters[workflow, default: []].formUnion(
                entry.value.map { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }
            )
        }
    }

    var readsActions: Bool {
        signals.contains(.workflowRuns) || signals.contains(.workflowJobs)
    }
}
