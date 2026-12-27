import Foundation
import GitHubCoreModels

/// One host per frontend launch. It owns the bridge scopes and delegates authenticated work
/// to the app's single signed v2 connection and legacy session broker.
@MainActor
final class RustFrontendBackendHost {
    typealias Authorize = @MainActor (@MainActor (String, URL) -> Void) async throws -> String?
    typealias Context = XPCBackendConnection.Context

    struct GitHubCLISource {
        let credentials: GitHubCLICredentialStore
        let cli: GitHubCLI
        /// Confirms the token's account and commits it as the current session.
        let commit: @MainActor (String) async throws -> String
    }

    private struct Authority: Equatable {
        let account: UUID
        let incarnation: UUID

        init(_ context: Context) {
            account = context.generation.account
            incarnation = context.peer.incarnation
        }
    }

    let connection: XPCBackendConnection
    private let broker: XPCSessionBroker
    private let authorize: Authorize?
    private let gitHubCLI: GitHubCLISource?
    private let operations = RustFrontendBackendOperations()
    private var scopes: [UInt64: RustFrontendBackendScope] = [:]
    private var nextScope: UInt64 = 0
    private var authority: (key: Authority, token: UUID)?
    private var sessionOperation: UInt64?
    private var closed = false

    init(
        connection: XPCBackendConnection, broker: XPCSessionBroker, gitHubCLI: GitHubCLISource? = nil,
        authorize: Authorize? = nil
    ) {
        self.connection = connection
        self.broker = broker
        self.gitHubCLI = gitHubCLI
        self.authorize = authorize
    }

#if RUST_BACKEND_RUNTIME
    /// The caller loads OAuth configuration privately and supplies the existing app-owned credential store.
    static func production(
        bundle: Bundle = .main, credentials: AppGitHubCredentials, configuration: OAuthAppConfiguration?
    ) throws -> RustFrontendBackendHost {
        let peer = try productionPeer(in: bundle)
        return production(peer: peer, credentials: credentials, configuration: configuration)
    }

    private static func productionPeer(in bundle: Bundle) throws -> XPCPeerIdentity {
        let helperURL = bundle.bundleURL.appending(path: "Contents/XPCServices/GHOrchestratorXPC.xpc")
        guard let peer = XPCPeerIdentity(bundle: bundle), Bundle(url: helperURL)?.bundleIdentifier == peer.identifier else {
            throw RustFrontendBackendFailure.helperUnavailable
        }
        return peer
    }

    static func forLaunch(
        bundle: Bundle = .main, credentials: AppGitHubCredentials, configuration: OAuthAppConfiguration?
    ) -> RustFrontendBackendHost {
        production(peer: try? productionPeer(in: bundle), credentials: credentials, configuration: configuration)
    }

    private static func production(
        peer: XPCPeerIdentity?, credentials: AppGitHubCredentials, configuration: OAuthAppConfiguration?
    ) -> RustFrontendBackendHost {
#if RUST_ONLY_BACKEND
        let broker = XPCSessionBroker(credentials: credentials)
#else
        let broker = XPCSessionBroker(credentials: credentials, usesRustGitHub: true)
#endif
        let connection = XPCBackendConnection(
            peer: peer, broker: broker, requiring: BackendXPCCapability.ordinary.union([.rustGitHub]),
            reportNegotiationFailures: true
        )
        let authorize: Authorize? = configuration.map { configuration in
            { showCode in
                let client = await connection.rustAuthorizationClient(reportNegotiationFailures: true)
                try Task.checkCancellation()
                let result = try await RustOAuthAuthorization(client: client, broker: broker)
                    .authorizeGitHub(configuration: configuration, showCode: showCode)
                return result.username
            }
        }
        let gitHubCLI = (credentials.store as? GitHubCLICredentialStore).map { store in
            GitHubCLISource(credentials: store, cli: GitHubCLI()) { token in
                let client = await connection.rustAuthorizationClient(reportNegotiationFailures: true)
                return try await RustOAuthAuthorization(client: client, broker: broker)
                    .authorizeGitHubCLI(token: token, requiring: .rustGitHubOAuth)
            }
        }
        return RustFrontendBackendHost(connection: connection, broker: broker, gitHubCLI: gitHubCLI, authorize: authorize)
    }
#endif

    func authorizeSession(showCode: @MainActor (String, URL) -> Void) async throws -> String? {
        guard let authorize else { throw RustFrontendBackendFailure.missingOAuthConfiguration }
        return try await authorize(showCode)
    }

    func open(_ kind: BackendXPCScope) -> UInt64? {
        guard !closed, sessionOperation == nil, scopes.count < 64, nextScope < UInt64.max else { return nil }
        switch kind {
        case .status, .actions: return nil
        case .pullRequest(let address):
            guard address.viewerAddress != nil else { return nil }
        default: break
        }
        nextScope += 1
        scopes[nextScope] = RustFrontendBackendScope(kind: kind, connection: connection)
        return nextScope
    }

    func submit(
        id: UInt64, scope handle: UInt64, expectedAuthority: UUID?, request: RustFrontendBackendRequest,
        callback: @escaping RustFrontendBackendOperations.Callback
    ) -> Bool {
        guard !closed, handle == 0 || scopes[handle] != nil else { return false }
        let scope = scopes[handle]
        return operations.admit(id: id, scope: handle, request: request, callback: callback) { operation in
            try await self.execute(request, in: scope, expectedAuthority: expectedAuthority, operation: operation)
        }
    }

    func cancel(_ id: UInt64) { operations.cancel(id) }

    func close(_ handle: UInt64) {
        guard let scope = scopes.removeValue(forKey: handle) else { return }
        operations.retire(scope: handle, reason: .expiredReference)
        Task { await scope.close() }
    }

    func shutdown() {
        guard !closed else { return }
        closed = true
        operations.retire(reason: .cancelled)
        let retired = Array(scopes.values)
        scopes.removeAll()
        Task {
            await broker.shutdown()
            await connection.disconnect()
            for scope in retired { await scope.close() }
        }
    }

    private func execute(
        _ request: RustFrontendBackendRequest, in scope: RustFrontendBackendScope?, expectedAuthority: UUID?,
        operation: RustFrontendBackendOperations.Operation
    ) async throws -> RustFrontendBackendSuccess {
        if request.changesSession {
            guard scope == nil else { throw BackendXPCFailure.invalidMessage }
            let reply = try await changeSession(request, operation: operation)
            return RustFrontendBackendSuccess(authority: nil, reply: reply)
        }
        if case .checkGitHubCLI = request {
            guard scope == nil, let gitHubCLI else { throw BackendXPCFailure.invalidMessage }
            var failure: GitHubCLI.Failure?
            do { _ = try await gitHubCLI.cli.token() } catch { failure = error as? GitHubCLI.Failure ?? .unusable }
            let selected = gitHubCLI.credentials.isSelected
            return RustFrontendBackendSuccess(authority: nil, reply: .gitHubCLI(failure: failure, selected: selected))
        }
        guard sessionOperation == nil else { throw BackendXPCFailure.unavailable }
        if case .status = request, scope == nil, gitHubCLI?.credentials.needsToken == true {
            _ = try await changeSession(.connectGitHubCLI, operation: operation)
        }
        guard expectedAuthority == nil || expectedAuthority == authority?.token else {
            throw BackendXPCFailure.staleGeneration
        }
        switch request {
        case .configure, .refresh, .dashboardChecks, .read, .write:
            guard expectedAuthority != nil else { throw BackendXPCFailure.invalidMessage }
        default: break
        }
        let context = try await connection.requestContext()
        try await connection.checkCurrent(context)
        try scope?.checkAccount(context.generation.account)
        let token = observe(context)
        guard expectedAuthority == nil || expectedAuthority == token else { throw BackendXPCFailure.staleGeneration }

        let reply: RustFrontendBackendReply
        switch request {
        case .status:
            guard scope == nil else { throw BackendXPCFailure.invalidMessage }
            reply = .ready(
                version: context.peer.version, capabilities: context.peer.capabilities.sorted { $0.rawValue < $1.rawValue },
                account: context.username, source: gitHubCLI?.credentials.isSelected == true ? .gitHubCLI : .oauth
            )
        case .configure(let configuration):
            guard scope == nil else { throw BackendXPCFailure.invalidMessage }
            try await connection.configure(configuration, in: context)
            reply = .acknowledged
        case .refresh(let category, let afterMutation):
            guard scope?.kind == .dashboard(category) else { throw BackendXPCFailure.invalidMessage }
            try await connection.refreshDashboard(category, afterMutation: afterMutation, in: context)
            reply = .acknowledged
        case .synchronize(let wait):
            guard let scope else { throw BackendXPCFailure.invalidMessage }
            let (state, references) = try await scope.synchronize(wait: wait, in: context)
            reply = .feed(state, dashboardReferences: references)
        case .dashboardChecks(let reference, let limit):
            guard let scope else { throw BackendXPCFailure.invalidMessage }
            let read = try scope.dashboardChecks(reference: reference, limit: limit)
            reply = .read(try await scope.read(.dashboard(read), in: context))
        case .read(let read):
            guard let scope else { throw BackendXPCFailure.invalidMessage }
            reply = .read(try await scope.read(read, in: context))
        case .write(let write, let command):
            guard let scope else { throw BackendXPCFailure.invalidMessage }
            let (bound, revision) = try await scope.prepare(write, command: command, in: context)
            guard scope.revision == revision else { throw BackendXPCFailure.staleReference }
            try operations.beginWrite(operation)
            let result = try await connection.write(write, id: command, in: bound)
            guard scope.revision == revision else { throw BackendXPCFailure.uncertain(command: command) }
            reply = .written(result)
        case .authorize, .signOut, .checkGitHubCLI, .connectGitHubCLI:
            throw BackendXPCFailure.invalidMessage
        }
        // The connection checks the write receipt and maps lost or superseded replies
        // to uncertainty. A read also has to be current at publication to the frontend.
        if request.command == nil {
            try await connection.checkCurrent(context)
        }
        guard authority?.token == token, sessionOperation == nil else {
            if let command = request.command { throw BackendXPCFailure.uncertain(command: command) }
            throw BackendXPCFailure.staleGeneration
        }
        return RustFrontendBackendSuccess(authority: token, reply: reply)
    }

    private func connect(_ source: GitHubCLISource, token: Result<String, any Error>) async throws -> String {
        do {
            let token = try token.get()
            await connection.retireInstalledAccount()
            return try await source.commit(token)
        } catch {
            // A selected CLI that can no longer supply an account ends the session. The choice stays.
            if source.credentials.isSelected { try? await connection.signOut() }
            switch RustFrontendBackendFailure(error) {
            case .backend(.denied): throw GitHubCLI.Failure.rejected
            case .gitHubCLI, .helperUnavailable, .incompatibleHelper, .connectionRejected, .backend(.cancelled): throw error
            default: throw GitHubCLI.Failure.unverified
            }
        }
    }

    private func observe(_ context: Context) -> UUID {
        let key = Authority(context)
        if let authority, authority.key == key { return authority.token }
        for scope in scopes.values { scope.clearReferences() }
        let token = UUID()
        authority = (key, token)
        return token
    }

    private func changeSession(
        _ request: RustFrontendBackendRequest, operation: RustFrontendBackendOperations.Operation
    ) async throws -> RustFrontendBackendReply {
        if case .authorize = request, authorize == nil { throw RustFrontendBackendFailure.missingOAuthConfiguration }
        // Read the token while the current session still works. A missing or logged-out gh then costs nothing.
        var token: Result<String, any Error>?
        if case .connectGitHubCLI = request {
            guard let gitHubCLI else { throw BackendXPCFailure.unavailable }
            do { token = .success(try await gitHubCLI.cli.token()) } catch {
                guard gitHubCLI.credentials.isSelected else { throw error }
                token = .failure(error)
            }
            try Task.checkCancellation()
        }
        sessionOperation = operation.id
        defer {
            if sessionOperation == operation.id { sessionOperation = nil }
        }
        authority = nil
        operations.retire(except: operation.id, reason: .staleGeneration)
        for handle in Array(scopes.keys) { close(handle) }
        switch request {
        case .authorize:
            let account = try await authorizeSession { code, url in
                operations.prompt(.init(code: code, verificationURL: url), for: operation)
            }
            return .authorized(account: account)
        case .signOut:
            try await connection.signOut()
            gitHubCLI?.credentials.deselect()
            return .acknowledged
        case .connectGitHubCLI:
            guard let gitHubCLI, let token else { throw BackendXPCFailure.invalidMessage }
            return .authorized(account: try await connect(gitHubCLI, token: token))
        default:
            throw BackendXPCFailure.invalidMessage
        }
    }
}
