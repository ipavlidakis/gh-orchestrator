import GitHubCore
import XCTest
@testable import GHOrchestrator

@MainActor
final class PRDiffTests: XCTestCase {
    func testBundledRendererIsSafeToEmbedInline() throws {
        let url = try XCTUnwrap(Bundle.main.url(forResource: "PRDiff", withExtension: "js"))
        let script = try String(contentsOf: url, encoding: .utf8)
        XCTAssertNil(script.range(of: "</script", options: .caseInsensitive))
    }

    func testReturningToConversationPausesPatchPagination() async throws {
        let pages = PRDiffPagedFixtureService()
        let viewer = PRViewerModel(address: address, service: PRViewerFixtureService(pagedDiffs: pages))
        let model = try XCTUnwrap(viewer.diffs)
        defer { viewer.cancel(); Task { await pages.release() } }
        await pages.releaseCatalog()
        viewer.showsDiffs = true
        try await wait { await pages.patchPages == [1, 2] }

        viewer.showsDiffs = false
        await pages.releasePatches()
        try await wait { !model.loading }
        let pausedPages = await pages.patchPages
        XCTAssertEqual(pausedPages, [1, 2])
        XCTAssertEqual(model.patches.count, 200)

        viewer.showsDiffs = true
        try await wait { !model.loading && model.patches.count == 230 }
        let resumedPages = await pages.patchPages
        XCTAssertEqual(resumedPages, [1, 2, 3], "Confirmed pages must survive tab changes")
    }

    func testPatchMemoryLimitStopsPaginationAndLeavesFileMetadataAvailable() async throws {
        let service = PRDiffPagedFixtureService(oversizedFirstPatch: true)
        let model = PRDiffModel(address: address, service: service)
        defer { model.cancel(); Task { await service.release() } }
        await service.releaseCatalog()
        model.load()
        try await wait { !model.loading }

        XCTAssertEqual(model.files.count, 230)
        XCTAssertTrue(model.patches.isEmpty)
        XCTAssertNil(model.nextPatchPage)
        XCTAssertTrue(model.errors["Limit"]?.contains("local memory limit") == true)
        let requests = await service.patchPages
        XCTAssertEqual(requests, [1])
    }

    func testFileTreeGroupsPathsWithoutCouplingFolderAndDiffDisclosure() async throws {
        let nodes = PRDiffTreeNode.nodes(paths: ["Sources/Video/v2/Call.swift", "Sources/Video/v2/Audio.swift", "Sources/UI/Button.swift", "README.md", "Makefile"])
        XCTAssertEqual(nodes.map(\.name), ["Sources", "Makefile", "README.md"])
        let children = try XCTUnwrap(nodes.first?.children)
        XCTAssertEqual(children.map(\.name), ["UI", "Video/v2"])
        XCTAssertEqual(children.last?.children?.map(\.id), ["Sources/Video/v2/Audio.swift", "Sources/Video/v2/Call.swift"])
        XCTAssertTrue(children.last?.children?.allSatisfy { $0.children == nil } == true)
        XCTAssertEqual(nodes.flatMap(\.filePaths), ["Sources/UI/Button.swift", "Sources/Video/v2/Audio.swift", "Sources/Video/v2/Call.swift", "Makefile", "README.md"])
        let model = PRDiffModel(address: address, service: PRViewerFixtureService())
        model.load()
        try await wait { !model.loading && model.patches.count == 4 }
        let tree = model.fileTree, viewed = model.viewed, collapsed = model.collapsed, selected = model.selectedPath
        XCTAssertEqual(model.filteredPaths, ["android/Call.kt", "Sources/Audio.swift", "Sources/Video.SWIFT", "README.md"])
        model.collapsedDirectories.insert("Sources")
        XCTAssertEqual(model.fileTree, tree)
        XCTAssertEqual(model.viewed, viewed)
        XCTAssertEqual(model.collapsed, collapsed)
        XCTAssertEqual(model.selectedPath, selected)
        XCTAssertEqual(model.filteredPaths, tree.flatMap(\.filePaths), "Folder disclosure must not hide or reorder main-pane diffs")
        model.query = "VIDEO"; model.filterSelection()
        XCTAssertEqual(model.fileTree.first?.children?.map(\.id), ["Sources/Video.SWIFT"])
        XCTAssertEqual(model.selectedPath, "Sources/Video.SWIFT")
        model.query = ""; model.extensions = ["kt"]; model.filterSelection()
        XCTAssertEqual(model.fileTree.map(\.name), ["android"])
        XCTAssertEqual(model.fileTree.first?.children?.map(\.name), ["Call.kt"])
        XCTAssertTrue(model.collapsedDirectories.contains("Sources"), "Filtering must preserve directory disclosure")
        model.selectedPath = "Sources/Audio.swift"; model.selectFile()
        XCTAssertTrue(model.collapsed.contains("Sources/Audio.swift"), "Selecting a viewed file must preserve its collapsed header")
    }
    func testViewedFiltersFailureRefreshAndCancellation() async throws {
        let recorder = PRDiffFixtureRecorder()
        let model = PRDiffModel(address: address, service: PRViewerFixtureService(diffRecorder: recorder))
        model.load()
        try await wait { !model.loading && model.patches.count == 4 }
        XCTAssertTrue(model.viewed.contains("Sources/Audio.swift"))
        XCTAssertTrue(model.collapsed.contains("Sources/Audio.swift"))
        model.extensions = ["swift"]
        XCTAssertEqual(model.filteredPaths, ["Sources/Audio.swift", "Sources/Video.SWIFT"])
        model.query = "VIDEO"
        XCTAssertEqual(model.filteredPaths, ["Sources/Video.SWIFT"])
        model.extensions = ["kt"]
        XCTAssertTrue(model.filteredPaths.isEmpty)
        model.query = ""; model.extensions = []
        model.setViewed("Sources/Audio.swift", false)
        try await wait { !model.isWriting }
        XCTAssertFalse(model.viewed.contains("Sources/Audio.swift"))
        XCTAssertFalse(model.collapsed.contains("Sources/Audio.swift"))
        model.toggleCollapsed("Sources/Audio.swift")
        XCTAssertFalse(model.viewed.contains("Sources/Audio.swift"), "Manual disclosure does not write viewed state")
        model.setViewed("Sources/Audio.swift", true)
        try await wait { !model.isWriting }
        await recorder.setFailure(true)
        model.setViewed("Sources/Audio.swift", false)
        try await wait { !model.isWriting }
        XCTAssertTrue(model.viewed.contains("Sources/Audio.swift"))
        XCTAssertTrue(model.collapsed.contains("Sources/Audio.swift"))
        XCTAssertNotNil(model.errors["Sources/Audio.swift"])
        await recorder.setFailure(false)
        await recorder.setViewed("Sources/Audio.swift", false)
        model.refresh()
        try await wait { !model.loading && model.patches.count == 4 }
        XCTAssertFalse(model.viewed.contains("Sources/Audio.swift"), "Refresh imports changes made on GitHub")
        await recorder.setDelayed(true)
        model.setViewed("Sources/Audio.swift", true)
        try await wait { await recorder.waiting }
        model.cancel()
        await recorder.complete()
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertFalse(model.viewed.contains("Sources/Audio.swift"), "A late completion cannot update a closed viewer")
    }

    func testCommentDraftSurvivesFailureAndPostsSelectedRange() async throws {
        let recorder = PRDiffFixtureRecorder()
        let model = PRDiffModel(address: address, service: PRViewerFixtureService(diffRecorder: recorder))
        model.load()
        try await wait { !model.loading && model.patches.count == 4 }
        model.selectedPath = "Sources/Video.SWIFT"
        model.selectLines(path: "Sources/Video.SWIFT", start: 2, end: 4, startSide: .right, endSide: .right)
        model.composeComment(); model.commentDraft = "Please rename these."
        await recorder.setFailure(true)
        model.postComment()
        try await wait { !model.postingComment }
        XCTAssertTrue(model.composerPresented)
        XCTAssertEqual(model.commentDraft, "Please rename these.")
        XCTAssertNotNil(model.errors["Comment"])
        await recorder.setFailure(false)
        model.postComment()
        try await wait { !model.postingComment }
        XCTAssertFalse(model.composerPresented)
        XCTAssertEqual(model.postedComment?.body, "Please rename these.")
        let selection = await recorder.commentSelection
        XCTAssertEqual(selection?.start, 2); XCTAssertEqual(selection?.end, 4)
        XCTAssertEqual(selection?.endSide, .right)
        XCTAssertEqual(model.commentDraft, "")
    }

    private var address: PullRequestAddress { PullRequestAddress(url: URL(string: "https://github.com/orbit/nova/pull/42")!, host: "github.com")! }
    private func wait(file: StaticString = #filePath, line: UInt = #line, _ condition: () async -> Bool) async throws {
        for _ in 0..<1_000 { if await condition() { return }; try await Task.sleep(for: .milliseconds(10)) }
        XCTFail("Diff viewer did not reach the expected state", file: file, line: line); throw CancellationError()
    }
}

extension PRViewerFixtureService: PullRequestDiffLoading {

    func diffSnapshot(_ address: PullRequestAddress, after: String?) async throws -> PRDiffSnapshot {
        if let pagedDiffs { return try await pagedDiffs.diffSnapshot(address, after: after) }
        if diffEmptyFiles {
            let cases = [(diffReviewThreads ? "binary.dat" : ".agents/.style.mdformat", "MODIFIED", 0),
                         ("empty.txt", "ADDED", 0), ("renamed.txt", "RENAMED", 0), ("unavailable.swift", "MODIFIED", 5)]
            return try decodeDiffFixture(["id": "PR42", "baseRefOid": "base", "headRefOid": "head", "changedFiles": cases.count,
                "files": ["nodes": cases.map { ["path": $0.0, "changeType": $0.1, "additions": $0.2, "deletions": 0, "viewerViewedState": "UNVIEWED"] }, "pageInfo": ["hasNextPage": false]]])
        }
        let paths = diffFilePaths ?? (diffFileCount == 4 ? ["Sources/Audio.swift", "Sources/Video.SWIFT", "android/Call.kt", "README.md"]
            : (0..<diffFileCount).map { "Sources/Module\($0 / 100)/File\($0).swift" })
        let viewed = await diffRecorder?.viewed ?? ["Sources/Audio.swift"]
        let nodes: [[String: Any]] = paths.map { path in
            ["path": path, "additions": diffLinesPerFile > 0 ? diffLinesPerFile : path.contains("Video") ? 6_000 : 1,
             "deletions": diffLinesPerFile > 0 ? 0 : path.contains("Video") ? 6_000 : 1,
             "changeType": diffLinesPerFile > 0 ? "ADDED" : "MODIFIED", "viewerViewedState": viewed.contains(path) ? "VIEWED" : "UNVIEWED"]
        }
        return try decodeDiffFixture(["id": "PR42", "baseRefOid": "base", "headRefOid": "head", "changedFiles": paths.count, "files": ["nodes": nodes, "pageInfo": ["hasNextPage": false]]])
    }
    func diffPatches(_ address: PullRequestAddress, page: Int, expected: PRDiffRevision) async throws -> [PRDiffPatch] {
        if let pagedDiffs { return try await pagedDiffs.diffPatches(address, page: page, expected: expected) }
        if diffEmptyFiles {
            var patches = [diffReviewThreads ? "binary.dat" : ".agents/.style.mdformat", "empty.txt", "unavailable.swift"].map { ["filename": $0, "sha": "empty-\($0)"] }
            patches.append(["filename": "renamed.txt", "previous_filename": "previous.txt", "sha": "renamed"])
            return try decodeDiffFixture(patches)
        }
        if diffLinesPerFile > 0 {
            let start = (page - 1) * PRDiffPatch.pageSize, end = min(start + PRDiffPatch.pageSize, diffFileCount)
            let patch = "@@ -0,0 +1,\(diffLinesPerFile) @@\n" + (0..<diffLinesPerFile).map { "+let value\($0) = \($0)\n" }.joined()
            return try decodeDiffFixture((start..<end).map { ["filename": diffFilePaths?[$0] ?? "Sources/Module\($0 / 100)/File\($0).swift", "sha": "file\($0)", "patch": patch] })
        }
        let large = "@@ -1,6000 +1,6000 @@\n" + (0..<6_000).map { "-let old\($0) = 1\n+let new\($0) = 2\n" }.joined()
        return try decodeDiffFixture([
            ["filename": "Sources/Audio.swift", "sha": "audio", "patch": "@@ -1 +1 @@\n-old\n+new"],
            ["filename": "Sources/Video.SWIFT", "sha": "video", "patch": large],
            ["filename": "android/Call.kt", "sha": "kotlin", "patch": "@@ -1 +1 @@\n-val x = 1\n+val x = 2"],
            ["filename": "README.md", "sha": "readme", "patch": "@@ -1 +1 @@\n-old\n+<script>window.untrustedRan=true</script>"]
        ])
    }
    func setFileViewed(_ address: PullRequestAddress, path: String, viewed: Bool, expected: PRDiffRevision) async throws {
        try await diffRecorder?.record(path, viewed)
    }
    func addLineComment(_ address: PullRequestAddress, selection: PRDiffLineSelection, body: String, expected: PRDiffRevision) async throws -> PRComment {
        try await diffRecorder?.comment(selection, body)
        return try decodeDiffFixture(["id": "new-comment", "body": body, "url": "https://github.com/orbit/nova/pull/42#discussion_r123", "createdAt": "2026-10-10T00:00:00Z"])
    }
}

private func decodeDiffFixture<T: Decodable>(_ value: Any) throws -> T {
    let decoder = JSONDecoder()
    decoder.dateDecodingStrategy = .iso8601
    return try decoder.decode(T.self, from: JSONSerialization.data(withJSONObject: value))
}

actor PRDiffPagedFixtureService: PullRequestDiffLoading {
    let linesPerFile: Int
    let fileCount: Int
    let oversizedFirstPatch: Bool
    private var catalogReleased = false, patchesReleased = false
    private var catalogGate: CheckedContinuation<Void, Never>?
    private var patchGate: CheckedContinuation<Void, Never>?
    private(set) var patchPages: [Int] = []
    private(set) var completedPatchPages: [Int] = []

    init(linesPerFile: Int = 1, fileCount: Int = 230, oversizedFirstPatch: Bool = false) {
        self.linesPerFile = linesPerFile
        self.fileCount = fileCount
        self.oversizedFirstPatch = oversizedFirstPatch
    }

    func releaseCatalog() { catalogReleased = true; catalogGate?.resume(); catalogGate = nil }
    func releasePatches() { patchesReleased = true; patchGate?.resume(); patchGate = nil }
    func release() { releaseCatalog(); releasePatches() }

    func diffSnapshot(_ address: PullRequestAddress, after: String?) async throws -> PRDiffSnapshot {
        let start = Int(after ?? "0") ?? 0, end = min(start + 100, fileCount)
        if start == 100, !catalogReleased { await withCheckedContinuation { catalogGate = $0 } }
        try Task.checkCancellation()
        return try decodeDiffFixture(["id": "PR42", "baseRefOid": "base", "headRefOid": "head", "changedFiles": fileCount,
            "files": ["nodes": (start..<end).map { ["path": "Sources/File\($0).swift", "additions": 1, "deletions": 1, "changeType": "MODIFIED", "viewerViewedState": "UNVIEWED"] },
                "pageInfo": ["hasNextPage": end < fileCount, "endCursor": String(end)]]])
    }
    func diffPatches(_ address: PullRequestAddress, page: Int, expected: PRDiffRevision) async throws -> [PRDiffPatch] {
        patchPages.append(page)
        if page == 2, !patchesReleased { await withCheckedContinuation { patchGate = $0 } }
        let start = (page - 1) * 100, end = min(start + 100, fileCount)
        let patch = "@@ -1,\(linesPerFile) +1,\(linesPerFile) @@\n" + (0..<linesPerFile).map { "-let old\($0) = 1\n+let new\($0) = 2\n" }.joined()
        let prefixLines = min(linesPerFile, 250)
        let prefixPatch = "@@ -0,0 +1,\(prefixLines) @@\n" + (0..<prefixLines).map { "+let value\($0) = \($0)\n" }.joined()
        let oversized = oversizedFirstPatch ? String(repeating: "x", count: 16_777_217) : nil
        let result: [PRDiffPatch] = try decodeDiffFixture((start..<end).map { index in
            let text = index == fileCount - 1 ? patch : prefixPatch
            return ["filename": "Sources/File\(index).swift", "sha": "blob\(index)", "patch": index == 0 ? oversized ?? text : text]
        })
        completedPatchPages.append(page)
        return result
    }
    func setFileViewed(_ address: PullRequestAddress, path: String, viewed: Bool, expected: PRDiffRevision) async throws {}
    func addLineComment(_ address: PullRequestAddress, selection: PRDiffLineSelection, body: String, expected: PRDiffRevision) async throws -> PRComment {
        throw GitHubAPIClientError.invalidResponse(message: "This fixture does not post comments.")
    }
}

actor PRDiffFixtureRecorder {
    private(set) var viewed: Set<String> = ["Sources/Audio.swift"]
    private var fails = false, delayed = false
    private var continuation: CheckedContinuation<Void, Never>?
    private(set) var commentSelection: PRDiffLineSelection?
    var waiting: Bool { continuation != nil }
    func setFailure(_ value: Bool) { fails = value }
    func setDelayed(_ value: Bool) { delayed = value }
    func setViewed(_ path: String, _ value: Bool) { if value { viewed.insert(path) } else { viewed.remove(path) } }
    func record(_ path: String, _ value: Bool) async throws {
        if delayed { await withCheckedContinuation { continuation = $0 } }
        if fails { throw GitHubAPIClientError.invalidResponse(message: "GitHub denied the viewed-state update.") }
        setViewed(path, value)
    }
    func complete() { continuation?.resume(); continuation = nil }
    func comment(_ selection: PRDiffLineSelection, _ body: String) throws {
        if fails { throw GitHubAPIClientError.invalidResponse(message: "GitHub denied the line comment.") }
        commentSelection = selection
    }
}
