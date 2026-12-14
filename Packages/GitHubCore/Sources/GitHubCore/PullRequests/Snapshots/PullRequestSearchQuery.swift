struct PullRequestSearchQuery {
    let limits: PullRequestSnapshotQueryLimits
    let scope: PullRequestScope
    let repositories: [GitHubRepository]

    var document: String {
        """
        query($searchQuery: String!, $cursor: String) {
          search(query: $searchQuery, type: ISSUE, first: \(limits.searchResultLimit), after: $cursor) {
            issueCount
            pageInfo { hasNextPage endCursor }
            nodes {
              __typename
              ... on PullRequest {
                repository { nameWithOwner }
                number
                title
                url
                author {
                  login
                }
                isDraft
                createdAt
                updatedAt
                reviewDecision
                mergeable
                reviewThreads(first: \(limits.reviewThreadLimit)) {
                  nodes {
                    isResolved
                    isOutdated
                    path
                    comments(last: \(limits.reviewThreadCommentLimit)) {
                      nodes {
                        url
                        bodyText
                        createdAt
                        author {
                          login
                          avatarUrl(size: 56)
                        }
                      }
                    }
                  }
                }
                statusCheckRollup {
                  state
                  contexts(first: \(limits.checkContextLimit)) {
                    nodes {
                      __typename
                      ... on CheckRun {
                        name
                        status
                        conclusion
                        detailsUrl
                        completedAt
                        checkSuite {
                          app {
                            name
                            slug
                          }
                          workflowRun {
                            databaseId
                            url
                            workflow {
                              name
                            }
                          }
                        }
                      }
                      ... on StatusContext {
                        context
                        state
                        targetUrl
                        description
                      }
                    }
                  }
                }
              }
            }
          }
        }
        """
    }

    func variables(after cursor: String?) -> Variables {
        Variables(searchQuery: searchTerms, cursor: cursor)
    }

    private var searchTerms: String {
        let qualifiers: String
        switch scope {
        case .mine: qualifiers = "author:@me"
        case .reviewRequested: qualifiers = "review-requested:@me"
        case .all: qualifiers = repositories.map { "repo:\($0.fullName)" }.joined(separator: " ")
        }
        return "is:pr is:open \(qualifiers) archived:false sort:updated-desc"
    }

    struct Variables: Encodable, Sendable {
        let searchQuery: String
        let cursor: String?
    }
}
