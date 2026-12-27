import Foundation

/// Reads the github.com token of the user's GitHub CLI login. It makes no GitHub requests and changes no `gh` state.
struct GitHubCLI: Sendable {
    /// Failures carry no output from `gh`, which can contain the token.
    enum Failure: String, Error, Codable, Sendable {
        case missing, loggedOut, outdated, timedOut, unusable
        /// GitHub rejected the token, or its account could not be confirmed.
        case rejected, unverified
    }

    private static let outputLimit = 16 * 1_024

    /// GUI apps do not inherit the shell PATH. These are the Homebrew locations, and the second is also the
    /// location used by GitHub's installer package.
    var executables = ["/opt/homebrew/bin/gh", "/usr/local/bin/gh"]
    var timeout: TimeInterval = 10

    func token() async throws -> String {
        try await withCheckedThrowingContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                continuation.resume(with: Result { try readToken() })
            }
        }
    }

    private func readToken() throws -> String {
        guard let executable = executables.first(where: FileManager.default.isExecutableFile) else { throw Failure.missing }
        let result = try run(executable, ["auth", "token", "--hostname", "github.com"])
        guard result.succeeded else {
            let message = String(decoding: result.errors, as: UTF8.self)
            // `gh auth token` arrived in 2.17.0. Older versions reject its flag or name.
            if message.contains("unknown flag") || message.contains("unknown command") { throw Failure.outdated }
            throw message.contains("no oauth token") ? Failure.loggedOut : Failure.unusable
        }
        let output = String(decoding: result.output, as: UTF8.self)
        let token = output.hasSuffix("\n") ? String(output.dropLast()) : output
        guard token.wholeMatch(of: /[A-Za-z0-9_.\-]{8,1024}/) != nil else { throw Failure.unusable }
        return token
    }

    private func run(_ executable: String, _ arguments: [String]) throws -> (succeeded: Bool, output: Data, errors: Data) {
        let process = Process()
        process.executableURL = URL(filePath: executable)
        process.arguments = arguments
        process.currentDirectoryURL = URL(filePath: "/")
        // A fixed environment keeps GH_TOKEN, GITHUB_TOKEN and debug settings away from gh.
        process.environment = [
            "HOME": FileManager.default.homeDirectoryForCurrentUser.path, "USER": NSUserName(), "LOGNAME": NSUserName(),
            "TMPDIR": NSTemporaryDirectory(), "PATH": "/usr/bin:/bin:/usr/sbin:/sbin",
            "GH_DEBUG": "", "GH_PROMPT_DISABLED": "1", "GH_NO_UPDATE_NOTIFIER": "1", "NO_COLOR": "1"
        ]
        let pipes = [Pipe(), Pipe()]
        process.standardInput = FileHandle.nullDevice
        process.standardOutput = pipes[0]
        process.standardError = pipes[1]
        let exited = DispatchSemaphore(value: 0)
        process.terminationHandler = { _ in exited.signal() }
        let deadline = DispatchTime.now() + timeout
        do { try process.run() } catch { throw Failure.unusable }
        defer { if process.isRunning { kill(process.processIdentifier, SIGKILL) } }

        // One poll loop drains both pipes, so neither can fill up and block gh.
        var collected = [Data(), Data()]
        var descriptors = pipes.map { pollfd(fd: $0.fileHandleForReading.fileDescriptor, events: Int16(POLLIN), revents: 0) }
        var buffer = [UInt8](repeating: 0, count: 4_096)
        while descriptors.contains(where: { $0.fd >= 0 }) {
            let now = DispatchTime.now()
            guard now < deadline else { throw Failure.timedOut }
            let remaining = (deadline.uptimeNanoseconds - now.uptimeNanoseconds) / 1_000_000 + 1
            guard poll(&descriptors, nfds_t(descriptors.count), Int32(clamping: remaining)) >= 0 || errno == EINTR else {
                throw Failure.unusable
            }
            for index in descriptors.indices where descriptors[index].fd >= 0 && descriptors[index].revents != 0 {
                descriptors[index].revents = 0
                let count = read(descriptors[index].fd, &buffer, buffer.count)
                if count > 0 {
                    collected[index].append(contentsOf: buffer[..<count])
                    guard collected[index].count <= Self.outputLimit else { throw Failure.unusable }
                } else if count == 0 || errno != EINTR {
                    descriptors[index].fd = -1
                }
            }
        }
        guard exited.wait(timeout: deadline) == .success else { throw Failure.timedOut }
        return (process.terminationReason == .exit && process.terminationStatus == 0, collected[0], collected[1])
    }
}
