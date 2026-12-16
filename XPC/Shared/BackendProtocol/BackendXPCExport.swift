import Foundation

/// Installs the service side of the ordinary channel before resuming the accepted connection.
final class BackendXPCExport: NSObject, BackendXPCWire, Sendable {
    private let session: BackendXPCServiceConnection

    init(session: BackendXPCServiceConnection) {
        self.session = session
    }

    func install(on connection: NSXPCConnection, requirement: String) {
        connection.setCodeSigningRequirement(requirement)
        connection.exportedInterface = NSXPCInterface(with: BackendXPCWire.self)
        connection.exportedObject = self
        connection.interruptionHandler = { [weak connection, session] in
            connection?.invalidate()
            Task { await session.close() }
        }
        connection.invalidationHandler = { [session] in Task { await session.close() } }
        connection.resume()
    }

    func backendHello(_ bytes: Data, reply: @escaping @Sendable (Data?) -> Void) {
        Task { reply(await session.hello(bytes)) }
    }

    func backendExchange(_ bytes: Data, reply: @escaping @Sendable (Data?) -> Void) {
        Task { reply(await session.exchange(bytes)) }
    }
}
