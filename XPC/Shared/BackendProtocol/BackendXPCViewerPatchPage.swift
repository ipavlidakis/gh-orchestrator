import Foundation
import GitHubCoreModels

/// One REST page of patches, transferred separately from the paged file catalog.
struct BackendXPCViewerPatchPage: Codable, Equatable, Sendable {
    let id: UUID
    let number: Int
    let revision: PRDiffRevision
    /// Absent for the patches of the pull request, empty for its commits, else a commit's object ID.
    var commit: String? = nil

    static let maximumBytes = 32 * 1024 * 1024
}

struct BackendXPCViewerPatchChunk: Codable, Equatable, Sendable {
    let page: BackendXPCViewerPatchPage
    let bytes: Data
    let nextOffset: Int?

    static let maximumBytes = 64 * 1024

    func isValid(for expected: BackendXPCViewerPatchPage, offset: Int) -> Bool {
        guard page == expected, offset >= 0, !bytes.isEmpty, bytes.count <= Self.maximumBytes else { return false }
        let (end, overflow) = offset.addingReportingOverflow(bytes.count)
        guard !overflow, end <= BackendXPCViewerPatchPage.maximumBytes else { return false }
        guard let nextOffset else { return true }
        return nextOffset == end && nextOffset < BackendXPCViewerPatchPage.maximumBytes
    }
}
