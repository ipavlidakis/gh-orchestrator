import CryptoKit
import Foundation
import GHOrchestratorCore
import Security

struct NativeUpdateInstaller: Sendable {
    struct Asset: Decodable, Sendable {
        let url: String
        let size: Int
    }

    struct Payload: Decodable, Sendable {
        let version: String
        let dmg: Asset
        let checksum: Asset
    }

    struct Prepared: Sendable {
        let directory: URL
        let target: URL
        let staged: URL
        let version: String
        let originalVersion: String
    }

    private static let appID = "com.ipavlidakis.GHOrchestrator"
    private static let team = "UBW6JB7T2F"
    private static let helperName = "GHOrchestratorXPC.xpc"
    private let runner = FoundationProcessRunner()
    private var files: FileManager { .default }

    func prepare(_ payload: Payload, target: URL) async throws -> Prepared {
        guard target.pathExtension == "app", target.standardizedFileURL.path == target.resolvingSymlinksInPath().path,
              files.isWritableFile(atPath: target.deletingLastPathComponent().path) else {
            throw UpdatePlatformError("Move GHOrchestrator to a writable Applications folder and try again.")
        }
        guard let originalVersion = Bundle(url: target)?.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String else {
            throw UpdatePlatformError("The installed app version could not be verified.")
        }
        try verifyApp(at: target, version: originalVersion)
        let work = files.temporaryDirectory.resolvingSymlinksInPath().appending(path: "GHOrchestratorUpdate-\(UUID().uuidString)", directoryHint: .isDirectory)
        let recovery = target.deletingLastPathComponent()
            .appending(path: "GHOrchestrator Recovery \(UUID().uuidString)", directoryHint: .isDirectory)
        let staged = recovery.appending(path: target.lastPathComponent, directoryHint: .isDirectory)
        let dmg = work.appending(path: "update.dmg")
        let checksum = work.appending(path: "update.sha256.txt")
        let mount = work.appending(path: "mount", directoryHint: .isDirectory)
        try privateDirectory(work)
        defer { try? files.removeItem(at: work) }
        try await download(payload.checksum, limit: 16 * 1024, to: checksum)
        try await download(payload.dmg, limit: 512 * 1024 * 1024, to: dmg)
        try Self.verifyChecksum(dmg: dmg, checksum: checksum)
        try Task.checkCancellation()

        try privateDirectory(mount)
        try run("/usr/bin/hdiutil", ["attach", dmg.path, "-nobrowse", "-readonly", "-mountpoint", mount.path])
        defer { try? run("/usr/bin/hdiutil", ["detach", mount.path, "-quiet"]) }

        let source = mount.appending(path: "GHOrchestrator.app", directoryHint: .isDirectory)
        try verifyApp(at: source, version: payload.version)
        try privateDirectory(recovery)
        do {
            try run("/usr/bin/ditto", [source.path, staged.path])
            try verifyApp(at: staged, version: payload.version)
            try Task.checkCancellation()
            return Prepared(directory: recovery, target: target, staged: staged, version: payload.version,
                            originalVersion: originalVersion)
        } catch {
            try? files.removeItem(at: recovery)
            throw error
        }
    }

    func discard(_ prepared: Prepared) {
        try? files.removeItem(at: prepared.directory)
    }

    func install(_ prepared: Prepared, pid: Int32) throws {
        let transaction = UpdateBundleTransaction(target: prepared.target, staged: prepared.staged)
        try transaction.replace {
            try verifyApp(at: prepared.target, version: prepared.originalVersion)
            try verifyApp(at: prepared.staged, version: prepared.version)
        } relaunch: {
            let process = Process()
            process.executableURL = URL(filePath: "/bin/zsh")
            process.arguments = ["-fc", """
                while /bin/kill -0 "$1" 2>/dev/null; do /bin/sleep 0.2; done
                /usr/bin/open -n "$2"
                """, "GHOrchestratorUpdate", String(pid), prepared.target.path]
            try process.run()
        } afterSuccess: {
            OlderRecoveryCopies(target: prepared.target, current: prepared.directory, appID: Self.appID,
                                replacedVersion: prepared.originalVersion).remove()
        }
    }

    private func privateDirectory(_ directory: URL) throws {
        try files.createDirectory(at: directory, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
    }

    private func download(_ asset: Asset, limit: Int, to destination: URL) async throws {
        guard (1...limit).contains(asset.size), let source = AnonymousUpdateTransport.assetURL(asset.url),
              files.createFile(atPath: destination.path, contents: nil, attributes: [.posixPermissions: 0o600]) else {
            throw UpdatePlatformError("The release asset could not be prepared for download.")
        }
        let response = try await AnonymousUpdateTransport.send(URLRequest(url: source), limit: asset.size, to: destination)
        guard response.http.statusCode == 200 else {
            throw UpdatePlatformError("The release asset download returned HTTP \(response.http.statusCode).")
        }
        let size = try destination.resourceValues(forKeys: [.fileSizeKey]).fileSize
        guard size == asset.size else {
            throw UpdatePlatformError("The downloaded file size does not match the release metadata.")
        }
    }

    static func verifyChecksum(dmg: URL, checksum: URL) throws {
        let text = try String(contentsOf: checksum, encoding: .utf8)
        guard let token = text.split(whereSeparator: \.isWhitespace).first, token.utf8.count == 64,
              token.utf8.allSatisfy({ (48...57).contains($0) || (65...70).contains($0) || (97...102).contains($0) }) else {
            throw UpdatePlatformError("The update checksum file is invalid.")
        }
        let file = try FileHandle(forReadingFrom: dmg)
        defer { try? file.close() }
        var hasher = SHA256()
        while let bytes = try file.read(upToCount: 1_048_576), !bytes.isEmpty {
            hasher.update(data: bytes)
        }
        let digest = hasher.finalize().map { String(format: "%02x", $0) }.joined()
        guard token.lowercased() == digest else {
            throw UpdatePlatformError("The downloaded update did not match the release checksum.")
        }
    }

    private func verifyApp(at url: URL, version: String) throws {
        try verifyCode(url, identifier: Self.appID)
        guard Bundle(url: url)?.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String == version else {
            throw UpdatePlatformError("The signed app version does not match the release.")
        }
        let helper = url.appending(path: "Contents/XPCServices/\(Self.helperName)", directoryHint: .isDirectory)
        try verifyCode(helper, identifier: "\(Self.appID).Backend")
    }

    private func verifyCode(_ url: URL, identifier: String) throws {
        let requirementText = """
            anchor apple generic and identifier "\(identifier)"
            and certificate leaf[subject.OU] = "\(Self.team)"
            and certificate 1[field.1.2.840.113635.100.6.2.6] exists
            and certificate leaf[field.1.2.840.113635.100.6.1.13] exists
            """
        var requirement: SecRequirement?
        var code: SecStaticCode?
        let flags = SecCSFlags(rawValue: kSecCSCheckAllArchitectures | kSecCSStrictValidate | kSecCSCheckNestedCode)
        guard url.standardizedFileURL.path == url.resolvingSymlinksInPath().path,
              SecRequirementCreateWithString(requirementText as CFString, SecCSFlags(), &requirement) == errSecSuccess,
              SecStaticCodeCreateWithPath(url as CFURL, SecCSFlags(), &code) == errSecSuccess, let code, let requirement,
              SecStaticCodeCheckValidity(code, flags, requirement) == errSecSuccess
        else {
            throw UpdatePlatformError("Could not verify the Developer ID signature for \(url.lastPathComponent).")
        }
    }

    private func run(_ command: String, _ arguments: [String]) throws {
        let result = try runner.run(ProcessCommand(command: command, arguments: arguments))
        guard result.exitCode == 0 else {
            throw UpdatePlatformError("\(URL(filePath: command).lastPathComponent) failed while preparing the update.")
        }
    }
}
