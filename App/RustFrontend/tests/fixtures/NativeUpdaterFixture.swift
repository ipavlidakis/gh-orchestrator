import Foundation

@main
enum NativeUpdaterFixture {
    enum Failure: Error {
        case injected
        case expectedFailure
    }

    static func main() async throws {
        let root = URL(filePath: CommandLine.arguments[1], directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        try checksum(in: root)
        try transaction(in: root)
        try await rejectsUnsignedApp(in: root)
        try assetOrigins()
        print("Passed checksum, atomic swap, replacement failures, unsigned app and anonymous asset origin fixtures.")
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

    private static func rejectsUnsignedApp(in root: URL) async throws {
        let target = root.appending(path: "Unsigned.app", directoryHint: .isDirectory)
        let contents = target.appending(path: "Contents", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: contents, withIntermediateDirectories: true)
        let plist = try PropertyListSerialization.data(fromPropertyList: [
            "CFBundlePackageType": "APPL",
            "CFBundleIdentifier": "com.ipavlidakis.GHOrchestrator",
            "CFBundleShortVersionString": "0.7.0",
        ], format: .xml, options: 0)
        try plist.write(to: contents.appending(path: "Info.plist"))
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
