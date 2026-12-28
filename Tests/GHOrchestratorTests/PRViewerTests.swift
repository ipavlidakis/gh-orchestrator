import GitHubCore
import XCTest
@testable import GHOrchestrator

@MainActor
final class PRViewerTests: XCTestCase {
    func testCommentDeletionPreservesFailuresAndRemovesConfirmedCommentsFromBothViews() async throws {
        let recorder = PRViewerDeletionRecorder()
        let model = makeModel(service: PRViewerFixtureService(deletionRecorder: recorder))
        model.refresh()
        try await wait { model.rows.contains { $0.id == "reply-0" } && model.activity.count > 0 }
        for id in ["event-1", "reply-1", "missing"] {
            model.requestCommentDeletion(id)
            XCTAssertFalse(model.deleteConfirmationPresented, "Only the current user's deletable comments may show confirmation")
        }
        model.requestCommentDeletion("reply-0")
        XCTAssertTrue(model.deleteConfirmationPresented)
        model.cancelCommentDeletion()
        let cancelledRequests = await recorder.requests
        XCTAssertTrue(cancelledRequests.isEmpty)
        await recorder.failNext()
        model.requestCommentDeletion("reply-0")
        model.deleteConfirmedComment()
        model.requestCommentDeletion("reply-0")
        model.deleteConfirmedComment()
        XCTAssertTrue(model.isWriting)
        XCTAssertTrue(model.threads.contains { $0.comments.nodes.contains { $0.id == "reply-0" } })
        try await wait { model.errors["Delete:reply-0"] != nil && !model.isWriting }
        try await wait { model.rows.first { $0.id == "reply-0" }?.deletionError != nil }
        for id in ["reply-0", "event-0"] {
            model.requestCommentDeletion(id)
            model.deleteConfirmedComment()
            try await wait { !model.isWriting && !model.rows.contains { $0.id == id } }
            XCTAssertFalse(model.threads.contains { $0.comments.nodes.contains { $0.id == id } })
            XCTAssertFalse(model.activity.contains { $0.id == id })
        }
        XCTAssertTrue(model.threads.contains { $0.comments.nodes.contains { $0.id == "reply-1" } }, "Deleting a starter must preserve other replies")
        model.reloadThreads(); model.loadActivity()
        try await wait { model.loading.isEmpty }
        XCTAssertFalse(model.threads.contains { $0.comments.nodes.contains { $0.id == "reply-0" } }, "Stale page responses must not resurrect a deleted comment")
        let requests = await recorder.requests
        XCTAssertEqual(requests, ["reply-0", "reply-0", "event-0"])
    }

    func testMergeSelectionAutoMergeAndErrorsPreserveConfirmation() async throws {
        for method in PRMergeMethod.allCases {
            let recorder = PRViewerMergeRecorder()
            let model = makeModel(service: PRViewerFixtureService(isDraft: false, mergeBlocked: false, mergeRecorder: recorder))
            model.refresh()
            try await wait { model.rows.count == 7 && model.loading.isEmpty }
            model.mergeMethod = method
            model.beginMerge(.enableAutoMerge)
            model.confirmMerge()
            try await wait { model.summary?.autoMergeRequest?.mergeMethod == method && model.loading.isEmpty }
            model.beginMerge(.disableAutoMerge)
            model.confirmMerge()
            try await wait { model.summary?.autoMergeRequest == nil && model.loading.isEmpty }
            model.beginMerge(.merge)
            await recorder.failNext()
            model.confirmMerge()
            try await wait { model.errors["Merge"] != nil && !model.isWriting }
            XCTAssertTrue(model.mergeConfirmationPresented)
            XCTAssertEqual(model.pendingMerge?.method, method)
            XCTAssertEqual(model.summary?.state, "OPEN")
            model.confirmMerge()
            try await wait { model.summary?.state == "MERGED" && model.loading.isEmpty }
            let requests = await recorder.requests
            XCTAssertEqual(requests.map(\.method), [method, method, method, method])
            model.cancel()
        }
    }

    func testFailedEditsKeepDraftsAndReviewerSelection() async throws {
        let model = makeModel(service: PRViewerFixtureService(descriptionTasks: true, failTextUpdate: true, failReviewRequest: true))
        model.refresh()
        try await wait { model.rows.count == 7 }
        let original = try XCTUnwrap(model.summary)
        model.editText(); model.titleDraft = "My edited title"; model.descriptionDraft = "My draft"
        model.saveText()
        try await wait { model.errors["PR text"] != nil && !model.isWriting }
        XCTAssertEqual(model.summary?.title, original.title)
        XCTAssertEqual(model.summary?.body, original.body)
        XCTAssertEqual(model.descriptionDraft, "My draft")
        XCTAssertTrue(model.textEditorPresented)
        model.textEditorPresented = false
        model.openReviewerPicker()
        try await wait { model.reviewerCandidates.count == 1 && !model.loading.contains("Find reviewers") }
        model.searchReviewers(after: model.reviewersCursor)
        try await wait { model.reviewerCandidates.count == 2 }
        XCTAssertNil(model.reviewersCursor)
        model.selectReviewer(try XCTUnwrap(model.reviewerCandidates.first))
        model.requestSelectedReviewers()
        try await wait { model.errors["Request review"] != nil && !model.isWriting }
        XCTAssertTrue(model.reviewerPickerPresented)
        XCTAssertEqual(model.selectedReviewers.map(\.login), ["morgan"])
        XCTAssertNil(model.summary?.reviewRequests)
        model.cancel()
        let denied = makeModel(service: PRViewerFixtureService(descriptionTasks: true, canUpdateDescription: false))
        denied.refresh(); try await wait { denied.rows.count == 7 }
        denied.editText(); denied.openReviewerPicker()
        XCTAssertFalse(denied.textEditorPresented)
        XCTAssertFalse(denied.reviewerPickerPresented)
        denied.cancel()
    }

    func testReviewOwnsItsConversationsRatherThanInterleavingCommentDates() throws {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        let activity = try decoder.decode([PRActivity].self, from: Data("""
        [{"__typename":"PullRequestReview","id":"review-a","body":"","state":"COMMENTED","createdAt":"2026-10-08T01:00:00Z","author":{"login":"morgan"},"comments":{"totalCount":1}},
         {"__typename":"IssueComment","id":"issue","body":"Separate discussion","createdAt":"2026-10-08T01:30:00Z","author":{"login":"morgan"}},
         {"__typename":"PullRequestReview","id":"review-b","body":"Another review","state":"COMMENTED","createdAt":"2026-10-08T03:00:00Z","author":{"login":"morgan"},"comments":{"totalCount":0}}]
        """.utf8))
        let threadJSON = """
        [{"id":"thread","path":"Audio.swift","isResolved":true,"isOutdated":false,"viewerCanReply":true,"viewerCanUnresolve":true,
          "comments":{"nodes":[
            {"id":"root","body":"Why?","url":"https://github.com/orbit/nova/pull/42#discussion_r1","createdAt":"2026-10-08T00:30:00Z","author":{"login":"morgan"},"pullRequestReview":{"id":"review-a"}},
            {"id":"reply","body":"Because","url":"https://github.com/orbit/nova/pull/42#discussion_r2","createdAt":"2026-10-08T02:00:00Z","author":{"login":"alex"},"pullRequestReview":{"id":"other-review"}}],"pageInfo":{"hasNextPage":false}}}]
        """
        let threads = try decoder.decode([PRThread].self, from: Data(threadJSON.utf8))
        let address = try XCTUnwrap(PullRequestAddress(url: URL(string: "https://github.com/orbit/nova/pull/42")!, host: "github.com"))
        let rows = PRViewerRow.prepare(address: address, summary: nil, activity: activity, threads: threads)
        XCTAssertEqual(rows.map(\.id), ["activity-heading", "review-a", "root", "reply", "issue", "review-b"])
        XCTAssertEqual(rows.first { $0.id == "review-a" }?.kind, "review", "Empty review bodies need a review header, not an empty comment card")
        XCTAssertEqual(rows.first { $0.id == "root" }?.parentID, "review-a")
        XCTAssertEqual(rows.first { $0.id == "reply" }?.parentID, "root", "A reply remains in the starter's conversation even when posted under another review")
        XCTAssertTrue(rows.first { $0.id == "review-a" }?.badgeResolved == true)
        XCTAssertTrue(rows.first { $0.id == "root" }?.badgeResolved == true)
        XCTAssertFalse(rows.first { $0.id == "root" }?.defaultExpanded ?? true)
        XCTAssertFalse(rows.first { $0.id == "review-a" }?.defaultExpanded ?? true)
        XCTAssertTrue(rows.first { $0.id == "issue" }?.defaultExpanded == true)
        XCTAssertFalse(rows.first { $0.id == "review-b" }?.badgeResolved == true)
        let unloaded = PRViewerRow.prepare(address: address, summary: nil, activity: [], threads: threads)
        XCTAssertEqual(unloaded.map(\.id), ["activity-heading", "root", "reply"])
        XCTAssertNil(unloaded.first { $0.id == "root" }?.parentID, "Threads must remain visible before their review page arrives")
        var open = threads
        open[0].isResolved = false
        let reopened = PRViewerRow.prepare(address: address, summary: nil, activity: activity, threads: open)
        XCTAssertFalse(reopened.first { $0.id == "review-a" }?.badgeResolved == true)
        let outdated = try decoder.decode([PRThread].self, from: Data(threadJSON.replacingOccurrences(of: "\"isResolved\":true", with: "\"isResolved\":false").replacingOccurrences(of: "\"isOutdated\":false", with: "\"isOutdated\":true").utf8))
        let completed = PRViewerRow.prepare(address: address, summary: nil, activity: activity, threads: outdated)
        XCTAssertTrue(completed.first { $0.id == "review-a" }?.badgeResolved == true)
        XCTAssertFalse(completed.first { $0.id == "root" }?.defaultExpanded ?? true)
        XCTAssertFalse(completed.first { $0.id == "review-a" }?.defaultExpanded ?? true)
    }

    func testCloseCancelsLateLoadingAndRefreshRejectsOldResults() async throws {
        let service = DelayedPRViewerService()
        let model = makeModel(service: service)
        model.refresh()
        try await wait { await service.waitingCount == 1 }
        model.refresh()
        try await wait { await service.waitingCount == 2 }
        try await service.completeFirst(title: "Old response")
        try await Task.sleep(for: .milliseconds(30))
        XCTAssertNil(model.summary)
        try await service.completeFirst(title: "Current response")
        try await wait { model.summary?.title == "Current response" }
        model.refresh()
        try await wait { await service.waitingCount == 1 }
        model.cancel()
        try await service.completeFirst(title: "After close")
        try await Task.sleep(for: .milliseconds(30))
        XCTAssertEqual(model.summary?.title, "Current response")
        XCTAssertTrue(model.loading.isEmpty)
    }

    func testCheckHeaderCountsSuccessFailureRunningAndNeutralStates() throws {
        let checks = try JSONDecoder().decode([PRCheck].self, from: Data("""
        [{"name":"Passed","status":"COMPLETED","conclusion":"SUCCESS"},
         {"context":"Status success","state":"SUCCESS"},
         {"name":"Failed","status":"COMPLETED","conclusion":"FAILURE"},
         {"context":"Status error","state":"ERROR"},
         {"name":"Timed out","status":"COMPLETED","conclusion":"TIMED_OUT"},
         {"name":"Running","status":"IN_PROGRESS"},
         {"name":"Queued","status":"QUEUED"},
         {"context":"Status pending","state":"PENDING"},
         {"name":"Skipped","status":"COMPLETED","conclusion":"SKIPPED"},
         {"name":"Cancelled","status":"COMPLETED","conclusion":"CANCELLED"},
         {"name":"Unknown completed","status":"COMPLETED"}]
        """.utf8))
        let counts = PRViewerCheckCounts(checks)
        XCTAssertEqual(counts.succeeded, 2)
        XCTAssertEqual(counts.failed, 3)
        XCTAssertEqual(counts.running, 3)
        XCTAssertEqual(counts.neutral, 3)
        let empty = PRViewerCheckCounts([])
        XCTAssertEqual(empty.failed + empty.succeeded + empty.running + empty.neutral, 0)
    }

    func testCommentDraftsAndThreadActionsUpdateLoadedConversation() async throws {
        let failed = makeModel(service: PRViewerFixtureService(failReply: true))
        failed.refresh()
        try await wait { failed.rows.count == 7 }
        failed.compose(threadID: "thread-1")
        failed.composerDraft = "Please keep this draft."
        failed.submitComment()
        try await wait { failed.errors["Comment"] != nil }
        XCTAssertTrue(failed.composerPresented)
        XCTAssertEqual(failed.composerDraft, "Please keep this draft.")
        failed.composerPresented = false
        failed.compose()
        failed.composerDraft = "A separate PR comment"
        failed.compose(threadID: "thread-1")
        XCTAssertEqual(failed.composerDraft, "Please keep this draft.")
        failed.cancel()

        let model = makeModel(service: PRViewerFixtureService())
        model.refresh()
        try await wait { model.rows.count == 7 }
        model.compose(threadID: "unknown-thread")
        XCTAssertFalse(model.composerPresented)
        model.compose(threadID: "thread-1")
        model.composerDraft = "A new thread reply"
        model.submitComment()
        model.submitComment()
        try await wait { model.rows.contains { $0.body == "A new thread reply" } }
        XCTAssertEqual(model.threads[0].comments.nodes.filter { $0.body == "A new thread reply" }.count, 1)
        XCTAssertEqual(model.activityCursor, "page-2")
        XCTAssertFalse(model.composerPresented)
        XCTAssertEqual(model.composerDraft, "")
        XCTAssertEqual(model.focusedRowID, "reply-98")
        model.toggleResolved("thread-1")
        try await wait { model.threads.first?.isResolved == true && model.loading.isEmpty }
        XCTAssertTrue(model.rows.filter { $0.threadID == "thread-1" }.allSatisfy(\.isResolved))
        model.toggleResolved("thread-1")
        try await wait { model.threads.first?.isResolved == false && model.loading.isEmpty }
        model.compose()
        model.composerDraft = "A new PR comment"
        model.submitComment()
        try await wait { model.activity.contains { $0.body == "A new PR comment" } }
        XCTAssertEqual(model.activityCursor, "page-2")
        model.cancel()
    }

    private func makeModel(service: any PullRequestDetailLoading) -> PRViewerModel {
        PRViewerModel(address: PullRequestAddress(url: URL(string: "https://github.com/orbit/nova/pull/42")!, host: "github.com")!, service: service)
    }

    private func wait(_ message: String = "Viewer did not reach the expected state", _ condition: () async -> Bool) async throws {
        for _ in 0..<1000 {
            if await condition() { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTFail(message)
        throw CancellationError()
    }

}

struct PRViewerFixtureService: PullRequestDetailLoading {
    var eventCount = 3
    var title = "Fix audio initialization order during call joins"
    var completedChecksOnly = false
    var failReply = false
    var threadCount = 1
    var failReaction = false
    var reactionRecorder: PRViewerReactionRecorder? = nil
    var mergeable = "MERGEABLE"
    var state = "OPEN"
    var descriptionTasks = false
    var canUpdateDescription = true
    var failDescription = false
    var descriptionRecorder: PRViewerDescriptionRecorder? = nil
    var longDescription = false
    var failTextUpdate = false
    var failReviewerSearch = false
    var failReviewRequest = false
    var editRecorder: PRViewerEditRecorder? = nil
    var threadBody = "Why is this changing?"
    var headRefName = "fix/audio-initialization"
    var teamReviewRequest = false
    var isDraft = true
    var mergeBlocked: Bool? = nil
    var mergeRecorder: PRViewerMergeRecorder? = nil
    var diffRecorder: PRDiffFixtureRecorder? = nil
    var diffFileCount = 4
    var diffFilePaths: [String]? = nil
    var diffLinesPerFile = 0
    var diffEmptyFiles = false
    var diffReviewThreads = false
    var diffThreadPath = "Sources/Video.SWIFT"
    var pagedDiffs: PRDiffPagedFixtureService? = nil
    var deletionRecorder: PRViewerDeletionRecorder? = nil
    private let server = PRViewerFixtureWrites()

    func summary(_ address: PullRequestAddress) async throws -> PRSummary {
        var result = try Self.makeSummary(title: title, completedChecksOnly: completedChecksOnly, mergeable: mergeable, state: state, descriptionTasks: descriptionTasks, canUpdateDescription: canUpdateDescription, headRefName: headRefName, isDraft: isDraft, mergeBlocked: mergeBlocked)
        if let update = await mergeRecorder?.result { result.state = update.state; result.autoMergeRequest = update.autoMergeRequest }
        if teamReviewRequest {
            result.reviewRequests = try Self.decode(["nodes": [["id": "RR-team", "requestedReviewer": ["__typename": "Team"]]], "pageInfo": ["hasNextPage": false]])
        }
        if longDescription {
            result.body = String(repeating: "A paragraph in the long PR description.\n\n", count: 150) + result.body
            result.bodyHTML = String(repeating: "<p>A paragraph in the long PR description.</p>", count: 150) + (result.bodyHTML ?? "")
        }
        if let text = await server.text {
            result.title = text.title; result.body = text.body; result.bodyHTML = text.bodyHTML
        }
        if let description = await server.description {
            result.body = description.body; result.bodyHTML = description.bodyHTML
        }
        if let reviewers = await server.reviewers { result.reviewRequests = reviewers.reviewRequests }
        return result
    }

    func merge(_ address: PullRequestAddress, request: PRMergeRequest) async throws -> PRMergeUpdate {
        try await XCTUnwrap(mergeRecorder).record(request)
    }

    static func makeSummary(title: String = "Fix audio initialization order during call joins", completedChecksOnly: Bool = false, mergeable: String = "MERGEABLE", state: String = "OPEN", descriptionTasks: Bool = false, canUpdateDescription: Bool = true, headRefName: String = "fix/audio-initialization", isDraft: Bool = true, mergeBlocked: Bool? = nil) throws -> PRSummary {
        var payload: [String: Any] = [
            "id": "PR-42", "locked": false, "title": title, "body": "<!-- HIDDEN_BOT_METADATA -->\n## Goal\nPrepare the audio session **before capture starts**.\n\n## Summary\n- Activate the audio session before capture starts.\n- Preserve cancellation checks.\n- Add focused regression coverage.\n\n## Implementation\n`CallAudioSession` applies the category and activation before microphone changes.\n\n```swift\nawait audioSession.activate()\ntry Task.checkCancellation()\n```\n\n## Validation\nFocused tests and app builds passed. [View the issue](https://github.com/orbit/nova/issues/7).",
            "bodyHTML": "<!-- HIDDEN_BOT_METADATA --><script>window.untrustedRan = true</script><a href=\"javascript:window.untrustedRan=true\">Unsafe link</a><div class=\"markdown-alert markdown-alert-important\"><p class=\"markdown-alert-title\">Important</p><h2>Draft PR not reviewed</h2><ul class=\"contains-task-list\"><li class=\"task-list-item\"><input type=\"checkbox\" disabled> Trigger a manual review</li></ul></div><table><thead><tr><th>Status</th></tr></thead><tbody><tr><td>Draft</td></tr></tbody></table><details><summary>Configuration</summary><pre><code>drafts: true</code></pre></details><p><a href=\"https://github.com/orbit/nova/issues/7\">Issue</a></p>",
            "state": state, "isDraft": isDraft, "createdAt": "2026-10-08T00:00:00Z", "author": ["login": "alex", "url": "https://github.com/alex", "avatarUrl": "https://avatars.githubusercontent.com/u/583231?s=56"],
            "headRefName": headRefName, "baseRefName": "develop", "additions": 533, "deletions": 40, "changedFiles": 5,
            "mergeable": mergeable, "reviewDecision": "REVIEW_REQUIRED",
            "commits": ["totalCount": 2, "nodes": [["commit": ["statusCheckRollup": ["contexts": ["nodes": completedChecksOnly ? (0..<15).map { ["name": "Test Core \($0)", "status": "COMPLETED", "conclusion": "SUCCESS"] } + [["name": "Skipped check", "status": "COMPLETED", "conclusion": "SKIPPED"]] : [
                ["name": "Test Core (Debug)", "status": "IN_PROGRESS", "detailsUrl": "https://github.com/orbit/nova/actions/runs/1"],
                ["name": "Test SwiftUI (Debug)", "status": "QUEUED"],
                ["name": "Automated Code Review", "status": "COMPLETED", "conclusion": "SUCCESS"],
                ["context": "Quality Gate", "state": "SUCCESS", "targetUrl": "https://github.com/orbit/nova/pull/42"],
                ["name": "Failed check", "status": "COMPLETED", "conclusion": "FAILURE"],
                ["name": "Skipped check", "status": "COMPLETED", "conclusion": "SKIPPED"]
            ], "pageInfo": ["hasNextPage": false]]]]]]]
        ]
        if descriptionTasks {
            payload["viewerCanUpdate"] = canUpdateDescription
            payload["body"] = "## Checklist\r\n- [ ] Ship **safely**\r\n- [x] Keep `code` and 👩‍💻\r\n"
            payload["bodyHTML"] = "<h2>Checklist</h2><ul><li class='task-list-item'><input type='checkbox' disabled> Ship <strong>safely</strong></li><li class='task-list-item'><input type='checkbox' checked disabled> Keep <code>code</code> and 👩‍💻</li></ul>"
        }
        if let mergeBlocked {
            payload["headRefOid"] = "head1"
            payload["mergeStateStatus"] = mergeBlocked ? "BLOCKED" : "CLEAN"
            payload["isMergeQueueEnabled"] = false
            payload["viewerCanMergeAsAdmin"] = true
            payload["viewerCanEnableAutoMerge"] = true
            payload["viewerCanDisableAutoMerge"] = true
            payload["repository"] = ["mergeCommitAllowed": true, "squashMergeAllowed": true, "rebaseMergeAllowed": true, "autoMergeAllowed": true, "viewerPermission": "WRITE"]
        }
        return try decode(payload)
    }

    func checks(_ address: PullRequestAddress, after: String?) async throws -> PRCheckPage {
        let result = try await summary(address)
        return PRCheckPage(headRefOid: result.headRefOid, checks: PRConnection(
            nodes: result.checks, pageInfo: result.checksPageInfo ?? PRPageInfo(hasNextPage: false, endCursor: nil)
        ))
    }

    func activity(_ address: PullRequestAddress, after: String?) async throws -> PRConnection<PRActivity> {
        let indices = after == nil ? Array(0..<eventCount) : [eventCount]
        var nodes: [[String: Any]] = []
        for index in indices {
            var node: [String: Any] = [:]
            node["__typename"] = index == 1 ? "PullRequestReview" : "IssueComment"
            node["id"] = "event-\(index)"
            if index % 4 == 0 {
                node["body"] = String(repeating: "## Review notes\nThis is a **long comment** with `inline code`.\n- Keep initialization ordered.\n- Preserve cancellation.\n\n", count: 24)
                node["bodyHTML"] = String(repeating: "<h2>Review notes</h2><p>This is a <strong>long comment</strong> with <code>inline code</code>.</p><ul><li>Keep initialization ordered.</li><li>Preserve cancellation.</li></ul>", count: 24)
            } else {
                node["body"] = "This change looks good. Please keep the regression for **session activation order**.\n\n```swift\ntry await session.activate()\n```"
                node["bodyHTML"] = "<p>This change looks good. Please keep the regression for <strong>session activation order</strong>.</p><pre><code>try await session.activate()</code></pre>"
            }
            node["url"] = "https://github.com/orbit/nova/pull/42#issuecomment-\(index)"
            node["createdAt"] = "2026-10-08T01:00:00Z"
            node["author"] = ["login": index % 4 == 0 ? "review-bot" : "morgan", "url": "https://github.com/morgan", "avatarUrl": "https://avatars.githubusercontent.com/u/583231?s=56"]
            node["state"] = "COMMENTED"
            node["viewerCanReact"] = true
            node["viewerDidAuthor"] = index == 0
            node["viewerCanDelete"] = true
            node["reactionGroups"] = [["content": "THUMBS_UP", "viewerHasReacted": false, "reactors": ["totalCount": 2]]]
            if index == 1 {
                node["comments"] = ["totalCount": threadCount]
                node["body"] = ""
                node["bodyHTML"] = ""
            }
            if index == 2 {
                node = ["__typename": "PullRequestCommit", "commit": ["oid": "abcdef123456789", "messageHeadline": "Fix audio initialization order", "committedDate": "2026-10-08T01:00:00Z", "url": "https://github.com/orbit/nova/commit/abcdef123456789", "author": ["name": "Morgan", "user": ["login": "morgan", "url": "https://github.com/morgan", "avatarUrl": "https://avatars.githubusercontent.com/u/583231?s=56"]]]]
            } else if index == 3 {
                node = ["__typename": "ConvertToDraftEvent", "id": "draft-event", "createdAt": "2026-10-08T01:00:00Z", "actor": ["login": "alex", "url": "https://github.com/alex"]]
            }
            nodes.append(node)
        }
        let pageInfo: [String: Any] = after == nil ? ["hasNextPage": true, "endCursor": "page-2"] : ["hasNextPage": false]
        let page: PRConnection<PRActivity> = try Self.decode(["nodes": nodes, "pageInfo": pageInfo])
        let reactions = await server.reactions
        let entries = page.nodes.map { entry in
            var entry = entry
            if let result = reactions[entry.id] { entry.reactionGroups = result.reactionGroups }
            return entry
        }
        return PRConnection(nodes: entries, pageInfo: page.pageInfo)
    }

    func threads(_ address: PullRequestAddress, after: String?) async throws -> PRConnection<PRThread> {
        try await threadPage()
    }

    private func threadPage() async throws -> PRConnection<PRThread> {
        if diffReviewThreads {
            let nodes: [[String: Any]] = (0..<3).map { index in
                ["id": "thread-\(index + 1)", "path": diffThreadPath, "line": index == 2 ? NSNull() : index == 1 ? 5_500 : 42,
                 "diffSide": index == 1 ? "LEFT" : "RIGHT", "startLine": index == 0 ? 40 : NSNull(), "startDiffSide": "RIGHT", "originalLine": 600,
                 "isResolved": index == 2, "isOutdated": index == 2, "viewerCanReply": true, "viewerCanResolve": index != 2, "viewerCanUnresolve": index == 2,
                 "comments": ["nodes": [Self.comment(index * 3, body: index == 0 ? threadBody : "Inline thread \(index + 1)", reviewID: "event-1")], "pageInfo": ["hasNextPage": index == 0, "endCursor": "reply-page-2"]]]
            }
            return try Self.decode(["nodes": nodes, "pageInfo": ["hasNextPage": false]])
        }
        let nodes: [[String: Any]] = (0..<threadCount).map { index in
            ["id": "thread-\(index + 1)", "path": "Sources/Audio/CallAudioSession.swift", "line": 586 + index, "isResolved": false, "isOutdated": false, "viewerCanReply": true, "viewerCanResolve": true, "viewerCanUnresolve": false,
             "comments": ["nodes": [Self.comment(index * 3, body: threadBody, reviewID: "event-1"), Self.comment(index * 3 + 1, body: "The final transport must be ready before capture starts.")], "pageInfo": ["hasNextPage": true, "endCursor": "reply-page-2"]]]
        }
        let page: PRConnection<PRThread> = try Self.decode(["nodes": nodes, "pageInfo": ["hasNextPage": false]])
        let resolutions = await server.resolutions
        let threads = page.nodes.map { thread in
            var thread = thread
            if let result = resolutions[thread.id] {
                thread.isResolved = result.isResolved
                thread.viewerCanResolve = result.viewerCanResolve
                thread.viewerCanUnresolve = result.viewerCanUnresolve
            }
            return thread
        }
        return PRConnection(nodes: threads, pageInfo: page.pageInfo)
    }

    func replies(threadID: String, after: String?) async throws -> PRConnection<PRComment> {
        let later: PRConnection<PRComment> = try Self.decode(["nodes": [Self.comment(2, body: "A later reply")], "pageInfo": ["hasNextPage": false]])
        let first = after == nil ? try await threadPage().nodes.first(where: { $0.id == threadID })?.comments.nodes ?? [] : []
        let reactions = await server.reactions
        let replies = await server.replies[threadID] ?? []
        let comments = (first + later.nodes + replies).map { comment in
            var comment = comment
            if let result = reactions[comment.id] { comment.reactionGroups = result.reactionGroups }
            return comment
        }
        return PRConnection(nodes: comments, pageInfo: later.pageInfo)
    }

    func addComment(pullRequestID: String, body: String) async throws -> PRComment {
        try Self.decode(Self.comment(99, body: body))
    }
    func reply(threadID: String, body: String) async throws -> PRComment {
        if failReply { throw GitHubAPIClientError.invalidResponse(message: "Could not post reply") }
        var result = Self.comment(98, body: body)
        if body == "Ready 👍🏽 👩‍💻 🇬🇷 👨‍👩‍👧‍👦 :rocket:" { result["bodyHTML"] = "<p dir=\"auto\">Ready 👍🏽 👩‍💻 🇬🇷 👨‍👩‍👧‍👦 🚀</p>" }
        let comment: PRComment = try Self.decode(result)
        await server.record(comment, threadID: threadID)
        return comment
    }
    func deleteComment(commentID: String) async throws {
        try await XCTUnwrap(deletionRecorder).delete(commentID)
    }
    func setResolved(threadID: String, resolved: Bool) async throws -> PRThreadResolution {
        let result: PRThreadResolution = try Self.decode(["id": threadID, "isResolved": resolved, "viewerCanResolve": !resolved, "viewerCanUnresolve": resolved])
        await server.record(result)
        return result
    }

    func setReaction(subjectID: String, content: PRReactionContent, added: Bool) async throws -> PRReactionSubject {
        await reactionRecorder?.record(content)
        try await Task.sleep(for: .milliseconds(30))
        if failReaction { throw GitHubAPIClientError.invalidResponse(message: "Could not update reaction") }
        let result: PRReactionSubject = try Self.decode(["id": subjectID, "viewerCanReact": true, "reactionGroups": [["content": content.rawValue, "viewerHasReacted": added, "reactors": ["totalCount": added ? 3 : 2]]]])
        await server.record(result)
        return result
    }

    func setDescriptionTask(_ address: PullRequestAddress, offset: Int, checked: Bool, expectedBody: String) async throws -> PRDescriptionUpdate {
        await descriptionRecorder?.record(offset: offset, checked: checked, body: expectedBody)
        try await Task.sleep(for: .milliseconds(100))
        if failDescription { throw GitHubAPIClientError.invalidResponse(message: "Could not update description") }
        let prefix = longDescription ? String(repeating: "<p>A paragraph in the long PR description.</p>", count: 150) : ""
        let result: PRDescriptionUpdate = try Self.decode(["id": "PR-42", "body": (expectedBody as NSString).replacingCharacters(in: NSRange(location: offset, length: 1), with: checked ? "x" : " "), "bodyHTML": prefix + "<h2>Checklist</h2><ul><li class='task-list-item'><input type='checkbox' \(checked ? "checked" : "") disabled> Ship <strong>safely</strong></li><li class='task-list-item'><input type='checkbox' checked disabled> Keep <code>code</code> and 👩‍💻</li></ul>"])
        await server.record(result)
        return result
    }

    func updateText(_ address: PullRequestAddress, title: String, body: String, expectedTitle: String, expectedBody: String) async throws -> PRTextUpdate {
        await editRecorder?.record(title: title, body: body, expectedTitle: expectedTitle, expectedBody: expectedBody)
        try await Task.sleep(for: .milliseconds(100))
        if failTextUpdate { throw GitHubAPIClientError.invalidResponse(message: "Could not update PR text") }
        let result: PRTextUpdate = try Self.decode(["id": "PR-42", "title": title, "body": body, "bodyHTML": "<p>Saved description from GitHub</p>"])
        await server.record(result)
        return result
    }

    func reviewers(_ address: PullRequestAddress, query: String, after: String?) async throws -> PRConnection<PRReviewer> {
        await editRecorder?.record(query: query)
        if failReviewerSearch { throw GitHubAPIClientError.invalidResponse(message: "Could not search reviewers") }
        let users: [[String: Any]] = after != nil ? [["id": "U2", "login": "sam", "name": "Sam"]] : [["id": "U1", "login": "morgan", "name": "Morgan", "avatarUrl": "https://avatars.githubusercontent.com/u/583231?s=56"], ["id": "AUTHOR", "login": "alex"]]
        return try Self.decode(["nodes": query.isEmpty ? users : users.filter { ($0["login"] as? String)?.contains(query) == true }, "pageInfo": ["hasNextPage": after == nil, "endCursor": "users-page-2"]])
    }

    func requestReviewers(_ address: PullRequestAddress, userIDs: [String]) async throws -> PRReviewersUpdate {
        await editRecorder?.record(userIDs: userIDs)
        try await Task.sleep(for: .milliseconds(100))
        if failReviewRequest { throw GitHubAPIClientError.invalidResponse(message: "Could not request review") }
        let result: PRReviewersUpdate = try Self.decode(["id": "PR-42", "reviewRequests": ["nodes": [["id": "RR1", "requestedReviewer": ["id": "U1", "login": "morgan", "avatarUrl": "https://avatars.githubusercontent.com/u/583231?s=56"]]], "pageInfo": ["hasNextPage": false]]])
        await server.record(result)
        return result
    }

    private static func comment(_ index: Int, body: String, reviewID: String? = nil) -> [String: Any] {
        var result: [String: Any] = ["id": "reply-\(index)", "body": body, "bodyHTML": "<p>\(body)</p>", "url": "https://github.com/orbit/nova/pull/42#discussion_r\(index)", "createdAt": "2026-10-08T02:00:00Z", "author": ["login": "morgan", "url": "https://github.com/morgan", "avatarUrl": "https://avatars.githubusercontent.com/u/583231?s=56"]]
        if let reviewID { result["pullRequestReview"] = ["id": reviewID] }
        result["viewerCanReact"] = index != 2
        result["viewerDidAuthor"] = index == 0 || index == 2
        result["viewerCanDelete"] = index != 6
        result["reactionGroups"] = [["content": "THUMBS_UP", "viewerHasReacted": false, "reactors": ["totalCount": 2]]]
        return result
    }
    fileprivate static func decode<T: Decodable>(_ value: [String: Any]) throws -> T {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        return try decoder.decode(T.self, from: JSONSerialization.data(withJSONObject: value))
    }
}

private actor PRViewerFixtureWrites {
    private(set) var text: PRTextUpdate?
    private(set) var description: PRDescriptionUpdate?
    private(set) var reviewers: PRReviewersUpdate?
    private(set) var reactions: [String: PRReactionSubject] = [:]
    private(set) var resolutions: [String: PRThreadResolution] = [:]
    private(set) var replies: [String: [PRComment]] = [:]

    func record(_ result: PRTextUpdate) { text = result; description = nil }
    func record(_ result: PRDescriptionUpdate) { description = result }
    func record(_ result: PRReviewersUpdate) { reviewers = result }
    func record(_ result: PRReactionSubject) { reactions[result.id] = result }
    func record(_ result: PRThreadResolution) { resolutions[result.id] = result }
    func record(_ result: PRComment, threadID: String) { replies[threadID, default: []].append(result) }
}

actor PRViewerReactionRecorder {
    private(set) var contents: [PRReactionContent] = []
    func record(_ content: PRReactionContent) { contents.append(content) }
}

actor PRViewerDeletionRecorder {
    private(set) var requests: [String] = []
    private var fails = false
    func failNext() { fails = true }
    func delete(_ id: String) async throws {
        requests.append(id)
        try await Task.sleep(for: .milliseconds(200))
        if fails { fails = false; throw GitHubAPIClientError.invalidResponse(message: "Could not delete comment") }
    }
}

actor PRViewerDescriptionRecorder {
    struct Write { let offset: Int; let checked: Bool; let body: String }
    private(set) var writes: [Write] = []
    func record(offset: Int, checked: Bool, body: String) { writes.append(Write(offset: offset, checked: checked, body: body)) }
}

actor PRViewerMergeRecorder {
    private(set) var requests: [PRMergeRequest] = []
    private(set) var result: PRMergeUpdate?
    private var shouldFail = false
    func failNext() { shouldFail = true }
    func record(_ request: PRMergeRequest) throws -> PRMergeUpdate {
        requests.append(request)
        if shouldFail { shouldFail = false; throw GitHubAPIClientError.invalidResponse(message: "Required review changed") }
        let automatic: Any = request.action == .enableAutoMerge ? ["mergeMethod": request.method.rawValue] : NSNull()
        let update: PRMergeUpdate = try PRViewerFixtureService.decode(["id": "PR-42", "state": request.action == .merge ? "MERGED" : "OPEN", "autoMergeRequest": automatic])
        result = update
        return update
    }
}

actor PRViewerEditRecorder {
    struct TextWrite { let title: String; let body: String; let expectedTitle: String; let expectedBody: String }
    private(set) var texts: [TextWrite] = []
    private(set) var queries: [String] = []
    private(set) var reviewers: [[String]] = []
    func record(title: String, body: String, expectedTitle: String, expectedBody: String) { texts.append(TextWrite(title: title, body: body, expectedTitle: expectedTitle, expectedBody: expectedBody)) }
    func record(query: String) { queries.append(query) }
    func record(userIDs: [String]) { reviewers.append(userIDs) }
}

private actor DelayedPRViewerService: PullRequestDetailLoading {
    func merge(_ address: PullRequestAddress, request: PRMergeRequest) async throws -> PRMergeUpdate { try await PRViewerFixtureService().merge(address, request: request) }
    private var pending: [CheckedContinuation<PRSummary, Never>] = []
    var waitingCount: Int { pending.count }
    func summary(_ address: PullRequestAddress) async throws -> PRSummary {
        await withCheckedContinuation { pending.append($0) }
    }
    func completeFirst(title: String) throws { pending.removeFirst().resume(returning: try PRViewerFixtureService.makeSummary(title: title)) }
    func checks(_ address: PullRequestAddress, after: String?) async throws -> PRCheckPage { try await PRViewerFixtureService().checks(address, after: after) }
    func activity(_ address: PullRequestAddress, after: String?) async throws -> PRConnection<PRActivity> { try await PRViewerFixtureService().activity(address, after: after) }
    func threads(_ address: PullRequestAddress, after: String?) async throws -> PRConnection<PRThread> { try await PRViewerFixtureService().threads(address, after: after) }
    func replies(threadID: String, after: String?) async throws -> PRConnection<PRComment> { try await PRViewerFixtureService().replies(threadID: threadID, after: after) }
    func addComment(pullRequestID: String, body: String) async throws -> PRComment { try await PRViewerFixtureService().addComment(pullRequestID: pullRequestID, body: body) }
    func reply(threadID: String, body: String) async throws -> PRComment { try await PRViewerFixtureService().reply(threadID: threadID, body: body) }
    func deleteComment(commentID: String) async throws { try await PRViewerFixtureService().deleteComment(commentID: commentID) }
    func setResolved(threadID: String, resolved: Bool) async throws -> PRThreadResolution { try await PRViewerFixtureService().setResolved(threadID: threadID, resolved: resolved) }
    func setReaction(subjectID: String, content: PRReactionContent, added: Bool) async throws -> PRReactionSubject { try await PRViewerFixtureService().setReaction(subjectID: subjectID, content: content, added: added) }
    func setDescriptionTask(_ address: PullRequestAddress, offset: Int, checked: Bool, expectedBody: String) async throws -> PRDescriptionUpdate { try await PRViewerFixtureService().setDescriptionTask(address, offset: offset, checked: checked, expectedBody: expectedBody) }
    func updateText(_ address: PullRequestAddress, title: String, body: String, expectedTitle: String, expectedBody: String) async throws -> PRTextUpdate { try await PRViewerFixtureService().updateText(address, title: title, body: body, expectedTitle: expectedTitle, expectedBody: expectedBody) }
    func reviewers(_ address: PullRequestAddress, query: String, after: String?) async throws -> PRConnection<PRReviewer> { try await PRViewerFixtureService().reviewers(address, query: query, after: after) }
    func requestReviewers(_ address: PullRequestAddress, userIDs: [String]) async throws -> PRReviewersUpdate { try await PRViewerFixtureService().requestReviewers(address, userIDs: userIDs) }
}
