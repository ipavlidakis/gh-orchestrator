#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GitHubCore
import Testing
@testable import GHOrchestrator

private struct ViewerMetadataConversationProof {
    let fixture: ViewerWriteWireFixture
    let peer: ViewerWriteWireFixture.Connection
    let generation: BackendXPCGeneration

    func write(_ operation: BackendXPCViewerWrite.Operation, command: UUID = UUID()) async throws -> BackendXPCViewerWriteResult {
        try await fixture.write(operation, peer, generation: generation, command: command)
    }

    func read(_ operation: BackendXPCViewerRead.Operation) async throws -> BackendXPCViewerReadResult {
        try await fixture.read(operation, peer, generation: generation)
    }

    func summary() async throws -> PRSummary {
        guard case .summary(let value) = try await read(.summary) else { throw BackendXPCFailure.invalidMessage }
        return value
    }

    func verifyMetadata() async throws {
        try await fixture.control("enable-metadata")
        let before = try await summary()
        let task = try #require(PRDescriptionTask.items(in: before.body).first)
        #expect(task.offset == 16 && !task.checked)
        let check = BackendXPCViewerWrite.Operation.setDescriptionTask(offset: task.offset, checked: true, expectedBody: before.body)
        let malformed = BackendXPCViewerWrite.Operation.setDescriptionTask(offset: 1, checked: true, expectedBody: before.body)
        await #expect(throws: BackendXPCFailure.viewer(.gitHub(.invalidResponse))) { try await write(malformed) }
        guard case .description(let checked) = try await write(check) else { throw BackendXPCFailure.invalidMessage }
        #expect(checked.id == before.id && checked.body == "👩‍💻 Intro\r\n- [x] Ship **safely**\r\n- [X] Keep `code`\r\n")
        #expect(checked.bodyHTML == "<p>Saved by GitHub</p>")
        #expect(try await write(check) == .description(checked))
        try await fixture.control("limit-metadata")
        await #expect(throws: BackendXPCFailure.viewer(.gitHub(.invalidResponse))) { try await write(check) }
        try await fixture.control("restore-metadata")

        let title = "  Ready / \"Ship\"  "
        let body = "Summary / Cafe\u{301}\nNext"
        let update = BackendXPCViewerWrite.Operation.updateText(title: title, body: body, expectedTitle: before.title, expectedBody: checked.body)
        let stale = BackendXPCViewerWrite.Operation.updateText(title: title, body: body, expectedTitle: before.title, expectedBody: before.body)
        await #expect(throws: BackendXPCFailure.viewer(.gitHub(.invalidResponse))) { try await write(stale) }
        guard case .text(let edited) = try await write(update) else { throw BackendXPCFailure.invalidMessage }
        #expect(edited.id == before.id && edited.title == title && edited.body.utf8.elementsEqual(body.utf8))
        #expect(edited.bodyHTML == "<p>Saved by GitHub</p>")
        try await fixture.control("reset-text")
        try await fixture.control("lose-applied")
        let command = UUID()
        let start = try await fixture.trace().count
        await #expect(throws: BackendXPCFailure.uncertain(command: command)) { try await write(update, command: command) }
        let lost = try await fixture.trace()
        #expect(lost.dropFirst(start).map(\.operation) == ["metadata-summary", "update-text"] && lost.last?.status == 0)
        await #expect(throws: BackendXPCFailure.alreadySubmitted) { try await write(update, command: command) }
        #expect(try await fixture.trace() == lost)
        #expect(try await summary().body.utf8.elementsEqual(body.utf8))

        let duplicate = BackendXPCViewerWrite.Operation.requestReviewers(userIDs: ["Z/Café", "Z/Cafe\u{301}"])
        let reviewerStart = try await fixture.trace().count
        await #expect(throws: BackendXPCFailure.viewer(.gitHub(.invalidResponse))) { try await write(duplicate) }
        #expect(try await fixture.trace().count == reviewerStart)
        let present = BackendXPCViewerWrite.Operation.requestReviewers(userIDs: ["U1", "B1"])
        guard case .reviewers(let existing) = try await write(present) else { throw BackendXPCFailure.invalidMessage }
        #expect(existing.reviewRequests.pageInfo.endCursor == "reviewers-next")
        try await fixture.control("limit-metadata")
        await #expect(throws: BackendXPCFailure.viewer(.gitHub(.invalidResponse))) { try await write(present) }
        try await fixture.control("restore-metadata")
        let selected = BackendXPCViewerWrite.Operation.requestReviewers(userIDs: ["Z/Cafe\u{301}", "U1", "a\"user", "B1"])
        guard case .reviewers(let reviewers) = try await write(selected) else { throw BackendXPCFailure.invalidMessage }
        #expect(reviewers.id == before.id && reviewers.reviewRequests.pageInfo.endCursor == "partial-reviewers")
        #expect(reviewers.reviewRequests.nodes.map(\.id) == ["R1", "R2", "R3", "R4"])
        #expect(reviewers.reviewRequests.nodes[1].isTeam && reviewers.reviewRequests.nodes[3].requestedReviewer == nil)
        #expect(reviewers.reviewRequests.nodes.compactMap { $0.requestedReviewer?.id } == ["U1", "B1"])
        try await fixture.control("reset-reviewers")
        try await fixture.control("wrong-reviewers-node")
        let wrong = UUID()
        await #expect(throws: BackendXPCFailure.uncertain(command: wrong)) { try await write(selected, command: wrong) }
        let calls = try await fixture.trace()
        fixture.verifyTraffic(calls)
        #expect(calls.dropFirst(reviewerStart).map(\.operation) == [
            "metadata-summary", "metadata-summary", "metadata-summary", "request-reviewers", "metadata-summary", "request-reviewers"
        ])
        #expect(calls.filter(\.applied).map(\.operation) == ["description-task", "update-text", "update-text", "request-reviewers", "request-reviewers"])
    }

    /// The Swift reference service has none of these operations.
    func verifySidebar() async throws {
        try await fixture.control("enable-sidebar")
        let before = try await summary()
        #expect(before.assignees?.nodes.map(\.id) == ["U1", "B1"] && before.labels?.nodes.map(\.name) == ["bug"])
        #expect(before.milestone?.dueOn?.timeIntervalSince1970 == 1_791_590_400.5)
        #expect(before.closingIssuesReferences?.nodes.map(\.number) == [12] && before.timelineRefChanges?.filteredCount == 2)
        let query = "de\"v"
        guard case .labels(let labels) = try await read(.labels(query: query, after: nil)),
              case .milestones(let milestones) = try await read(.milestones(query: query, after: nil)),
              case .projects(let projects) = try await read(.projects(source: .repository, query: query, after: nil)),
              case .projects(let owned) = try await read(.projects(source: .owner, query: query, after: nil)),
              case .teams(let teams) = try await read(.teams(query: query, after: nil)),
              case .reviewRequests(let requests) = try await read(.reviewRequests),
              case .projectItems(let items) = try await read(.projectItems) else { throw BackendXPCFailure.invalidMessage }
        #expect(labels.nodes.map(\.id) == ["L2"] && milestones.nodes.map(\.id) == ["M2"] && teams.nodes.map(\.slug) == ["core"])
        #expect(projects == owned && projects.nodes.map(\.id) == ["P9"] && projects.nodes.first?.field == nil)
        #expect(requests.reviewRequests.nodes[1].team?.name == "Core" && requests.reviewRequests.nodes[1].asCodeOwner == true)
        #expect(items.nodes.map(\.fieldValueByName?.optionId) == ["todo", nil])

        guard case .metadata(let assigned) = try await write(.setAssignees(ids: ["U2"], expected: ["U1", "B1"])),
              case .metadata(let cleared) = try await write(.setMilestone(id: nil, expected: "M1")),
              case .reviewers(let reviewers) = try await write(.updateReviewers(addUserIDs: ["U2"], addTeamIDs: [], removeIDs: ["U1"])),
              case .projectItem(let added) = try await write(.addProjectItem(projectID: "P9")),
              case .projectItem(let done) = try await write(
                  .setProjectStatus(projectID: "P1", itemID: "I1", optionID: "done", expected: "todo")
              ),
              case .projectItem(let removed) = try await write(.removeProjectItem(projectID: "P9", itemID: "I9")) else {
            throw BackendXPCFailure.invalidMessage
        }
        #expect(assigned.assignees.nodes.map(\.id) == ["U2"] && cleared.milestone == nil)
        #expect(reviewers.reviewRequests.nodes.map { $0.team?.id ?? $0.requestedReviewer?.id } == ["T1", "B1", "U2"])
        #expect(added.item?.id == "I9" && done.item?.fieldValueByName?.optionId == "done")
        #expect(removed.projectID == "P9" && removed.item == nil)

        // The response is lost, so one readback confirms the change.
        try await fixture.control("lose-applied")
        let start = try await fixture.trace().count
        guard case .metadata(let labelled) = try await write(.setLabels(ids: ["L2"], expected: ["L1"])) else {
            throw BackendXPCFailure.invalidMessage
        }
        #expect(labelled.labels.nodes.map(\.id) == ["L2"])
        #expect(try await fixture.trace().dropFirst(start).map(\.operation) == ["metadata", "write-updatePullRequest", "metadata"])
        await #expect(throws: BackendXPCFailure.viewer(.actionRejected(.staleMetadata))) {
            try await write(.setLabels(ids: [], expected: ["L1"]))
        }
        try await fixture.control("no-project-scope")
        await #expect(throws: BackendXPCFailure.viewer(.scopeMissing(.project))) { try await read(.projectItems) }
        #expect(try await summary().labels?.nodes.map(\.id) == ["L2"])
        try await fixture.verifyTraffic(fixture.trace())
    }

    func verifyConversation(requireIssuedTarget: Bool) async throws -> BackendXPCViewerWrite.Operation {
        let start = try await fixture.trace().count
        try await fixture.control("enable-conversation")
        let add = BackendXPCViewerWrite.Operation.setReaction(subjectID: "R1", content: .heart, added: true)
        if requireIssuedTarget {
            await #expect(throws: BackendXPCFailure.expiredReference) { try await write(add) }
            #expect(try await fixture.trace().count == start)
        }
        let current = try await summary()
        #expect(current.id == "PR_fixture")
        guard case .activity(let activity) = try await read(.activity(after: nil)),
              case .threads(let threads) = try await read(.threads(after: nil)) else { throw BackendXPCFailure.invalidMessage }
        #expect(activity.nodes.map(\.id).contains("C1") && activity.nodes.map(\.id).contains("R1"))
        let thread = try #require(threads.nodes.first)
        #expect(thread.id == "PRRT_fixture_1" && thread.comments.nodes.first?.id == "RC1")
        let resolve = BackendXPCViewerWrite.Operation.setResolved(threadID: thread.id, resolved: true)
        guard case .resolution(let closed) = try await write(resolve),
              case .resolution(let reopened) = try await write(.setResolved(threadID: thread.id, resolved: false)) else {
            throw BackendXPCFailure.invalidMessage
        }
        #expect(closed.id == thread.id && closed.isResolved && closed.viewerCanUnresolve && !closed.viewerCanResolve)
        #expect(reopened.id == thread.id && !reopened.isResolved && reopened.viewerCanResolve && !reopened.viewerCanUnresolve)
        guard case .reaction(let added) = try await write(add),
              case .reaction(let removed) = try await write(.setReaction(subjectID: "PR_fixture", content: .eyes, added: false)) else {
            throw BackendXPCFailure.invalidMessage
        }
        let heart = try #require(added.reactionGroups.first)
        #expect(added.id == "R1" && added.viewerCanReact)
        #expect(heart.content == .heart && heart.viewerHasReacted && heart.reactors.totalCount == 7)
        #expect(removed.id == "PR_fixture" && removed.reactionGroups.first?.content == .eyes)
        #expect(removed.reactionGroups.first?.viewerHasReacted == false && removed.reactionGroups.first?.reactors.totalCount == 2)
        try await fixture.control("wrong-reaction-node")
        let wrong = UUID()
        await #expect(throws: BackendXPCFailure.uncertain(command: wrong)) { try await write(add, command: wrong) }

        let issue = BackendXPCViewerWrite.Operation.deleteComment(commentID: "C1")
        try await fixture.control("deny-delete")
        await #expect(throws: BackendXPCFailure.viewer(.gitHub(.invalidResponse))) { try await write(issue) }
        let issueCommand = UUID()
        #expect(try await write(issue, command: issueCommand) == .acknowledged)
        try await fixture.control("wrong-delete-echo")
        let review = BackendXPCViewerWrite.Operation.deleteComment(commentID: "RC1")
        let reviewCommand = UUID()
        await #expect(throws: BackendXPCFailure.uncertain(command: reviewCommand)) { try await write(review, command: reviewCommand) }
        let calls = Array(try await fixture.trace().dropFirst(start))
        await #expect(throws: BackendXPCFailure.alreadySubmitted) { try await write(review, command: reviewCommand) }
        #expect(Array(try await fixture.trace().dropFirst(start)) == calls)
        fixture.verifyTraffic(calls)
        #expect(calls.map(\.operation) == [
            "conversation-summary", "conversation-activity", "conversation-threads", "resolve-thread", "unresolve-thread",
            "add-reaction", "remove-reaction", "add-reaction", "delete-permission-issue", "delete-permission-issue",
            "delete-issue", "delete-permission-review", "delete-review"
        ])
        let tokens = calls.compactMap(\.mutationID).compactMap(UUID.init(uuidString:))
        #expect(tokens.count == 2 && Set(tokens).isDisjoint(with: [issueCommand, reviewCommand]) && Set(tokens).count == 2)
        return resolve
    }
}

struct BundledRustViewerMetadataConversationFixtureTests {
    @Test(.timeLimit(.minutes(1)))
    func signedMetadataAndConversationRespectOriginalSubjectsAndDoNotReplay() async throws {
        let fixture = try ViewerWriteWireFixture()
        let identity = try #require(XPCPeerIdentity())
        let peer = try await ViewerWriteWireFixture.Connection.connect(identity, requiring: ViewerWriteWireFixture.rustCapabilities)
        let account = UUID()
        try await peer.install(account, endpoint: fixture.endpoint)
        let dashboard = try await peer.configureAndSubscribe(refresh: false)
        let reference = try await peer.reference(dashboard)
        try await peer.bind(reference, subscription: dashboard.id)
        let proof = ViewerMetadataConversationProof(fixture: fixture, peer: peer, generation: reference.generation)
        try await proof.verifyMetadata()
        try await proof.verifySidebar()
        let resolve = try await proof.verifyConversation(requireIssuedTarget: true)
        let command = UUID()
        try await fixture.control("hold-resolution")
        let held = Task { try await proof.write(resolve, command: command) }
        try await fixture.control("arrived")
        try await peer.unbind()
        await #expect(throws: BackendXPCFailure.uncertain(command: command)) { try await held.value }
        try await fixture.control("release")
        let before = try await fixture.trace()
        #expect(before.last?.operation == "resolve-thread-held" && before.last?.applied == true)
        await #expect(throws: BackendXPCFailure.expiredReference) { try await proof.write(resolve) }
        try await peer.bind(reference, subscription: dashboard.id)
        _ = try await proof.read(.threads(after: nil))
        let after = try await fixture.trace()
        await #expect(throws: BackendXPCFailure.alreadySubmitted) { try await proof.write(resolve, command: command) }
        #expect(try await fixture.trace() == after)
        let audit = try await peer.audit(account)
        try await fixture.verifyAudit(audit)
        print("RUST_VIEWER_METADATA_CONVERSATION_SIGNED helperPID=\(peer.channel.physicalConnection.processIdentifier) audit=\(audit)")
        _ = try await peer.client.send(.retireAccount(account), on: peer.peer)
        await peer.client.shutdown()
    }
}

#if RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
struct BundledSwiftViewerMetadataConversationRollbackFixtureTests {
    @Test(.timeLimit(.minutes(1)))
    func ordinarySwiftUsesTheSameMetadataAndConversationRequests() async throws {
        let fixture = try ViewerWriteWireFixture()
        let identity = try #require(XPCPeerIdentity())
        let peer = try await ViewerWriteWireFixture.Connection.connect(identity, requiring: [.pullRequests, .scopedState])
        #expect(!peer.peer.capabilities.contains(.rustViewerWritesFixture))
        let account = UUID()
        var material = XPCSessionMaterial(accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", expiresAt: nil)
        material.fixtureEndpoint = fixture.endpoint
        let control = XPCVerifiedSessionConnection(
            id: peer.peer.connectionID, verifiedConnection: peer.channel.physicalConnection, isCurrent: { peer.channel.isCurrent }
        )
        let offer = try await control.prepare()
        try await control.install(material.seal(for: offer, generation: account))
        let status = try await peer.subscribe(.status)
        let proof = ViewerMetadataConversationProof(fixture: fixture, peer: peer, generation: status.checkpoint.generation)
        try await proof.verifyMetadata()
        _ = try await proof.verifyConversation(requireIssuedTarget: false)
        print("SWIFT_VIEWER_METADATA_CONVERSATION_ROLLBACK helperPID=\(peer.channel.physicalConnection.processIdentifier)")
        _ = try await peer.client.send(.retireAccount(account), on: peer.peer)
        await peer.client.shutdown()
    }
}
#endif
#endif
