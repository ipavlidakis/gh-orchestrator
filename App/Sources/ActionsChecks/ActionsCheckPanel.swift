import GitHubCoreModels
import SwiftUI

struct ActionsCheckPanel: View {
    let title: String
    let fallbackURL: URL?
    @State var model: ActionsCheckPanelModel
    let openURL: (URL) -> Void
    let checksDidChange: () -> Void
    @State private var logRequestID: UUID?
    @State private var showsRetryConfirmation = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(title).font(.system(size: 13, weight: .semibold)).accessibilityAddTraits(.isHeader)
            if let details = model.details {
                metadata(details)
                if details.isFailedRun { retryControls(details) }
                if details.jobID != nil { logControls(details) }
            } else if let message = model.detailError {
                Text(message).font(.caption).foregroundStyle(.secondary)
            } else {
                ProgressView("Loading Actions details").controlSize(.small).font(.caption)
            }
            if let url = fallbackURL ?? model.details?.jobURL ?? model.details?.runURL,
               url.scheme == "https" {
                Button { openURL(url) } label: {
                    Label("Open on GitHub", systemImage: "arrow.up.right.square")
                        .font(.caption)
                        .foregroundStyle(Color(nsColor: .linkColor))
                }
                .buttonStyle(.plain)
            }
        }
        .padding(16)
        .frame(width: 360, alignment: .leading)
        .task { await model.loadDetails() }
        .task(id: logRequestID) { if logRequestID != nil { await model.loadLog() } }
        .onDisappear { model.discardLog() }
        .confirmationDialog("Retry failed jobs?", isPresented: $showsRetryConfirmation, titleVisibility: .visible) {
            Button("Retry failed jobs") {
                Task {
                    if await model.retryFailedJobs() { checksDidChange() }
                }
            }
        } message: {
            Text("GitHub will start a new attempt for the failed jobs and their dependent jobs.")
        }
    }

    private func metadata(_ details: ActionsCheckDetails) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Workflow attempt \(details.runAttempt) · \(status(details.runStatus, details.runConclusion))")
            if let jobStatus = details.jobStatus {
                let attempt = details.jobAttempt.map { "Job attempt \($0)" } ?? "Job"
                Text("\(attempt) · \(status(jobStatus, details.jobConclusion))")
            }
        }
        .font(.caption)
        .foregroundStyle(.secondary)
    }

    private func status(_ status: String, _ conclusion: String?) -> String {
        ActionsStatusText.make(status: status, conclusion: conclusion, durationText: nil)
    }

    @ViewBuilder private func retryControls(_ details: ActionsCheckDetails) -> some View {
        if details.retryLimitReached {
            Text("This workflow reached GitHub’s retry limit.").font(.caption).foregroundStyle(.secondary)
        } else if details.viewerCanRetry {
            switch model.retryState {
            case .idle:
                Button("Retry failed jobs") { showsRetryConfirmation = true }
            case .requesting:
                ProgressView("Requesting retry").controlSize(.small).font(.caption)
            case .requested:
                Text("Retry requested").font(.caption).foregroundStyle(.secondary)
            case .failed(let message):
                Text(message).font(.caption).foregroundStyle(.secondary)
            }
        } else {
            Text("Retrying failed jobs requires repository write access.").font(.caption).foregroundStyle(.secondary)
        }
    }

    @ViewBuilder private func logControls(_ details: ActionsCheckDetails) -> some View {
        if let log = model.log {
            if let truncation = log.truncation {
                Text(truncation == .beginning
                    ? "Showing the start of the log. Open it on GitHub for the rest."
                    : "Showing the last 400 lines. Open the full log on GitHub.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            ScrollView([.vertical, .horizontal]) {
                Text(verbatim: log.text)
                    .font(.system(.caption, design: .monospaced))
                    .textSelection(.enabled)
                    .padding(8)
            }
            .frame(height: 200)
            .background(.quaternary.opacity(0.35), in: .rect(cornerRadius: 8))
        } else if model.isLoadingLog {
            HStack {
                ProgressView("Loading job log").controlSize(.small).font(.caption)
                Spacer()
                Button("Cancel") {
                    logRequestID = nil
                    model.discardLog()
                }
            }
        } else if details.canReadJobLog {
            if let message = model.logError {
                Text(message).font(.caption).foregroundStyle(.secondary)
            }
            Button(model.logError == nil ? "Load job log" : "Load log again") {
                logRequestID = UUID()
            }
        } else {
            Text("The log is available after the job finishes.").font(.caption).foregroundStyle(.secondary)
        }
    }

}
