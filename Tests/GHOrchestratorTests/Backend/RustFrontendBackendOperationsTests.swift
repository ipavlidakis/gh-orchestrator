import Foundation
import Testing
@testable import GHOrchestrator

@MainActor
struct RustFrontendBackendOperationsTests {
    @Test
    func cancelledAndRetiredHeldOperationsPublishOneTerminal() async throws {
        let operations = RustFrontendBackendOperations()
        let read = Hold()
        let write = Hold()
        let accountRead = Hold()
        let events = Mailbox()
        let command = UUID()
        let address = BackendXPCAddress(owner: "fixture", repository: "repo", number: 1)
        let request = BackendXPCWrite.viewer(.init(address: address, operation: .reply(threadID: "thread", body: "Fixture")))

        #expect(operations.admit(id: 1, scope: 10, request: .synchronize(wait: true), callback: events.record) { _ in
            await read.wait()
            return .init(authority: UUID(), reply: .acknowledged)
        })
        #expect(operations.admit(id: 2, scope: 20, request: .write(request, command: command), callback: events.record) { operation in
            try operations.beginWrite(operation)
            await write.wait()
            return .init(authority: UUID(), reply: .acknowledged)
        })
        #expect(operations.admit(id: 3, scope: 30, request: .status, callback: events.record) { _ in
            await accountRead.wait()
            return .init(authority: UUID(), reply: .acknowledged)
        })
        await read.started()
        await write.started()
        await accountRead.started()
        operations.cancel(1)
        operations.retire(scope: 20, reason: .expiredReference)
        operations.retire(reason: .staleGeneration)
        await events.waitForCount(3)
        #expect(events.failures.contains(.backend(.cancelled)))
        #expect(events.failures.contains(.backend(.uncertain(command: command))))
        #expect(events.failures.contains(.backend(.staleGeneration)))
        read.release()
        write.release()
        accountRead.release()

        // Process a new operation after the released tasks and confirm the old IDs stay retired.
        #expect(!operations.admit(id: 2, scope: 20, request: .status, callback: events.record) { _ in
            Issue.record("A retired operation ID was reused")
            return .init(authority: nil, reply: .acknowledged)
        })
        #expect(operations.admit(id: 4, scope: 0, request: .status, callback: events.record) { _ in
            .init(authority: nil, reply: .acknowledged)
        })
        await events.waitForCount(4)
        #expect(events.count == 4 && events.failures.count == 3)
    }

    @Test
    func cancellingAnAdmittedWritePreservesItsTypedRejection() async {
        let operations = RustFrontendBackendOperations()
        let held = Hold()
        let events = Mailbox()
        let address = BackendXPCAddress(owner: "fixture", repository: "repo", number: 1)
        let request = BackendXPCWrite.viewer(.init(address: address, operation: .reply(threadID: "thread", body: "Fixture")))
        #expect(operations.admit(id: 1, scope: 1, request: .write(request, command: UUID()), callback: events.record) { operation in
            try operations.beginWrite(operation)
            await held.wait()
            throw BackendXPCFailure.denied
        })
        await held.started()
        operations.cancel(1)
        #expect(events.count == 0)
        held.release()
        await events.waitForCount(1)
        #expect(events.failures == [.backend(.denied)])
    }

    @Test
    func cABIRejectsMalformedRequestsAndDeliversDeferredTerminalAfterShutdown() async throws {
        let broker = XPCSessionBroker(credentials: .init(store: AppGitHubFixtureCredentialStore()))
        let host = RustFrontendBackendABI.register(.init(
            connection: XPCBackendConnection(peer: nil, broker: broker), broker: broker
        ))
        let response = AsyncStream<ABIEvent>.makeStream()
        let opaque = Unmanaged.passRetained(ABIReceiver(response.continuation)).toOpaque()
        defer { Unmanaged<ABIReceiver>.fromOpaque(opaque).release() }
        var events = response.stream.makeAsyncIterator()

        let malformed = Data(#"{"request":{"configure":{"_0":7}}}"#.utf8)
        let rejected = malformed.withUnsafeBytes {
            ghFrontendBackendSubmit(host, 0, 1, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, opaque, recordABIEvent)
        }
        #expect(rejected == 1)

        let connect = Data(#"{"request":{"connectGitHubCLI":{}}}"#.utf8)
        let admitted = connect.withUnsafeBytes {
            ghFrontendBackendSubmit(host, 0, 1, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, opaque, recordABIEvent)
        }
        try #require(admitted == 0)
        #expect(ghFrontendBackendShutdown(host) == 0)
        #expect(ghFrontendBackendCancel(host, 1) == 2)
        let terminal = try #require(await events.next())
        #expect(terminal.id == 1 && terminal.kind == 3)
        #expect(try BackendXPCCodec.decode(RustFrontendBackendFailure.self, from: terminal.data) == .backend(.cancelled))
    }

    @MainActor
    private final class Hold {
        private var work: CheckedContinuation<Void, Never>?
        private var arrival: CheckedContinuation<Void, Never>?

        func wait() async {
            await withCheckedContinuation {
                work = $0
                arrival?.resume()
                arrival = nil
            }
        }

        func started() async {
            if work != nil { return }
            await withCheckedContinuation { arrival = $0 }
        }

        func release() {
            work?.resume()
            work = nil
        }
    }

    @MainActor
    private final class Mailbox {
        private let change = AsyncStream<Void>.makeStream()
        private(set) var count = 0
        private(set) var failures: [RustFrontendBackendFailure] = []

        func record(_ event: RustFrontendBackendOperations.Event) {
            count += 1
            if case .failure(let failure) = event { failures.append(failure) }
            change.continuation.yield(())
        }

        func waitForCount(_ count: Int) async {
            var iterator = change.stream.makeAsyncIterator()
            while self.count < count { _ = await iterator.next() }
        }
    }
}

private struct ABIEvent {
    let id: UInt64
    let kind: UInt32
    let data: Data
}

private final class ABIReceiver {
    let continuation: AsyncStream<ABIEvent>.Continuation

    init(_ continuation: AsyncStream<ABIEvent>.Continuation) {
        self.continuation = continuation
    }
}

private let recordABIEvent: RustFrontendBackendCallback = { context, id, kind, bytes, count in
    guard let context, let bytes else { return }
    Unmanaged<ABIReceiver>.fromOpaque(context).takeUnretainedValue().continuation.yield(
        ABIEvent(id: id, kind: kind, data: Data(bytes: bytes, count: count))
    )
}
