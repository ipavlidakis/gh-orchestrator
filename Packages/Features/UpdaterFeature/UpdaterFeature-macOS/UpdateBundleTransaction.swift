import Darwin
import Foundation

/// Swaps two sibling-volume directories atomically. The old bundle becomes a recovery copy.
struct UpdateBundleTransaction {
    let target: URL
    let staged: URL

    func replace(
        verify: () throws -> Void,
        swap: (URL, URL) throws -> Void = Self.swap,
        relaunch: () throws -> Void,
        afterSuccess: () -> Void = {}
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
        afterSuccess()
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

/// Removes the recovery copies that earlier updates left beside the installed app.
struct OlderRecoveryCopies {
    private static let prefix = "GHOrchestrator Recovery "
    private static let appName = "GHOrchestrator.app"

    let target: URL
    let current: URL
    let appID: String
    /// The version that this update replaced. An update that is still being prepared holds a newer
    /// version in the same kind of folder, so a copy above this version is never removed.
    let replacedVersion: String
    private var files: FileManager { .default }

    /// Best effort. A copy that does not qualify or cannot be removed stays in place.
    func remove() {
        let parent = target.deletingLastPathComponent()
        for name in (try? files.contentsOfDirectory(atPath: parent.path)) ?? [] {
            let folder = parent.appending(path: name, directoryHint: .isDirectory)
            guard name != current.lastPathComponent, isOlderCopy(folder, name: name), !isRunning(from: name) else { continue }
            do {
                try files.removeItem(at: folder.appending(path: Self.appName, directoryHint: .isDirectory))
                unlink(folder.appending(path: ".DS_Store").path)
                // Unlike a recursive removal, rmdir keeps a file that arrived after the check.
                rmdir(folder.path)
            } catch {
                continue
            }
        }
    }

    private func isOlderCopy(_ folder: URL, name: String) -> Bool {
        let id = String(name.dropFirst(Self.prefix.count))
        let app = folder.appending(path: Self.appName, directoryHint: .isDirectory)
        guard name.hasPrefix(Self.prefix), UUID(uuidString: id)?.uuidString == id,
              isRealDirectory(folder), isRealDirectory(app),
              let contents = try? files.contentsOfDirectory(atPath: folder.path),
              contents.filter({ $0 != ".DS_Store" }) == [Self.appName],
              let data = try? Data(contentsOf: app.appending(path: "Contents/Info.plist")),
              let info = try? PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any],
              info["CFBundleIdentifier"] as? String == appID,
              let version = info["CFBundleShortVersionString"] as? String else { return false }
        return version.compare(replacedVersion, options: .numeric) != .orderedDescending
    }

    private func isRealDirectory(_ url: URL) -> Bool {
        (try? files.attributesOfItem(atPath: url.path))?[.type] as? FileAttributeType == .typeDirectory
    }

    /// Asks the kernel for current executable paths. An app that an earlier update moved into its recovery
    /// folder while it was running still reports its launch location through NSRunningApplication.
    private func isRunning(from folderName: String) -> Bool {
        var pids = [pid_t](repeating: 0, count: Int(proc_listallpids(nil, 0)) + 256)
        let count = proc_listallpids(&pids, Int32(pids.count * MemoryLayout<pid_t>.stride))
        guard count > 0, count < pids.count else { return true }
        var path = [UInt8](repeating: 0, count: 4 * Int(MAXPATHLEN))
        return pids.prefix(Int(count)).contains { pid in
            let length = Int(proc_pidpath(pid, &path, UInt32(path.count)))
            return length > 0 && String(decoding: path.prefix(length), as: UTF8.self).contains("/\(folderName)/")
        }
    }
}

struct RecoveryRequired: LocalizedError {
    let previousApp: URL

    var errorDescription: String? {
        "The update could not relaunch. Reopen GHOrchestrator or restore the previous app from \(previousApp.path)."
    }
}
