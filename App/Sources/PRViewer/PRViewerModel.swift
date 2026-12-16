import AppKit
import GitHubCoreModels
import Observation

@MainActor
@Observable
final class PRViewerModel {
    let address: PullRequestAddress
    let diffs: PRDiffModel?
    let reviewDraft = PRReviewDraft()
    var showsDiffs = false {
        didSet {
            guard oldValue != showsDiffs else { return }
            if showsDiffs { diffs?.load() }
            else { diffs?.pausePatches() }
        }
    }
    private let service: any PullRequestDetailLoading
    private(set) var summary: PRSummary?
    private(set) var activity: [PRActivity] = []
    private(set) var threads: [PRThread] = [] { didSet { threadRevision += 1 } }
    private(set) var threadRevision = 0
    private(set) var checks: [PRCheck] = []
    private(set) var actionsCheckRevision: PullRequestActionsRevision?
    var actionsCheckProvider: (any ActionsCheckProviding<PullRequestActionsRevision>)? {
        service as? any ActionsCheckProviding<PullRequestActionsRevision>
    }
    private(set) var rows: [PRViewerRow] = []
    private(set) var revision = 0
    private(set) var loading: Set<String> = []
    private(set) var errors: [String: String] = [:]
    private(set) var activityCursor: String?
    private(set) var threadsCursor: String?
    private(set) var checksCursor: String?
    private(set) var focusedRowID: String?
    private(set) var focusRevision = 0
    private(set) var pendingCommentURL: URL?
    var composerPresented = false
    var deleteConfirmationPresented = false
    private(set) var pendingCommentDeletionID: String?
    private var deletedCommentIDs: Set<String> = []
    var commentEditorPresented = false
    private(set) var editingCommentID: String?
    private var commentEditDrafts: [String: PRCommentEditDraft] = [:]
    var lifecycleConfirmationPresented = false
    private(set) var lifecycleConfirmation: PRLifecycleConfirmation?
    var textEditorPresented = false
    var titleDraft = ""
    var descriptionDraft = ""
    var mergeMethod: PRMergeMethod = .squash
    var bypassMergeRules = false
    var mergeConfirmationPresented = false
    private(set) var pendingMerge: PRMergeRequest?
    private(set) var mergeAwaitingConfirmation = false
    private var editingSummary: PRSummary?
    var reviewerPickerPresented = false
    var reviewerQuery = ""
    private(set) var reviewerCandidates: [PRReviewer] = []
    private(set) var reviewersCursor: String?
    private(set) var selectedReviewers: [PRReviewer] = []
    private(set) var composerThreadID: String?
    private var drafts: [String: String] = [:]
    private var uncertainComments: [String: PRCommentConfirmation] = [:]
    var awaitingCommentConfirmation: Bool { uncertainComments[composerDraftKey] != nil }
    private var composerDraftKey: String { composerThreadID ?? "pull-request" }
    var composerDraft: String {
        get { drafts[composerDraftKey] ?? "" }
        set { drafts[composerDraftKey] = newValue }
    }
    var isWriting: Bool { lifecycleBusy || commentEditBusy || reviewBusy || diffs?.isWriting == true || loading.contains("Merge") || loading.contains("Description") || loading.contains("PR text") || loading.contains("Request review") || loading.contains("Comment") || loading.contains { $0.hasPrefix("Resolve:") || $0.hasPrefix("Reaction:") || $0.hasPrefix("Delete:") } }
    var canEditText: Bool { summary?.viewerCanUpdate == true && summary?.id != nil && !isWriting && !loading.contains("Summary") }
    var canSaveText: Bool {
        canEditText && !titleDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty &&
        (titleDraft != editingSummary?.title || descriptionDraft != editingSummary?.body)
    }
    var sidebarReviews: [PRActivity] {
        let pending = Set(summary?.reviewRequests?.nodes.compactMap { $0.requestedReviewer?.login.lowercased() } ?? [])
        var seen: Set<String> = []
        return activity.reversed().filter { review in
            let login = review.author?.login.lowercased() ?? review.id
            return review.kind == "PullRequestReview" && !pending.contains(login) && seen.insert(login).inserted
        }.reversed()
    }
    var canComment: Bool { summary?.id != nil && summary?.locked != true && !loading.contains("Merge") }
    var canSubmitComment: Bool {
        !isWriting && !awaitingCommentConfirmation && !composerDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty &&
        (composerThreadID == nil ? canComment && !loading.contains("Summary") :
            !loading.contains("Threads") && threads.contains { $0.id == composerThreadID && $0.viewerCanReply == true })
    }
    @ObservationIgnored private var tasks: [String: Task<Void, Never>] = [:]
    @ObservationIgnored private var requestIDs: [String: UUID] = [:]
    @ObservationIgnored private var refreshReads: Set<String> = []
    @ObservationIgnored private var activityPages = 0
    @ObservationIgnored private var threadPages = 0
    @ObservationIgnored private var checkPages = 0
    @ObservationIgnored private var checksHead: String?
    @ObservationIgnored private var replyPages: [String: Int] = [:]
    @ObservationIgnored private var confirmedActivity: [String: PRActivity] = [:]
    @ObservationIgnored private var confirmedReplies: [String: [PRComment]] = [:]
    @ObservationIgnored private var preparation: Task<Void, Never>?
    @ObservationIgnored private var generation = UUID()
    @ObservationIgnored private var preparationID = UUID()

    init(address: PullRequestAddress, service: any PullRequestDetailLoading) {
        self.address = address
        self.service = service
        diffs = (service as? any PullRequestDiffLoading).map { PRDiffModel(address: address, service: $0) }
        diffs?.onLineComment = { [weak self] in self?.revalidate([.activity, .threads, .listing]) }
    }

    func refresh() {
        guard !isWriting else { return }
        if !showsDiffs { diffs?.reset() }
        reloadSummary(fresh: summary != nil || loading.contains("Summary"))
        loadActivity(refresh: true)
        loadThreads(refresh: true, refreshReplies: true)
        loadChecks(refresh: true)
        if showsDiffs { diffs?.refresh() }
    }

    func refreshCurrentSection() {
        guard !isWriting else { return }
        if showsDiffs {
            diffs?.refresh()
            loadThreads(refresh: true, refreshReplies: true)
        } else {
            refresh()
        }
    }

    func cancel() {
        actionsCheckRevision = nil
        diffs?.cancel()
        generation = UUID()
        preparationID = UUID()
        tasks.values.forEach { $0.cancel() }
        tasks = [:]
        requestIDs = [:]
        preparation?.cancel()
        preparation = nil
        loading = []
    }

    func loadSummary() {
        guard !isWriting else { return }
        errors["Description"] = nil
        reloadSummary(fresh: true)
    }

    private func reloadSummary(fresh: Bool) {
        if fresh { cancelRead("Summary") }
        request("Summary") { [self] in
            if fresh { await service.invalidate(address, resources: [.summary]) }
            let result = try await service.summary(address)
            return { [self] in
                summary = result
                if let method = result.autoMergeRequest?.mergeMethod { mergeMethod = method }
                else if let methods = result.repository?.methods, !methods.contains(mergeMethod), let first = methods.first { mergeMethod = first }
                if let pendingMerge, !canConfirm(pendingMerge, with: result) { cancelMerge() }
                let requested = Set(result.reviewRequests?.nodes.compactMap { $0.requestedReviewer?.id } ?? [])
                selectedReviewers.removeAll { requested.contains($0.id) }
                reviewerCandidates.removeAll { requested.contains($0.id) }
            }
        }
        prepareRows()
    }

    func loadActivity() { loadActivity(refresh: refreshReads.contains("Activity")) }

    private func loadActivity(refresh: Bool) {
        if refresh { cancelRead("Activity") }
        let cursor = refresh ? nil : activityCursor
        let count = refresh ? max(1, activityPages) : 1
        request("Activity", refreshing: refresh) { [self] in
            if refresh { await service.invalidate(address, resources: [.activity]) }
            let (page, next, loaded) = try await readPages(after: cursor, limit: count) {
                try await service.activity(address, after: $0)
            }
            return { [self] in
                var entries = refresh ? [] : activity
                appendUnique(page, to: &entries, id: \.id)
                for entry in page { confirmedActivity[entry.id] = nil }
                appendUnique(confirmedActivity.values.sorted { $0.createdAt < $1.createdAt }, to: &entries, id: \.id)
                activity = entries.filter { !deletedCommentIDs.contains($0.id) }
                activityCursor = next
                activityPages = refresh ? loaded : activityPages + loaded
            }
        }
    }

    func loadThreads() { loadThreads(refresh: refreshReads.contains("Threads")) }

    private func loadThreads(refresh: Bool, refreshReplies: Bool = false) {
        if refresh { cancelRead("Threads") }
        let cursor = refresh ? nil : threadsCursor
        let count = refresh ? max(1, threadPages) : 1
        request("Threads", refreshing: refresh) { [self] in
            if refresh { await service.invalidate(address, resources: [.threads]) }
            let (page, next, loaded) = try await readPages(after: cursor, limit: count) {
                try await service.threads(address, after: $0)
            }
            return { [self] in
                let byID = Dictionary(threads.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
                var entries = refresh ? [] : threads
                let updated = page.map { thread in
                    var thread = thread
                    if let old = byID[thread.id], replyPages[thread.id] != nil {
                        var comments = keepingNewerCommentEdits(thread.comments.nodes, from: old.comments.nodes)
                        appendUnique(old.comments.nodes, to: &comments, id: \.id)
                        thread.comments = PRConnection(nodes: comments, pageInfo: old.comments.pageInfo)
                    }
                    return thread
                }
                appendUnique(updated, to: &entries, id: \.id)
                threads = entries.compactMap(withoutDeletedComments)
                threadsCursor = next
                threadPages = refresh ? loaded : threadPages + loaded
                if refreshReplies {
                    for thread in threads where replyPages[thread.id] != nil { loadReplies(thread.id, refresh: true) }
                }
            }
        }
    }

    func openDiffThread(_ id: String) {
        guard let diffs, let thread = threads.first(where: { $0.id == id }) else { return }
        diffs.openThread(thread)
        showsDiffs = true
    }

    func reloadThreads() { loadThreads(refresh: true) }

    func loadChecks() { loadChecks(refresh: refreshReads.contains("Checks") || checkPages == 0) }

    func reloadActionsChecks(for revision: PullRequestActionsRevision) {
        guard actionsCheckRevision == revision else { return }
        loadChecks(refresh: true, invalidate: false)
    }

    private func loadChecks(refresh: Bool, invalidate: Bool = true) {
        if refresh { cancelRead("Checks") }
        guard refresh || checksCursor != nil else { return }
        let cursor = refresh ? nil : checksCursor
        let count = refresh ? max(1, checkPages) : 1
        request("Checks", refreshing: refresh) { [self] in
            if refresh && invalidate { await service.invalidate(address, resources: [.checks]) }
            let result = try await readCheckPages(after: cursor, limit: count)
            return { [self] in
                var entries = result.replaces ? [] : checks
                appendUnique(result.nodes, to: &entries, id: \.id)
                checks = entries
                checksCursor = result.cursor
                checksHead = result.head
                actionsCheckRevision = result.actionsRevision
                checkPages = result.replaces ? result.pages : checkPages + result.pages
            }
        }
    }

    private struct CheckPages {
        let nodes: [PRCheck]
        let cursor: String?
        let pages: Int
        let head: String?
        let actionsRevision: PullRequestActionsRevision?
        let replaces: Bool
    }

    private func readCheckPages(after: String?, limit: Int) async throws -> CheckPages {
        var head = checksHead
        var revision = actionsCheckRevision
        do {
            let (nodes, cursor, pages) = try await readPages(after: after, limit: limit) { cursor in
                let result = try await service.viewerChecks(address, after: cursor)
                if cursor == nil {
                    head = result.headRefOid
                    revision = result.actionsRevision
                } else if head != result.headRefOid || revision != result.actionsRevision {
                    throw CheckHeadChanged()
                }
                return result.checks
            }
            return CheckPages(nodes: nodes, cursor: cursor, pages: pages, head: head,
                              actionsRevision: revision, replaces: after == nil)
        } catch is CheckHeadChanged {
            let result = try await service.viewerChecks(address, after: nil)
            let cursor = try result.checks.pageInfo.nextCursor()
            return CheckPages(nodes: result.checks.nodes, cursor: cursor, pages: 1, head: result.headRefOid,
                              actionsRevision: result.actionsRevision, replaces: true)
        }
    }

    private struct CheckHeadChanged: Error {}

    func loadReplies(_ threadID: String) {
        loadReplies(threadID, refresh: refreshReads.contains(threadID))
    }

    private func loadReplies(_ threadID: String, refresh: Bool) {
        if refresh { cancelRead(threadID) }
        guard let thread = threads.first(where: { $0.id == threadID }) else { return }
        let cursor = refresh ? nil : try? thread.comments.pageInfo.nextCursor()
        guard refresh || cursor != nil else { return }
        let count = refresh ? max(1, (replyPages[threadID] ?? 0) + 1) : 1
        request(threadID, refreshing: refresh) { [self] in
            if refresh { await service.invalidate(address, resources: [.replies(threadID: threadID)]) }
            let (page, next, loaded) = try await readPages(after: cursor, limit: count) {
                try await service.replies(threadID: threadID, after: $0)
            }
            return { [self] in
                guard let index = threads.firstIndex(where: { $0.id == threadID }) else { return }
                var entries = refresh ? [] : threads[index].comments.nodes
                let updated = keepingNewerCommentEdits(page, from: threads[index].comments.nodes)
                appendUnique(updated, to: &entries, id: \.id)
                let returned = Set(page.map(\.id))
                confirmedReplies[threadID]?.removeAll { returned.contains($0.id) }
                appendUnique(confirmedReplies[threadID] ?? [], to: &entries, id: \.id)
                threads[index].comments = PRConnection(
                    nodes: entries, pageInfo: PRPageInfo(hasNextPage: next != nil, endCursor: next)
                )
                replyPages[threadID] = refresh ? max(0, loaded - 1) : (replyPages[threadID] ?? 0) + loaded
                threads = threads.compactMap(withoutDeletedComments)
            }
        }
    }

    private func readPages<Node: Decodable & Sendable>(
        after: String?, limit: Int, load: (String?) async throws -> PRConnection<Node>
    ) async throws -> ([Node], String?, Int) {
        var nodes: [Node] = []
        var cursor = after
        var seen = Set([after].compactMap { $0 })
        for pageNumber in 1...limit {
            let page = try await load(cursor)
            try Task.checkCancellation()
            nodes.append(contentsOf: page.nodes)
            cursor = try page.pageInfo.nextCursor(after: cursor)
            guard let cursor else { return (nodes, nil, pageNumber) }
            guard seen.insert(cursor).inserted else {
                throw GitHubAPIClientError.invalidResponse(message: "GitHub repeated a page cursor. Retry loading this section.")
            }
        }
        return (nodes, cursor, limit)
    }

    private func appendUnique<Value, ID: Hashable>(
        _ values: some Sequence<Value>, to existing: inout [Value], id: KeyPath<Value, ID>
    ) {
        var known = Set(existing.map { $0[keyPath: id] })
        existing += values.filter { known.insert($0[keyPath: id]).inserted }
    }

    private func keepingNewerCommentEdits(_ comments: [PRComment], from previous: [PRComment]) -> [PRComment] {
        let byID = Dictionary(previous.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        return comments.map { comment in
            guard let existing = byID[comment.id], let edited = existing.lastEditedAt,
                  edited > (comment.lastEditedAt ?? .distantPast) else { return comment }
            return existing
        }
    }

    func compose(threadID: String? = nil) {
        guard !loading.contains("Comment") else { return }
        let hasDraft = drafts[threadID ?? "pull-request"]?.isEmpty == false
        if let threadID {
            guard hasDraft || threads.contains(where: { $0.id == threadID && $0.viewerCanReply == true }) else { return }
        } else if !canComment && !hasDraft { return }
        composerThreadID = threadID
        if !hasDraft && !awaitingCommentConfirmation { errors["Comment"] = nil }
        composerPresented = true
    }

    func submitComment() {
        guard canSubmitComment else { return }
        let body = composerDraft
        let threadID = composerThreadID
        guard let subjectID = threadID ?? summary?.id else { return }
        let key = composerDraftKey
        let knownIDs = threadID.flatMap { id in threads.first(where: { $0.id == id })?.comments.nodes.map(\.id) }
            ?? activity.map(\.id)
        let pending = PRCommentConfirmation(body: body, started: .now, knownIDs: Set(knownIDs))
        let resources: Set<PRReadResource> = threadID.map { [.replies(threadID: $0), .activity, .listing] } ?? [.activity, .listing]
        request("Comment", affects: resources, onFailure: { [self] error in
            if error is GitHubAPIClientError { revalidate(threadID == nil ? [.summary] : [.threads]) }
            guard error is PRWriteUnconfirmed || error is CancellationError else { return }
            uncertainComments[key] = pending
            try? await recoverComment(key: key, threadID: threadID, pending: pending)
            if uncertainComments[key] != nil { errors["Comment"] = unconfirmedCommentMessage }
        }) { [self] in
            let comment: PRComment
            if threadID != nil { comment = try await service.reply(threadID: subjectID, body: body) }
            else { comment = try await service.addComment(pullRequestID: subjectID, body: body) }
            return { [self] in applyComment(comment, key: key, threadID: threadID, submittedBody: body) }
        }
    }

    private var unconfirmedCommentMessage: String {
        "GitHub may have posted this comment. Check for the posted comment before sending again. Your draft is still here."
    }

    func checkCommentConfirmation() {
        let key = composerDraftKey, threadID = composerThreadID
        guard let pending = uncertainComments[key] else { return }
        request("Comment") { [self] in
            try await recoverComment(key: key, threadID: threadID, pending: pending)
            return { [self] in
                if uncertainComments[key] != nil { errors["Comment"] = unconfirmedCommentMessage }
            }
        }
    }

    private func recoverComment(key: String, threadID: String?, pending: PRCommentConfirmation) async throws {
        let confirmed = try await service.confirmComment(address, threadID: threadID, confirmation: pending)
        try Task.checkCancellation()
        if let comment = confirmed {
            applyComment(comment, key: key, threadID: threadID, submittedBody: pending.body)
            errors["Comment"] = nil
        }
    }

    private func applyComment(_ comment: PRComment, key: String, threadID: String?, submittedBody: String) {
        if let threadID {
            confirmedReplies[threadID, default: []].append(comment)
            if let index = threads.firstIndex(where: { $0.id == threadID }) {
                var comments = threads[index].comments.nodes
                appendUnique([comment], to: &comments, id: \.id)
                threads[index].comments = PRConnection(nodes: comments, pageInfo: threads[index].comments.pageInfo)
            }
        } else {
            let event = PRActivity(comment: comment)
            confirmedActivity[comment.id] = event
            appendUnique([event], to: &activity, id: \.id)
        }
        uncertainComments[key] = nil
        if drafts[key] == submittedBody {
            drafts[key] = nil
            if composerDraftKey == key { composerPresented = false }
        }
        focus(url: comment.url)
    }

    func canDeleteComment(_ id: String) -> Bool {
        activity.contains { $0.id == id && $0.canDelete } ||
        threads.contains { $0.comments.nodes.contains { $0.id == id && $0.canDelete } }
    }

    func requestCommentDeletion(_ id: String) {
        guard !isWriting, canDeleteComment(id) else { return }
        pendingCommentDeletionID = id
        deleteConfirmationPresented = true
    }

    func cancelCommentDeletion() {
        deleteConfirmationPresented = false
        pendingCommentDeletionID = nil
    }

    func deleteConfirmedComment() {
        guard let id = pendingCommentDeletionID, !isWriting, canDeleteComment(id) else { cancelCommentDeletion(); return }
        cancelCommentDeletion()
        let threadID = threads.first(where: { $0.comments.nodes.contains { $0.id == id } })?.id
        let resources: Set<PRReadResource> = threadID.map { [.threads, .replies(threadID: $0), .activity, .listing] } ?? [.activity, .listing]
        request("Delete:\(id)", affects: resources) { [self] in
            try await service.deleteComment(commentID: id)
            return { [self] in
                let reviewID = threads.flatMap(\.comments.nodes).first { $0.id == id }?.pullRequestReview?.id
                deletedCommentIDs.insert(id)
                commentEditDrafts[id] = nil
                confirmedActivity[id] = nil
                if let threadID { confirmedReplies[threadID]?.removeAll { $0.id == id } }
                activity.removeAll { $0.id == id }
                if let index = activity.firstIndex(where: { $0.id == reviewID }), let count = activity[index].reviewCommentCount {
                    activity[index].reviewCommentCount = max(0, count - 1)
                }
                threads = threads.compactMap(withoutDeletedComments)
                diffs?.commentDeleted(id)
            }
        }
        prepareRows()
    }

    private func withoutDeletedComments(_ thread: PRThread) -> PRThread? {
        var thread = thread
        thread.comments = PRConnection(nodes: thread.comments.nodes.filter { !deletedCommentIDs.contains($0.id) }, pageInfo: thread.comments.pageInfo)
        return thread.comments.nodes.isEmpty && !thread.comments.pageInfo.hasNextPage ? nil : thread
    }

    func toggleResolved(_ threadID: String) {
        guard !isWriting, !loading.contains("Threads"), let thread = threads.first(where: { $0.id == threadID }),
              (thread.isResolved ? thread.viewerCanUnresolve : thread.viewerCanResolve) == true else { return }
        request("Resolve:\(threadID)", affects: [.threads, .listing]) { [self] in
            let result = try await service.setResolved(threadID: threadID, resolved: !thread.isResolved)
            return { [self] in
                guard let index = threads.firstIndex(where: { $0.id == result.id }) else { return }
                threads[index].isResolved = result.isResolved
                threads[index].viewerCanResolve = result.viewerCanResolve
                threads[index].viewerCanUnresolve = result.viewerCanUnresolve
            }
        }
    }

    func focus(url: URL) {
        pendingCommentURL = url.fragment == nil ? nil : url
        if let row = rows.first(where: { $0.url?.fragment == url.fragment && url.fragment != nil }) {
            focus(rowID: row.id)
            pendingCommentURL = nil
        }
    }

    func toggleReaction(subjectID: String, content: PRReactionContent) {
        guard !isWriting, let row = rows.first(where: { $0.id == subjectID && $0.canReact }) else { return }
        let threadID = threads.first(where: { $0.comments.nodes.contains { $0.id == subjectID } })?.id
        let readKey = threadID ?? "Activity"
        guard !loading.contains(readKey), threadID == nil || !loading.contains("Threads") else { return }
        let resources: Set<PRReadResource> = threadID.map { [.replies(threadID: $0)] } ?? [.activity]
        let added = !row.reactionGroups.contains { $0.content == content && $0.viewerHasReacted }
        request("Reaction:\(subjectID)", affects: resources) { [self] in
            let result = try await service.setReaction(subjectID: subjectID, content: content, added: added)
            return { [self] in
                if let index = activity.firstIndex(where: { $0.id == result.id }) {
                    activity[index].viewerCanReact = result.viewerCanReact
                    activity[index].reactionGroups = result.reactionGroups
                    if confirmedActivity[result.id] != nil { confirmedActivity[result.id] = activity[index] }
                }
                for index in threads.indices {
                    var comments = threads[index].comments.nodes
                    guard let comment = comments.firstIndex(where: { $0.id == result.id }) else { continue }
                    comments[comment].viewerCanReact = result.viewerCanReact
                    comments[comment].reactionGroups = result.reactionGroups
                    let threadID = threads[index].id
                    if let pending = confirmedReplies[threadID]?.firstIndex(where: { $0.id == result.id }) {
                        confirmedReplies[threadID]?[pending] = comments[comment]
                    }
                    threads[index].comments = PRConnection(nodes: comments, pageInfo: threads[index].comments.pageInfo)
                }
            }
        }
        prepareRows()
    }

    func setDescriptionTask(offset: Int, checked: Bool, expectedBody: String) {
        guard !isWriting, let summary, summary.viewerCanUpdate == true, summary.body == expectedBody,
              !loading.contains("Merge"), !loading.contains("Summary"), !loading.contains("Description"), !loading.contains("PR text"),
              PRDescriptionTask.items(in: summary.body).contains(where: { $0.offset == offset }) else { return }
        request("Description", affects: [.summary, .listing]) { [self] in
            let result = try await service.setDescriptionTask(address, offset: offset, checked: checked, expectedBody: expectedBody)
            return { [self] in
                self.summary?.body = result.body
                self.summary?.bodyHTML = result.bodyHTML
            }
        }
        prepareRows()
    }

    func editText() {
        guard !isWriting, let summary, canEditText || editingSummary != nil else { return }
        if editingSummary == nil {
            titleDraft = summary.title
            descriptionDraft = summary.body
            editingSummary = summary
        }
        errors["PR text"] = nil
        textEditorPresented = true
    }

    func saveText() {
        guard canSaveText, let original = editingSummary else { return }
        let title = titleDraft, body = descriptionDraft
        request("PR text", affects: [.summary, .listing]) { [self] in
            let result = try await service.updateText(address, title: title, body: body, expectedTitle: original.title, expectedBody: original.body)
            return { [self] in
                guard summary?.id == result.id else { return }
                summary?.title = result.title
                summary?.body = result.body
                summary?.bodyHTML = result.bodyHTML
                editingSummary = nil
                textEditorPresented = false
            }
        }
        prepareRows()
    }

    func openReviewerPicker() {
        guard canEditText else { return }
        reviewerPickerPresented = true
        if reviewerCandidates.isEmpty { searchReviewers() }
    }

    func searchReviewers(after: String? = nil) {
        if after == nil {
            cancelRead("Find reviewers")
            reviewerCandidates = []
            reviewersCursor = nil
        }
        let query = reviewerQuery
        request("Find reviewers") { [self] in
            if after == nil { try await Task.sleep(for: .milliseconds(200)) }
            let result = try await service.reviewers(address, query: query, after: after)
            let cursor = try result.pageInfo.nextCursor(after: after)
            return { [self] in
                guard reviewerQuery == query else { return }
                let existing = Set(reviewerCandidates.map(\.id))
                let requested = Set(summary?.reviewRequests?.nodes.compactMap { $0.requestedReviewer?.id } ?? [])
                reviewerCandidates += result.nodes.filter { !existing.contains($0.id) && !requested.contains($0.id) && $0.login != summary?.author?.login }
                reviewersCursor = cursor
            }
        }
    }

    func selectReviewer(_ reviewer: PRReviewer) {
        guard !loading.contains("Request review"), reviewerCandidates.contains(where: { $0.id == reviewer.id }) else { return }
        if selectedReviewers.contains(where: { $0.id == reviewer.id }) { selectedReviewers.removeAll { $0.id == reviewer.id } }
        else { selectedReviewers.append(reviewer) }
    }

    func requestSelectedReviewers() {
        guard canEditText, !selectedReviewers.isEmpty else { return }
        let users = selectedReviewers.map(\.id)
        request("Request review", affects: [.summary, .listing]) { [self] in
            let result = try await service.requestReviewers(address, userIDs: users)
            return { [self] in
                guard summary?.id == result.id else { return }
                summary?.reviewRequests = result.reviewRequests
                selectedReviewers = []
                reviewerPickerPresented = false
            }
        }
    }

    func beginMerge(_ action: PRMergeAction) {
        guard !isWriting, !loading.contains("Summary"), let summary, let head = summary.headRefOid else { return }
        if mergeAwaitingConfirmation {
            mergeConfirmationPresented = true
            return
        }
        let request = PRMergeRequest(method: action == .disableAutoMerge ? summary.autoMergeRequest?.mergeMethod ?? mergeMethod : mergeMethod, action: action, expectedHeadOID: head, expectedBaseRefName: summary.baseRefName, bypassRules: action == .merge && bypassMergeRules)
        guard canConfirm(request, with: summary) else { return }
        pendingMerge = request
        errors["Merge"] = nil
        mergeConfirmationPresented = true
    }

    func confirmMerge() {
        guard mergeConfirmationPresented, !mergeAwaitingConfirmation, !isWriting,
              !loading.contains("Summary"), let pendingMerge else { return }
        let resources: Set<PRReadResource> = pendingMerge.action == .merge ? [.summary, .activity, .checks, .listing] : [.summary, .listing]
        request("Merge", affects: resources, onFailure: { [self] error in
            mergeAwaitingConfirmation = error is PRWriteUnconfirmed
        }) { [self] in
            let result = try await service.merge(address, request: pendingMerge)
            return { [self] in
                summary?.state = result.state
                summary?.autoMergeRequest = result.autoMergeRequest
                self.pendingMerge = nil
                mergeConfirmationPresented = false
                bypassMergeRules = false
            }
        }
        prepareRows()
    }

    private func canConfirm(_ request: PRMergeRequest, with summary: PRSummary) -> Bool {
        guard summary.headRefOid == request.expectedHeadOID, summary.baseRefName == request.expectedBaseRefName else { return false }
        switch request.action {
        case .merge: return summary.canMerge(method: request.method, bypassRules: request.bypassRules)
        case .enableAutoMerge: return !bypassMergeRules && summary.canEnableAutoMerge(method: request.method)
        case .disableAutoMerge:
            return summary.state == "OPEN" && summary.autoMergeRequest?.mergeMethod == request.method && summary.viewerCanDisableAutoMerge == true
        }
    }

    func cancelMerge() {
        guard !loading.contains("Merge") else { return }
        mergeConfirmationPresented = false
        pendingMerge = nil
        mergeAwaitingConfirmation = false
    }

    func focus(rowID: String?) {
        focusedRowID = rowID
        focusRevision += 1
    }

    private func cancelRead(_ key: String) {
        tasks.removeValue(forKey: key)?.cancel()
        requestIDs.removeValue(forKey: key)
        loading.remove(key)
    }

    private func request(
        _ key: String,
        refreshing: Bool = false,
        affects resources: Set<PRReadResource> = [],
        onFailure: (@MainActor (any Error) async -> Void)? = nil,
        operation: @escaping @MainActor () async throws -> (@MainActor () -> Void)
    ) {
        guard !loading.contains(key) else { return }
        loading.insert(key)
        errors[key] = nil
        if refreshing { refreshReads.insert(key) }
        let token = generation
        let requestID = UUID()
        requestIDs[key] = requestID
        tasks[key] = Task { [weak self] in
            guard let self else { return }
            do {
                let apply = try await operation()
                guard generation == token, requestIDs[key] == requestID, !Task.isCancelled else { return }
                apply()
                finishRequest(key)
                refreshReads.remove(key)
                revalidate(resources)
                if key == "Threads", showsDiffs, threadsCursor != nil { loadThreads() }
            } catch {
                guard generation == token, requestIDs[key] == requestID, !Task.isCancelled else { return }
                errors[key] = error.localizedDescription
                if let onFailure { await onFailure(error) }
                guard generation == token, requestIDs[key] == requestID, !Task.isCancelled else { return }
                finishRequest(key)
                revalidate(resources)
            }
            if key != "Checks" && key != "Find reviewers" { prepareRows() }
        }
    }

    private func finishRequest(_ key: String) {
        loading.remove(key)
        tasks[key] = nil
        requestIDs[key] = nil
    }

    private func revalidate(_ resources: Set<PRReadResource>) {
        if resources.contains(.summary) { reloadSummary(fresh: true) }
        if resources.contains(.activity) { loadActivity(refresh: true) }
        if resources.contains(.threads) { reloadThreads() }
        if resources.contains(.checks) { loadChecks(refresh: true) }
        for case let .replies(id) in resources { loadReplies(id, refresh: true) }
        if resources.contains(.listing) {
            Task { [service, address] in await service.invalidate(address, resources: [.listing]) }
        }
    }

    private func prepareRows() {
        preparation?.cancel()
        let token = UUID()
        preparationID = token
        let summary = summary, activity = activity, threads = threads, address = address, loading = loading, errors = errors
        let editableComments = supportsCommentEditing
        let commentDraftIDs = Set(commentEditDrafts.keys)
        let worker = Task.detached(priority: .userInitiated) {
            PRViewerRow.prepare(address: address, summary: summary, activity: activity, threads: threads, loading: loading,
                                errors: errors, editableComments: editableComments, commentDraftIDs: commentDraftIDs)
        }
        preparation = Task { [weak self] in
            let prepared = await withTaskCancellationHandler { await worker.value } onCancel: { worker.cancel() }
            guard let self, !Task.isCancelled, self.preparationID == token else { return }
            self.rows = prepared
            self.revision += 1
            if let url = self.pendingCommentURL { self.focus(url: url) }
        }
    }
}

extension PRViewerModel {
    private static let reviewRequestKey = "PR review"

    var reviewBusy: Bool { loading.contains(Self.reviewRequestKey) }
    var supportsFormalReviews: Bool { service is any PullRequestReviewSubmitting }
    var displayedReviewRevision: PRDiffRevision? { showsDiffs ? diffs?.snapshotRevision : summary?.reviewRevision }
    var canOpenReview: Bool {
        guard supportsFormalReviews, !isWriting else { return false }
        if reviewDraft.revision != nil { return true }
        guard let summary else { return false }
        return displayedReviewRevision != nil && summary.reviewRestriction(for: .comment) == nil
    }

    var reviewRevisionChanged: Bool {
        guard let revision = reviewDraft.revision, let displayedReviewRevision else { return false }
        return revision != displayedReviewRevision
    }

    var postedReviewRevisionChanged: Bool {
        guard let posted = reviewDraft.postedReview, let current = summary?.reviewRevision else { return false }
        return !loading.contains("Summary") && posted.revision != current
    }

    var canSubmitReview: Bool {
        guard !isWriting, !loading.contains("Summary"), reviewDraft.uncertain == nil, !reviewDraft.requiresRefresh,
              let request = reviewDraft.request, request.revision == displayedReviewRevision, let summary else { return false }
        return summary.reviewRestriction(for: request.event) == nil && request.hasRequiredContent
    }

    func openReview() {
        guard canOpenReview else { return }
        if reviewDraft.revision == nil { reviewDraft.revision = displayedReviewRevision }
        reviewDraft.isPresented = true
    }

    func refreshReviewRevision() {
        guard !isWriting, reviewDraft.uncertain == nil else { return }
        reviewDraft.requiresRefresh = false
        reviewDraft.error = nil
        reloadSummary(fresh: true)
        if showsDiffs { diffs?.refresh() }
    }

    func useDisplayedReviewRevision() {
        guard !isWriting, !loading.contains("Summary"), reviewDraft.uncertain == nil,
              reviewRevisionChanged, reviewDraft.annotations.isEmpty, let displayedReviewRevision else { return }
        reviewDraft.revision = displayedReviewRevision
        reviewDraft.requiresRefresh = false
        reviewDraft.error = nil
    }

    var canAddReviewAnnotation: Bool {
        guard canOpenReview, reviewDraft.uncertain == nil, !reviewDraft.requiresRefresh, let summary,
              let diffs, let selection = diffs.commentSelection, let revision = diffs.commentRevision,
              diffs.canPostComment, displayedReviewRevision == revision, summary.reviewRestriction(for: .comment) == nil,
              reviewDraft.revision == nil || reviewDraft.revision == revision else { return false }
        return reviewDraft.annotations.count < PRReviewSubmission.annotationLimit ||
            reviewDraft.annotations.contains { $0.selection == selection }
    }

    func addReviewAnnotation() {
        guard canAddReviewAnnotation, let diffs, let selection = diffs.commentSelection else { return }
        reviewDraft.revision = diffs.commentRevision
        reviewDraft.setAnnotation(selection, body: diffs.commentDraft)
        diffs.commentDraft = ""
        diffs.composerPresented = false
    }

    func submitReview() {
        guard canSubmitReview, let submission = reviewDraft.request, let service = service as? any PullRequestReviewSubmitting else { return }
        reviewDraft.error = nil
        request(Self.reviewRequestKey, onFailure: { [self] error in
            reviewDraft.error = error.localizedDescription
            if let uncertain = error as? PullRequestReviewPending {
                reviewDraft.uncertain = uncertain
            } else if let uncertain = error as? PRReviewUnconfirmed {
                reviewDraft.uncertain = .inProcess(uncertain)
            } else if error as? PRReviewRejection == .staleRevision {
                reviewDraft.requiresRefresh = true
            } else if error is GitHubAPIClientError || error is PRReviewRejection {
                reloadSummary(fresh: true)
            }
            errors[Self.reviewRequestKey] = nil
        }) { [self] in
            let review = try await service.submitReview(address, request: submission)
            return { [self] in applyReview(review, hasAnnotations: !submission.annotations.isEmpty) }
        }
    }

    func checkReviewConfirmation() {
        guard !isWriting, let attempt = reviewDraft.uncertain, let service = service as? any PullRequestReviewSubmitting else { return }
        request(Self.reviewRequestKey, onFailure: { [self] error in
            reviewDraft.error = error.localizedDescription
            errors[Self.reviewRequestKey] = nil
        }) { [self] in
            let review = try await service.confirmReview(attempt)
            return { [self] in
                if let review { applyReview(review, hasAnnotations: !reviewDraft.annotations.isEmpty) }
                else { reviewDraft.error = "GitHub has yet to confirm this review. Your draft is still here." }
            }
        }
    }

    private func applyReview(_ review: PRActivity, hasAnnotations: Bool) {
        confirmedActivity[review.id] = review
        appendUnique([review], to: &activity, id: \.id)
        if let revision = reviewDraft.revision {
            reviewDraft.postedReview = PRReviewDraft.PostedReview(revision: revision, url: review.url)
        }
        reviewDraft.clear()
        var resources: Set<PRReadResource> = [.summary, .activity, .listing]
        if hasAnnotations { resources.insert(.threads) }
        revalidate(resources)
    }
}

extension PRViewerModel {
    private static let lifecycleKey = "PR lifecycle"
    private static let commentEditKey = "Comment edit"
    private static let lifecycleResources: Set<PRReadResource> = [.summary, .activity, .listing]

    var lifecycleBusy: Bool { loading.contains(Self.lifecycleKey) }
    var commentEditBusy: Bool { loading.contains(Self.commentEditKey) }
    var supportsCommentEditing: Bool { summary?.id != nil && service is any PullRequestLifecycleEditing }

    var lifecycleActions: [PRLifecycleAction] {
        guard service is any PullRequestLifecycleEditing, let status = summary?.lifecycleStatus else { return [] }
        return PRLifecycleAction.allCases.filter(status.permits)
    }

    var canConfirmLifecycle: Bool {
        guard !isWriting, !loading.contains("Summary"), let confirmation = lifecycleConfirmation,
              !confirmation.isUnconfirmed, let current = summary?.lifecycleStatus else { return false }
        return current.hasSameState(as: confirmation.expected) && current.permits(confirmation.action)
    }

    func beginLifecycle(_ action: PRLifecycleAction) {
        guard !isWriting, !loading.contains("Summary"), lifecycleConfirmation?.isUnconfirmed != true,
              let expected = summary?.lifecycleStatus, lifecycleActions.contains(action) else { return }
        lifecycleConfirmation = PRLifecycleConfirmation(action: action, expected: expected)
        lifecycleConfirmationPresented = true
    }

    func confirmLifecycle() {
        guard canConfirmLifecycle, let confirmation = lifecycleConfirmation,
              let service = service as? any PullRequestLifecycleEditing else { return }
        request(Self.lifecycleKey, affects: Self.lifecycleResources, onFailure: { [self] error in
            lifecycleConfirmation?.isUnconfirmed = error is PRWriteUnconfirmed
            lifecycleConfirmation?.error = error.localizedDescription
            errors[Self.lifecycleKey] = nil
        }) { [self] in
            let status = try await service.updateLifecycle(address, action: confirmation.action, expected: confirmation.expected)
            return { [self] in
                summary?.applyLifecycle(status)
                lifecycleConfirmation = nil
                lifecycleConfirmationPresented = false
            }
        }
    }

    func checkLifecycleConfirmation() {
        guard !isWriting, let confirmation = lifecycleConfirmation, confirmation.isUnconfirmed,
              let service = service as? any PullRequestLifecycleEditing else { return }
        request(Self.lifecycleKey, affects: Self.lifecycleResources, onFailure: { [self] error in
            lifecycleConfirmation?.error = error.localizedDescription
            errors[Self.lifecycleKey] = nil
        }) { [self] in
            let status = try await service.lifecycleStatus(address)
            return { [self] in
                summary?.applyLifecycle(status)
                if status.id == confirmation.expected.id, confirmation.action.isApplied(to: status) {
                    lifecycleConfirmation = nil
                    lifecycleConfirmationPresented = false
                } else {
                    lifecycleConfirmation?.error = "GitHub has yet to confirm this action. Review the current pull request state on GitHub."
                }
            }
        }
    }

    var commentEditDraft: PRCommentEditDraft? {
        editingCommentID.flatMap { commentEditDrafts[$0] }
    }

    var commentEditBody: String {
        get { commentEditDraft?.body ?? "" }
        set {
            guard !commentEditBusy, let id = editingCommentID else { return }
            commentEditDrafts[id]?.body = newValue
        }
    }

    var currentCommentEditVersion: PRCommentVersion? {
        guard let draft = commentEditDraft else { return nil }
        return editableComment(draft.target.id)?.version
    }

    var commentEditPermitted: Bool {
        guard let draft = commentEditDraft, summary?.id == draft.target.pullRequestID else { return false }
        return editableComment(draft.target.id)?.canEdit == true
    }

    var canSaveCommentEdit: Bool {
        guard !isWriting, let draft = commentEditDraft, draft.uncertainBody == nil, !draft.needsCurrentComment,
              commentEditPermitted, currentCommentEditVersion == draft.original else { return false }
        return !draft.body.utf8.elementsEqual(draft.original.body.utf8) &&
            !draft.body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    func hasCommentEditDraft(_ id: String) -> Bool { commentEditDrafts[id] != nil }

    func canOpenCommentEditor(_ id: String) -> Bool {
        supportsCommentEditing && (hasCommentEditDraft(id) || editableComment(id)?.canEdit == true)
    }

    func openCommentEditor(_ id: String) {
        guard !isWriting, canOpenCommentEditor(id) else { return }
        if commentEditDrafts[id] == nil {
            guard let current = editableComment(id), let pullRequestID = summary?.id else { return }
            let target = PRCommentTarget(id: id, pullRequestID: pullRequestID, kind: current.kind)
            commentEditDrafts[id] = PRCommentEditDraft(target: target, threadID: current.threadID,
                                                      path: current.path, original: current.version, body: current.version.body)
            prepareRows()
        }
        editingCommentID = id
        commentEditorPresented = true
    }

    func dismissCommentEditor() {
        guard !commentEditBusy else { return }
        if let draft = commentEditDraft, draft.uncertainBody == nil, draft.body.utf8.elementsEqual(draft.original.body.utf8) {
            commentEditDrafts[draft.target.id] = nil
            prepareRows()
        }
        commentEditorPresented = false
    }

    func useCurrentCommentVersion() {
        guard !isWriting, let draft = commentEditDraft, draft.uncertainBody == nil, commentEditPermitted,
              let current = currentCommentEditVersion, current != draft.original else { return }
        commentEditDrafts[draft.target.id]?.original = current
        commentEditDrafts[draft.target.id]?.needsCurrentComment = false
        commentEditDrafts[draft.target.id]?.error = nil
    }

    func saveCommentEdit() {
        guard canSaveCommentEdit, let draft = commentEditDraft,
              let service = service as? any PullRequestLifecycleEditing else { return }
        request(Self.commentEditKey, affects: draft.resources, onFailure: { [self] error in
            let id = draft.target.id
            if error is PRWriteUnconfirmed { commentEditDrafts[id]?.uncertainBody = draft.body }
            if let rejection = error as? PRActionRejection, rejection == .staleComment || rejection == .unavailableComment {
                commentEditDrafts[id]?.needsCurrentComment = true
            }
            commentEditDrafts[id]?.error = error.localizedDescription
            errors[Self.commentEditKey] = nil
        }) { [self] in
            let comment = try await service.updateComment(draft.target, body: draft.body, expected: draft.original)
            return { [self] in finishCommentEdit(comment, draft: draft) }
        }
    }

    func checkCommentEdit() {
        guard !isWriting, let draft = commentEditDraft, let service = service as? any PullRequestLifecycleEditing else { return }
        request(Self.commentEditKey, affects: draft.resources, onFailure: { [self] error in
            commentEditDrafts[draft.target.id]?.error = error.localizedDescription
            errors[Self.commentEditKey] = nil
        }) { [self] in
            let comment = try await service.comment(draft.target)
            return { [self] in
                let id = draft.target.id
                if let submitted = draft.uncertainBody, comment.body.utf8.elementsEqual(submitted.utf8) {
                    finishCommentEdit(comment, draft: draft)
                } else {
                    applyEditedComment(comment, threadID: draft.threadID)
                    commentEditDrafts[id]?.needsCurrentComment = false
                    commentEditDrafts[id]?.error = draft.uncertainBody == nil ? nil : "GitHub has yet to confirm this edit. Your draft is still here."
                }
            }
        }
    }

    private func editableComment(_ id: String) -> (kind: PRCommentTarget.Kind, version: PRCommentVersion, canEdit: Bool, threadID: String?, path: String?)? {
        if let item = activity.first(where: { $0.id == id && $0.kind == "IssueComment" }) {
            return (.issue, item.editVersion, item.canEdit, nil, nil)
        }
        for thread in threads {
            if let comment = thread.comments.nodes.first(where: { $0.id == id }) {
                return (.review, comment.editVersion, comment.viewerCanUpdate == true, thread.id, thread.path)
            }
        }
        return nil
    }

    private func finishCommentEdit(_ comment: PRComment, draft: PRCommentEditDraft) {
        applyEditedComment(comment, threadID: draft.threadID)
        let id = draft.target.id
        if let current = editableComment(id)?.version, !current.body.utf8.elementsEqual(comment.body.utf8) {
            commentEditDrafts[id]?.uncertainBody = nil
            commentEditDrafts[id]?.error = "The edit was confirmed, and a newer version is already on GitHub."
            return
        }
        commentEditDrafts[id] = nil
        if editingCommentID == id { commentEditorPresented = false }
    }

    private func applyEditedComment(_ comment: PRComment, threadID: String?) {
        if let current = editableComment(comment.id)?.version, let edited = current.lastEditedAt,
           edited > (comment.lastEditedAt ?? .distantPast) { return }
        if let threadID,
           let index = threads.firstIndex(where: { $0.id == threadID }),
           let position = threads[index].comments.nodes.firstIndex(where: { $0.id == comment.id }) {
            var comments = threads[index].comments.nodes
            comments[position] = comment
            threads[index].comments = PRConnection(nodes: comments, pageInfo: threads[index].comments.pageInfo)
            if let pending = confirmedReplies[threadID]?.firstIndex(where: { $0.id == comment.id }) {
                confirmedReplies[threadID]?[pending] = comment
            }
        } else if threadID == nil, let index = activity.firstIndex(where: { $0.id == comment.id }) {
            let item = PRActivity(comment: comment)
            activity[index] = item
            if confirmedActivity[comment.id] != nil { confirmedActivity[comment.id] = item }
        }
    }
}
