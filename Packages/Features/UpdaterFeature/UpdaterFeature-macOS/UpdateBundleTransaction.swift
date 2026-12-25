import Darwin
import Foundation

/// Swaps two sibling-volume directories atomically. The old bundle becomes a recovery copy.
struct UpdateBundleTransaction {
    let target: URL
    let staged: URL

    func replace(
        verify: () throws -> Void,
        swap: (URL, URL) throws -> Void = Self.swap,
        relaunch: () throws -> Void
    ) throws {
        try verify()
        try swap(target, staged)
        do {
            try relaunch()
        } catch {
            let launchError = error
            do {
                try swap(target, staged)
            } catch {
                throw RecoveryRequired(previousApp: staged)
            }
            throw UpdatePlatformError("The previous app was restored. \(launchError.localizedDescription)")
        }
    }

    static func swap(_ first: URL, _ second: URL) throws {
        let result = first.withUnsafeFileSystemRepresentation { firstPath in
            second.withUnsafeFileSystemRepresentation { secondPath in
                renameatx_np(AT_FDCWD, firstPath, AT_FDCWD, secondPath, UInt32(RENAME_SWAP))
            }
        }
        guard result == 0 else {
            throw UpdatePlatformError("This location could not atomically replace GHOrchestrator (error \(errno)).")
        }
    }
}

struct RecoveryRequired: LocalizedError {
    let previousApp: URL

    var errorDescription: String? {
        "The update could not relaunch. Reopen GHOrchestrator or restore the previous app from \(previousApp.path)."
    }
}
