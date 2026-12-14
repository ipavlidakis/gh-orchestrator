import Foundation
import GitHubCore
import Synchronization

final class BackendXPCDiagnosticRecorder: GitHubRequestMetricsRecording {
    private struct Binding {
        weak var state: BackendXPCState?
    }

    private let binding = Mutex(Binding())

    func bind(_ state: BackendXPCState) {
        binding.withLock { $0.state = state }
    }

    func record(_ request: GitHubRequestRecord) async {
        guard !Task.isCancelled, request.isAuthenticated, request.isFromCurrentSession,
              let credential = BackendXPCSessionContext.current,
              let generation = BackendXPCSessionContext.requestGeneration,
              let state = binding.withLock({ $0.state }) else { return }
        if request.statusCode == 401 {
            await state.reject(credential)
            return
        }
        try? await state.publish(BackendXPCDiagnostic(request), credential: credential, generation: generation)
    }
}
