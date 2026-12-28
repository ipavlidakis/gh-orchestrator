import Foundation

@main
enum NativeUpdaterFixture {
    enum Failure: Error {
        case injected
        case expectedFailure
    }

    static func main() async throws {
        if CommandLine.arguments[1] == "--wait" {
            _ = readLine()
            return
        }
        let root = URL(filePath: CommandLine.arguments[1], directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        try checksum(in: root)
        try transaction(in: root)
        try olderRecoveryCopies(in: root)
        try await rejectsUnsignedApp(in: root)
        try assetOrigins()
        print("Passed checksum, atomic swap, replacement failures, recovery cleanup, unsigned app and anonymous asset origin fixtures.")
    }

    private static func checksum(in root: URL) throws {
        let dmg = root.appending(path: "synthetic.dmg")
        let checksum = root.appending(path: "synthetic.sha256.txt")
        try Data("abc".utf8).write(to: dmg)
        try "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD  synthetic.dmg\n"
            .write(to: checksum, atomically: true, encoding: .utf8)
        try NativeUpdateInstaller.verifyChecksum(dmg: dmg, checksum: checksum)
        try Data("corrupt".utf8).write(to: dmg)
        try rejects("did not match") { try NativeUpdateInstaller.verifyChecksum(dmg: dmg, checksum: checksum) }
        try "invalid".write(to: checksum, atomically: true, encoding: .utf8)
        try rejects("is invalid") { try NativeUpdateInstaller.verifyChecksum(dmg: dmg, checksum: checksum) }
    }

    private static func transaction(in root: URL) throws {
        let target = root.appending(path: "installed", directoryHint: .isDirectory)
        let staged = root.appending(path: "prepared", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: target, withIntermediateDirectories: false)
        try FileManager.default.createDirectory(at: staged, withIntermediateDirectories: false)
        try "old".write(to: target.appending(path: "marker"), atomically: true, encoding: .utf8)
        try "new".write(to: staged.appending(path: "marker"), atomically: true, encoding: .utf8)
        let transaction = UpdateBundleTransaction(target: target, staged: staged)
        try rejects("injected") {
            try transaction.replace(verify: { throw UpdatePlatformError("injected preflight failure") }, relaunch: {
                fatalError("Preflight failure reached relaunch")
            })
        }
        try expect("old", at: target)
        try rejects("injected") {
            try transaction.replace(verify: {}, swap: { _, _ in throw UpdatePlatformError("injected swap failure") }, relaunch: {
                fatalError("Swap failure reached relaunch")
            })
        }
        try expect("old", at: target)
        try rejects("previous app was restored") {
            try transaction.replace(verify: {}, relaunch: { throw Failure.injected })
        }
        try expect("old", at: target)
        try expect("new", at: staged)
        var calls = 0
        try rejects(staged.path) {
            try transaction.replace(verify: {}, swap: { left, right in
                calls += 1
                guard calls == 1 else { throw Failure.injected }
                try UpdateBundleTransaction.swap(left, right)
            }, relaunch: { throw Failure.injected })
        }
        try expect("new", at: target)
        try expect("old", at: staged)
        try transaction.replace(verify: {}, relaunch: {})
        try expect("old", at: target)
        try expect("new", at: staged)
    }

    private static func olderRecoveryCopies(in root: URL) throws {
        let files = FileManager.default
        let folder = root.appending(path: "Applications", directoryHint: .isDirectory)
        let outside = root.appending(path: "Outside", directoryHint: .isDirectory)
        let target = folder.appending(path: "GHOrchestrator.app", directoryHint: .isDirectory)
        func copy(_ name: String = "GHOrchestrator Recovery \(UUID().uuidString)", in parent: URL? = nil,
                  version: String = "0.9.9", id: String = "com.ipavlidakis.GHOrchestrator") throws -> URL {
            let copy = (parent ?? folder).appending(path: name, directoryHint: .isDirectory)
            try app(at: copy.appending(path: "GHOrchestrator.app", directoryHint: .isDirectory), version: version, id: id)
            return copy
        }
        func exists(_ url: URL) -> Bool { (try? files.attributesOfItem(atPath: url.path)) != nil }

        try app(at: target, version: "0.9.10")
        let current = try copy(version: "0.9.11")
        let older = try copy()
        let olderWithFinderData = try copy(version: "0.9.10")
        try Data().write(to: olderWithFinderData.appending(path: ".DS_Store"))

        var kept = [
            "wrong name": try copy("GHOrchestrator Recovery backup"),
            "name suffix": try copy("GHOrchestrator Recovery \(UUID().uuidString) 2"),
            "lowercase identifier": try copy("GHOrchestrator Recovery \(UUID().uuidString.lowercased())"),
            "other app": try copy(id: "com.example.Other"),
            "update in preparation": try copy(version: "0.9.11"),
        ]
        let extra = try copy()
        try Data("note".utf8).write(to: extra.appending(path: "note.txt"))
        kept["extra file"] = extra.appending(path: "GHOrchestrator.app/Contents/Info.plist")
        let partial = try copy()
        try files.removeItem(at: partial.appending(path: "GHOrchestrator.app/Contents/Info.plist"))
        kept["partly copied update"] = partial
        let linked = try copy(in: outside)
        let link = folder.appending(path: "GHOrchestrator Recovery \(UUID().uuidString)")
        try files.createSymbolicLink(at: link, withDestinationURL: linked)
        kept["symlink"] = link
        kept["symlink destination"] = linked.appending(path: "GHOrchestrator.app/Contents/Info.plist")
        let linkedApp = folder.appending(path: "GHOrchestrator Recovery \(UUID().uuidString)", directoryHint: .isDirectory)
        try files.createDirectory(at: linkedApp, withIntermediateDirectories: false)
        try files.createSymbolicLink(at: linkedApp.appending(path: "GHOrchestrator.app"),
                                     withDestinationURL: linked.appending(path: "GHOrchestrator.app"))
        kept["symlinked app"] = linkedApp

        // Start from the installed location, then move the running app the way an earlier update does.
        let running = try copy(version: "0.9.8")
        let runningApp = running.appending(path: "GHOrchestrator.app", directoryHint: .isDirectory)
        let launched = root.appending(path: "Launched.app", directoryHint: .isDirectory)
        try app(at: launched, version: "0.9.8")
        let executable = launched.appending(path: "Contents/GHOrchestrator")
        try files.copyItem(at: Bundle.main.executableURL!, to: executable)
        let process = Process()
        let input = Pipe()
        process.executableURL = executable
        process.arguments = ["--wait"]
        process.standardInput = input
        try process.run()
        defer { process.terminate() }
        try UpdateBundleTransaction.swap(launched, runningApp)
        kept["running app"] = runningApp.appending(path: "Contents/GHOrchestrator")

        let locked = try copy()
        let lockedFile = locked.appending(path: "GHOrchestrator.app/Contents/locked")
        try Data().write(to: lockedFile)
        try files.setAttributes([.immutable: true], ofItemAtPath: lockedFile.path)
        defer { try? files.setAttributes([.immutable: false], ofItemAtPath: lockedFile.path) }
        kept["failed deletion"] = lockedFile

        let staged = current.appending(path: "GHOrchestrator.app", directoryHint: .isDirectory)
        let transaction = UpdateBundleTransaction(target: target, staged: staged)
        let cleanup = {
            OlderRecoveryCopies(target: target, current: current, appID: "com.ipavlidakis.GHOrchestrator",
                                replacedVersion: "0.9.10").remove()
        }
        let before = try files.subpathsOfDirectory(atPath: folder.path).sorted()
        try rejects("injected") {
            try transaction.replace(verify: { throw UpdatePlatformError("injected") }, relaunch: {}, afterSuccess: cleanup)
        }
        try rejects("injected") {
            try transaction.replace(verify: {}, swap: { _, _ in throw UpdatePlatformError("injected") }, relaunch: {},
                                    afterSuccess: cleanup)
        }
        try rejects("previous app was restored") {
            try transaction.replace(verify: {}, relaunch: { throw Failure.injected }, afterSuccess: cleanup)
        }
        let after = try files.subpathsOfDirectory(atPath: folder.path).sorted()
        precondition(after == before, "A failed update removed files.")

        try transaction.replace(verify: {}, relaunch: {
            precondition(exists(older), "Cleanup ran before the relaunch step.")
        }, afterSuccess: cleanup)
        precondition(!exists(older) && !exists(olderWithFinderData), "An older recovery copy remains.")
        for (reason, url) in kept {
            precondition(exists(url), "Cleanup removed the \(reason) case.")
        }
        let versions = try [version(of: target), version(of: staged)]
        precondition(versions == ["0.9.11", "0.9.10"], "The copy from this update must stay.")

        input.fileHandleForWriting.closeFile()
        process.waitUntilExit()
        cleanup()
        precondition(!exists(running), "The copy must qualify after its app quits.")
    }

    private static func app(at url: URL, version: String, id: String = "com.ipavlidakis.GHOrchestrator") throws {
        let contents = url.appending(path: "Contents", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: contents, withIntermediateDirectories: true)
        try PropertyListSerialization.data(fromPropertyList: [
            "CFBundlePackageType": "APPL", "CFBundleIdentifier": id, "CFBundleShortVersionString": version,
        ], format: .xml, options: 0).write(to: contents.appending(path: "Info.plist"))
    }

    private static func version(of app: URL) throws -> String? {
        let data = try Data(contentsOf: app.appending(path: "Contents/Info.plist"))
        let info = try PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any]
        return info?["CFBundleShortVersionString"] as? String
    }

    private static func rejectsUnsignedApp(in root: URL) async throws {
        let target = root.appending(path: "Unsigned.app", directoryHint: .isDirectory)
        try app(at: target, version: "0.7.0")
        let asset = NativeUpdateInstaller.Asset(url: "https://example.invalid/synthetic.dmg", size: 3)
        let payload = NativeUpdateInstaller.Payload(version: "0.8.0", dmg: asset, checksum: asset)
        do {
            _ = try await NativeUpdateInstaller().prepare(payload, target: target)
        } catch {
            precondition(error.localizedDescription.contains("Developer ID signature"), error.localizedDescription)
            return
        }
        throw Failure.expectedFailure
    }

    private static func assetOrigins() throws {
        let root = "github.com/ipavlidakis/gh-orchestrator/releases/download/v0.8.0/synthetic.dmg"
        precondition(AnonymousUpdateTransport.assetURL("https://\(root)") != nil)
        for url in ["http://\(root)", "https://name@\(root)", "https://\(root)?token=synthetic",
                    "https://\(root)#fragment", "https://github.com.evil.invalid/anything"] {
            precondition(AnonymousUpdateTransport.assetURL(url) == nil)
        }
    }

    private static func expect(_ expected: String, at directory: URL) throws {
        let actual = try String(contentsOf: directory.appending(path: "marker"), encoding: .utf8)
        precondition(actual == expected)
    }

    private static func rejects(_ text: String, _ operation: () throws -> Void) throws {
        do {
            try operation()
        } catch {
            precondition(error.localizedDescription.contains(text), error.localizedDescription)
            return
        }
        throw Failure.expectedFailure
    }
}
