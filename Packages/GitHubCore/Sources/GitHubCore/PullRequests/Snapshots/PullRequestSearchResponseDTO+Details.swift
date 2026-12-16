import GitHubCoreModels
import Foundation

extension PullRequestSearchResponseDTO.ReviewThreadConnectionDTO {
    var unresolvedComments: DashboardReviewComments {
        let unresolved = nodes.filter { !$0.isResolved && !$0.isOutdated }
        let comments = unresolved.flatMap { thread in
            (thread.comments?.nodes ?? []).compactMap { comment -> UnresolvedReviewCommentSnapshot? in
                guard let url = comment.url, let authorLogin = comment.author?.login,
                      let bodyText = comment.bodyText, let filePath = thread.path,
                      !bodyText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
                return UnresolvedReviewCommentSnapshot(
                    url: url, authorLogin: authorLogin, bodyText: bodyText, filePath: filePath,
                    authorAvatarURL: comment.author?.avatarUrl, createdAt: comment.createdAt
                )
            }
        }
        return DashboardReviewComments(threadCount: unresolved.count, comments: comments)
    }
}

extension PullRequestSearchResponseDTO.CheckContextConnectionDTO {
    var checkRuns: [CheckRunSnapshot] {
        nodes.compactMap { context in
            guard context.typename == "CheckRun", let name = context.name,
                  let status = context.status else { return nil }
            let run = context.checkSuite?.workflowRun.map {
                WorkflowRunReferenceSnapshot(id: $0.databaseId, url: $0.url, workflowName: $0.workflow?.name)
            }
            return CheckRunSnapshot(
                name: name, status: status, conclusion: context.conclusion,
                detailsURL: context.detailsUrl, completedAt: context.completedAt,
                appName: context.checkSuite?.app?.name, appSlug: context.checkSuite?.app?.slug, workflowRun: run
            )
        }
    }

    var statusContexts: [StatusContextSnapshot] {
        nodes.compactMap { context in
            guard context.typename == "StatusContext", let name = context.context,
                  let state = context.state else { return nil }
            return StatusContextSnapshot(
                context: name, state: state, targetURL: context.targetUrl, description: context.description
            )
        }
    }
}
