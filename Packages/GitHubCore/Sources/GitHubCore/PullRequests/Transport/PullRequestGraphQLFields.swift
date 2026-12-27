enum PullRequestGraphQLFields {
    static let reviewerFields = "id login name avatarUrl(size: 56) url"
    static let reviewRequestsFields = """
    reviewRequests(first: 100) {
      pageInfo { hasNextPage endCursor }
      nodes { id requestedReviewer {
        __typename
        ... on User { \(reviewerFields) }
        ... on Bot { id login avatarUrl(size: 56) url }
      } }
    }
    """

    static let reactionFields = "viewerCanReact reactionGroups { content viewerHasReacted reactors { totalCount } }"
    static let commentFields = "id body bodyHTML url createdAt author { login avatarUrl(size: 56) url } authorAssociation \(reactionFields)"
    static let issueCommentFields = "\(commentFields) viewerDidAuthor viewerCanDelete viewerCanUpdate lastEditedAt"
    static let reviewCommentFields = "\(issueCommentFields) pullRequestReview { id }"
}
