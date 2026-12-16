import GitHubCoreModels
struct NotificationConnection<Node: Decodable>: Decodable {
    let nodes: [Node?]?
    let pageInfo: PRPageInfo
    let totalCount: Int

    func readAll<Key: Hashable>(
        identifiedBy key: KeyPath<Node, Key>,
        nextPage: (String) async throws -> Self
    ) async throws -> [Node] {
        var page = self
        var nodes: [Node] = []
        var seenNodes = Set<Key>()
        var cursors = Set<String>()

        while true {
            try Task.checkCancellation()
            guard page.totalCount == totalCount, let pageNodes = page.nodes else {
                throw incompleteNotificationRead()
            }
            for node in pageNodes {
                guard let node, seenNodes.insert(node[keyPath: key]).inserted else {
                    throw incompleteNotificationRead()
                }
                nodes.append(node)
            }
            guard let cursor = try page.pageInfo.nextCursor() else {
                guard nodes.count == totalCount else { throw incompleteNotificationRead() }
                return nodes
            }
            guard !pageNodes.isEmpty, nodes.count < totalCount, cursors.insert(cursor).inserted else {
                throw incompleteNotificationRead()
            }
            page = try await nextPage(cursor)
        }
    }
}

func incompleteNotificationRead() -> GitHubAPIClientError {
    .invalidResponse(message: "GitHub returned incomplete notification data. Retry the notification poll.")
}
