import Foundation
import GitHubCoreModels
import Observation

@MainActor
@Observable
final class PRDiffModel {
    let address: PullRequestAddress
    private let service: any PullRequestDiffLoading
    private(set) var files: [PRDiffFile] = [] { didSet { rebuildTree() } }
    private(set) var filteredFiles: [PRDiffFile] = []
    private(set) var fileTree: [PRDiffTreeNode] = []
    var collapsedDirectories: Set<String> = []
    private(set) var patches: [PRDiffPatch] = []
    private(set) var viewed: Set<String> = []
    private(set) var collapsed: Set<String> = []
    private(set) var pending: Set<String> = []
    private(set) var errors: [String: String] = [:]
    private(set) var renderErrors: [String: String] = [:]
    private(set) var catalogLoading = false
    private(set) var patchesLoading = false
    var loading: Bool { catalogLoading || patchesLoading }
    private(set) var started = false
    private(set) var total = 0
    private(set) var nextPatchPage: Int? = 1
    private(set) var dataRevision = 0
    private(set) var loadRevision = 0
    private(set) var stateRevision = 0
    private(set) var navigationRevision = 0
    private(set) var visiblePath: String?
    private(set) var focusedThreadID: String?
    var query = "" { didSet { rebuildTree() } }
    var extensions: Set<String> = [] { didSet { rebuildTree() } }
    var style = "unified"
    var wraps = false
    private(set) var automaticallySelectedPath: String?
    var selectedPath: String? { didSet { if selectedPath != oldValue { automaticallySelectedPath = nil; focusedThreadID = nil } } }
    private(set) var selection: PRDiffLineSelection?
    var composerPresented = false
    private var commentDrafts: [PRDiffLineSelection: String] = [:]
    private var uncertainComments: [PRDiffLineSelection: PRCommentConfirmation] = [:]
    var awaitingCommentConfirmation: Bool { commentSelection.map { uncertainComments[$0] != nil } ?? false }
    var canPostComment: Bool {
        !postingComment && !awaitingCommentConfirmation && commentRevision != nil && commentRevision == snapshotRevision &&
        !commentDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }
    var commentDraft: String {
        get { commentSelection.flatMap { commentDrafts[$0] } ?? "" }
        set { if let commentSelection { commentDrafts[commentSelection] = newValue } }
    }
    private(set) var commentSelection: PRDiffLineSelection?
    private(set) var postingComment = false
    private(set) var postedComment: PRComment?
    func commentDeleted(_ id: String) { if postedComment?.id == id { postedComment = nil } }
    private var patchBytes = 0
    private var wantsPatches = false
    private(set) var commentRevision: PRDiffRevision?
    private(set) var snapshotRevision: PRDiffRevision?
    private var previousRevision: PRDiffRevision?
    private var refreshCatalog = false
    @ObservationIgnored private var catalogCursors: [String: String?] = [:]
    @ObservationIgnored private var viewedConfirmedDuringCatalogLoad: Set<String> = []
    @ObservationIgnored var onLineComment: (@MainActor () -> Void)?
#if BACKEND_NATIVE_PROBE
    @ObservationIgnored var firstPatchProbe: BackendFirstPatchProbe?
#endif
    @ObservationIgnored private var tasks: [String: Task<Void, Never>] = [:]
    @ObservationIgnored private var generation = UUID()
    var isWriting: Bool { !pending.isEmpty || postingComment }
    var selectedFile: PRDiffFile? { files.first { $0.path == selectedPath } }
    var selectedPatch: PRDiffPatch? { patches.first { $0.filename == selectedPath } }
    var availableExtensions: [String] { Set(files.map(\.fileExtension)).sorted() }
    private func rebuildTree() {
        let name = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let matchingFiles = files.filter {
            (extensions.isEmpty || extensions.contains($0.fileExtension)) &&
            (name.isEmpty || $0.path.localizedStandardContains(name))
        }
        fileTree = PRDiffTreeNode.nodes(paths: matchingFiles.map(\.path))
        let byPath = Dictionary(uniqueKeysWithValues: matchingFiles.map { ($0.path, $0) })
        filteredFiles = fileTree.flatMap(\.filePaths).compactMap { byPath[$0] }
    }
    var filteredPaths: [String] { filteredFiles.map(\.path) }

    init(address: PullRequestAddress, service: any PullRequestDiffLoading) { self.address = address; self.service = service }

    func cancel() {
        generation = UUID()
        tasks.values.forEach { $0.cancel() }; tasks = [:]
        viewedConfirmedDuringCatalogLoad.removeAll()
        wantsPatches = false
        catalogLoading = false; patchesLoading = false; pending = []; postingComment = false; stateRevision += 1
    }

    func reset() {
        if started {
            previousRevision = snapshotRevision ?? previousRevision
            refreshCatalog = true
        }
        cancel(); files = []; patches = []; viewed = []; collapsed = []; errors = [:]; renderErrors = [:]
        snapshotRevision = nil; total = 0; nextPatchPage = 1; patchBytes = 0; started = false; dataRevision += 1; loadRevision += 1
        catalogCursors = [:]
    }

    func refresh() {
        guard !isWriting else { return }
        if snapshotRevision == nil {
            reset()
        } else {
            cancel()
            started = false
            refreshCatalog = true
            nextPatchPage = nil
            errors = [:]
            renderErrors = [:]
        }
        load()
    }

    func pausePatches() {
        wantsPatches = false
    }

    func load() {
        wantsPatches = true
        if started {
            loadMorePatches()
            return
        }
        started = true; catalogLoading = true
        let token = generation
        tasks["Files"] = Task { [weak self] in
            guard let self else { return }
            defer {
                if generation == token { viewedConfirmedDuringCatalogLoad.removeAll() }
            }
            do {
                let refreshing = refreshCatalog
                if refreshing { await service.invalidateFiles(address) }
                try Task.checkCancellation()
                refreshCatalog = false
                var cursor: String?, revision: PRDiffRevision?, seenCursors: Set<String> = [], seenPaths: Set<String> = []
                var refreshedFiles: [PRDiffFile] = [], refreshedCursors: [String: String?] = [:]
                var replacesSameRevision = false
                repeat {
#if BACKEND_NATIVE_PROBE
                    firstPatchProbe?.record("patchCatalogFetch", fields: ["first": cursor == nil])
#endif
                    let page = try await service.diffSnapshot(address, after: cursor)
#if BACKEND_NATIVE_PROBE
                    firstPatchProbe?.record("patchCatalogReceived", fields: ["first": cursor == nil])
#endif
                    try Task.checkCancellation()
                    guard generation == token else { return }
                    let isFirstPage = revision == nil
                    guard isFirstPage || revision == page.revision else {
                        rejectChangedRevision()
                        return
                    }
                    if isFirstPage {
                        revision = page.revision
                        replacesSameRevision = refreshing && snapshotRevision == page.revision
                        if let previous = snapshotRevision ?? previousRevision, previous != page.revision {
                            files = []; patches = []; viewed = []; collapsed = []; catalogCursors = [:]
                            patchBytes = 0; nextPatchPage = 1; loadRevision += 1
                            selection = nil
                            if composerPresented { errors["Comment"] = PullRequestDiffRevisionChanged().localizedDescription }
                        }
                        previousRevision = nil
                        snapshotRevision = page.revision
                        total = page.changedFiles
                    }
                    let loadedCount = replacesSameRevision ? refreshedFiles.count : files.count
                    let added = Array(page.files.nodes.filter { seenPaths.insert($0.path).inserted }.prefix(3_000 - loadedCount))
                    if replacesSameRevision {
                        refreshedFiles += added
                        for file in added { refreshedCursors.updateValue(cursor, forKey: file.path) }
                    } else {
                        for file in added { catalogCursors.updateValue(cursor, forKey: file.path) }
                        publishFiles(added, replacing: false)
#if BACKEND_NATIVE_PROBE
                        firstPatchProbe?.record("patchCatalogPublished", fields: ["files": files.count])
#endif
                        if isFirstPage {
                            if total == 0 { nextPatchPage = nil }
                            loadMorePatches()
                        }
                    }
                    cursor = try page.files.pageInfo.nextCursor(after: cursor)
                    if let cursor, !seenCursors.insert(cursor).inserted { throw PullRequestDiffRevisionChanged() }
                } while cursor != nil && (replacesSameRevision ? refreshedFiles.count : files.count) < 3_000
                guard generation == token else { return }
                if replacesSameRevision {
                    catalogCursors = refreshedCursors
                    publishFiles(refreshedFiles, replacing: true)
                    nextPatchPage = total == 0 ? nil : 1
                    loadMorePatches()
                }
                filterSelection()
                if cursor != nil || files.count < total { errors["Limit"] = "Only \(files.count) of \(total) files are available locally. Open GitHub for the complete change." }
                catalogLoading = false; tasks["Files"] = nil
            } catch {
                guard generation == token, !Task.isCancelled else { return }
                errors["Files"] = error.localizedDescription; catalogLoading = false; tasks["Files"] = nil
            }
        }
    }

    private func publishFiles(_ entries: [PRDiffFile], replacing: Bool) {
        // A staged catalog page may predate a confirmed viewed-state change on this revision.
        let confirmed = replacing ? viewedConfirmedDuringCatalogLoad.intersection(entries.lazy.map(\.path)) : []
        let alreadyViewed = Set(entries.lazy.filter { $0.isViewed && !confirmed.contains($0.path) }.map(\.path))
        if replacing {
            let updatedViewed = alreadyViewed.union(viewed.intersection(confirmed))
            collapsed.subtract(viewed.subtracting(updatedViewed))
            viewed = updatedViewed
            files = entries
        } else {
            viewed.formUnion(alreadyViewed)
            files += entries
        }
        collapsed.formUnion(alreadyViewed)
        if focusedThreadID != nil, let selectedPath { collapsed.remove(selectedPath) }
        if selectedPath == nil {
            selectedPath = filteredFiles.first?.path
            automaticallySelectedPath = selectedPath
        }
        dataRevision += 1; stateRevision += 1
    }

    func loadMorePatches() {
        guard wantsPatches, !patchesLoading, nextPatchPage != nil, let expected = snapshotRevision else { return }
        patchesLoading = true; errors["Patches"] = nil
        let token = generation
        tasks["Patches"] = Task { [weak self] in
            guard let self else { return }
            do {
                while wantsPatches, let page = nextPatchPage {
#if BACKEND_NATIVE_PROBE
                    firstPatchProbe?.record("patchPageFetch", fields: ["page": page])
#endif
                    let result = try await service.diffPatches(address, page: page, expected: expected)
#if BACKEND_NATIVE_PROBE
                    firstPatchProbe?.record("patchPageReceived", fields: ["page": page])
#endif
                    try Task.checkCancellation()
                    guard generation == token else { return }
                    guard publishPatches(result) else {
                        errors["Limit"] = "The loaded diffs reached the local memory limit. Open GitHub for the remaining patches."
                        nextPatchPage = nil; break
                    }
                    nextPatchPage = result.count == PRDiffPatch.pageSize && page * PRDiffPatch.pageSize < min(total, 3_000) ? page + 1 : nil
                    dataRevision += 1
#if BACKEND_NATIVE_PROBE
                    if let firstPatchProbe {
                        firstPatchProbe.record("patchPagePublished", fields: [
                            "page": page, "patches": patches.count, "selectedPatch": selectedPatch?.patch != nil
                        ])
                    }
#endif
                }
                patchesLoading = false; tasks["Patches"] = nil
            } catch is PullRequestDiffRevisionChanged {
                guard generation == token, !Task.isCancelled else { return }
                rejectChangedRevision()
            } catch {
                guard generation == token, !Task.isCancelled else { return }
                errors["Patches"] = error.localizedDescription; patchesLoading = false; tasks["Patches"] = nil
            }
        }
    }

    private func publishPatches(_ page: [PRDiffPatch]) -> Bool {
        var merged = patches
        var bytes = patchBytes
        var positions = Dictionary(uniqueKeysWithValues: patches.enumerated().map { ($0.element.filename, $0.offset) })
        for patch in page {
            if let index = positions[patch.filename] {
                // A successfully validated old patch still belongs to this revision.
                guard merged[index].patch == nil else { continue }
                merged[index] = patch
            } else {
                positions[patch.filename] = merged.count
                merged.append(patch)
            }
            bytes += patch.patch?.utf8.count ?? 0
        }
        guard bytes <= 16_777_216 else { return false }
        patches = merged
        patchBytes = bytes
        return true
    }

    private func rejectChangedRevision() {
        tasks.removeValue(forKey: "Files")?.cancel()
        tasks.removeValue(forKey: "Patches")?.cancel()
        catalogLoading = false; patchesLoading = false
        snapshotRevision = nil
        patches = []; patchBytes = 0; nextPatchPage = nil
        selection = nil; composerPresented = false; commentRevision = nil
        renderErrors = [:]
        errors["Revision"] = PullRequestDiffRevisionChanged().localizedDescription
        dataRevision += 1; loadRevision += 1
    }

    func toggleCollapsed(_ path: String) {
        guard files.contains(where: { $0.path == path }), !pending.contains(path) else { return }
        if !collapsed.insert(path).inserted { collapsed.remove(path) }
        if path == selectedPath { selection = nil }
        stateRevision += 1
    }

    func rendererFailed(_ message: String, path: String? = nil) {
        if let path { renderErrors[path] = message }
        else { errors["Renderer"] = message }
    }

    func rendererRecovered() { errors["Renderer"] = nil }

    func selectFile() {
        focusedThreadID = nil
        automaticallySelectedPath = nil
        navigationRevision += 1; visiblePath = selectedPath
        if selection?.path != selectedPath { selection = nil }
        stateRevision += 1
        if selectedPath != nil, selectedPatch == nil { load() }
    }

    func openThread(_ thread: PRThread) {
        query = ""; extensions = []
        selectedPath = thread.path
        selectFile()
        focusedThreadID = thread.id
        collapsed.remove(thread.path)
    }

    func syncVisibleFile(_ path: String) {
        guard visiblePath != path, filteredFiles.contains(where: { $0.path == path }) else { return }
        visiblePath = path
        let ancestors = collapsedDirectories.filter { path.hasPrefix($0 + "/") }
        if !ancestors.isEmpty { collapsedDirectories.subtract(ancestors) }
    }

    func filterSelection() {
        if focusedThreadID != nil && (catalogLoading || selectedFile == nil) { return }
        if !filteredPaths.contains(selectedPath ?? "") { selectedPath = filteredPaths.first }
    }

    func clearLineSelection() { selection = nil }

    func selectLines(path: String, start: Int, end: Int, startSide: PRDiffLineSelection.Side, endSide: PRDiffLineSelection.Side) {
        guard path == selectedPath, !collapsed.contains(path), selectedPatch?.patch != nil else { return }
        selection = PRDiffLineSelection(path: path, start: start, end: end, startSide: startSide, endSide: endSide)
    }

    func composeComment() {
        guard let selection, !postingComment else { return }
        commentSelection = selection; commentRevision = snapshotRevision; composerPresented = true
    }

    func postComment() {
        guard canPostComment, let selection = commentSelection, let expected = commentRevision else { return }
        let body = commentDraft, token = generation
        let confirmation = PRCommentConfirmation(body: body, started: .now, knownIDs: Set([postedComment?.id].compactMap { $0 }))
        postingComment = true; errors["Comment"] = nil
        tasks["Comment"] = Task { [weak self] in
            guard let self else { return }
            do {
                let comment = try await service.addLineComment(address, selection: selection, body: body, expected: expected)
                guard generation == token, !Task.isCancelled else { return }
                applyLineComment(comment, selection: selection, body: body)
            } catch {
                guard generation == token, !Task.isCancelled else { return }
                errors["Comment"] = error.localizedDescription
                if error is PRWriteUnconfirmed || error is CancellationError {
                    uncertainComments[selection] = confirmation
                    try? await recoverLineComment(selection, confirmation: confirmation)
                    guard generation == token, !Task.isCancelled else { return }
                    if uncertainComments[selection] != nil {
                        errors["Comment"] = unconfirmedLineCommentMessage
                        onLineComment?()
                    }
                }
            }
            postingComment = false; tasks["Comment"] = nil
        }
    }

    private var unconfirmedLineCommentMessage: String {
        "GitHub may have posted this line comment. Check for the posted comment before sending again. Your draft is still here."
    }

    func checkCommentConfirmation() {
        guard !postingComment, let selection = commentSelection, let pending = uncertainComments[selection] else { return }
        let token = generation
        postingComment = true
        tasks["Comment"] = Task { [weak self] in
            guard let self else { return }
            do {
                try await recoverLineComment(selection, confirmation: pending)
                if uncertainComments[selection] != nil { errors["Comment"] = unconfirmedLineCommentMessage }
            } catch {
                guard generation == token, !Task.isCancelled else { return }
                errors["Comment"] = error.localizedDescription
            }
            postingComment = false; tasks["Comment"] = nil
        }
    }

    private func recoverLineComment(_ selection: PRDiffLineSelection, confirmation: PRCommentConfirmation) async throws {
        let confirmed = try await service.confirmLineComment(address, selection: selection, confirmation: confirmation)
        try Task.checkCancellation()
        if let comment = confirmed {
            applyLineComment(comment, selection: selection, body: confirmation.body)
        }
    }

    private func applyLineComment(_ comment: PRComment, selection: PRDiffLineSelection, body: String) {
        postedComment = comment
        uncertainComments[selection] = nil
        errors["Comment"] = nil
        if commentDrafts[selection] == body {
            commentDrafts[selection] = nil
            if commentSelection == selection { composerPresented = false }
        }
        onLineComment?()
    }

    func setViewed(_ path: String, _ value: Bool) {
        guard let expected = snapshotRevision, let cursor = catalogCursors[path], !pending.contains(path), viewed.contains(path) != value else { return }
        pending.insert(path); errors[path] = nil; stateRevision += 1
        let token = generation
        tasks[path] = Task { [weak self] in
            guard let self else { return }
            defer {
                if generation == token {
                    pending.remove(path); tasks[path] = nil; stateRevision += 1
                }
            }
            guard generation == token, snapshotRevision == expected, !Task.isCancelled else { return }
            do {
                try await service.setFileViewed(address, path: path, viewed: value, expected: expected)
                guard generation == token, snapshotRevision == expected, !Task.isCancelled else { return }
                applyViewed(value, at: path)
            } catch {
                guard generation == token, snapshotRevision == expected, !Task.isCancelled else { return }
                errors[path] = error.localizedDescription
            }
            do {
                let confirmed = try await service.fileViewed(address, path: path, after: cursor, expected: expected)
                guard generation == token, snapshotRevision == expected, !Task.isCancelled else { return }
                applyViewed(confirmed, at: path)
                if confirmed == value { errors[path] = nil }
            } catch {
                guard generation == token, snapshotRevision == expected, !Task.isCancelled else { return }
                if errors[path] == nil { errors[path] = error.localizedDescription }
            }
        }
    }

    private func applyViewed(_ value: Bool, at path: String) {
        if catalogLoading { viewedConfirmedDuringCatalogLoad.insert(path) }
        guard viewed.contains(path) != value else { return }
        if value {
            viewed.insert(path); collapsed.insert(path)
            if path == selectedPath { selection = nil }
        } else {
            viewed.remove(path); collapsed.remove(path)
        }
        stateRevision += 1
    }

}
