import Foundation

struct ActionsInsightsRecord: Sendable {
    let conclusion: String
    let completedAt: Date
    let durationSeconds: TimeInterval?

    init(conclusion: String, completedAt: Date, startedAt: Date?) {
        self.conclusion = conclusion
        self.completedAt = completedAt
        if let startedAt, completedAt >= startedAt {
            self.durationSeconds = completedAt.timeIntervalSince(startedAt)
        } else {
            self.durationSeconds = nil
        }
    }

    init?(job: ActionsJobsResponseDTO.JobDTO) {
        self.init(
            status: job.status,
            conclusion: job.conclusion,
            startedAt: job.startedAt,
            completedAt: job.completedAt
        )
    }

    init?(status: String, conclusion: String?, startedAt: Date?, completedAt: Date?) {
        guard
            status.caseInsensitiveCompare("completed") == .orderedSame,
            let conclusion = conclusion?.trimmingCharacters(in: .whitespacesAndNewlines),
            !conclusion.isEmpty,
            let completedAt
        else {
            return nil
        }

        self.init(conclusion: conclusion, completedAt: completedAt, startedAt: startedAt)
    }

    var isSuccess: Bool {
        conclusion.caseInsensitiveCompare("success") == .orderedSame
    }
}
