import GitHubCoreModels
import SwiftUI

struct PRLifecycleControls: View {
    @Bindable var model: PRViewerModel

    var body: some View {
        let actions = model.lifecycleActions
        let unconfirmed = model.lifecycleConfirmation?.isUnconfirmed == true
        if !actions.isEmpty || unconfirmed {
            Menu {
                if unconfirmed {
                    Button("Check lifecycle action") { model.lifecycleConfirmationPresented = true }
                } else {
                    ForEach(actions, id: \.self) { action in
                        Button(action.title, systemImage: action.symbol, role: action == .close ? .destructive : nil) {
                            model.beginLifecycle(action)
                        }
                    }
                }
            } label: {
                Image(systemName: "ellipsis.circle").frame(width: 28, height: 28)
            }
            .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().focusEffectDisabled()
            .accessibilityLabel("Pull request actions")
            .help("Pull request actions")
            .disabled(model.isWriting || model.loading.contains("Summary"))
        }
    }
}

struct PRLifecycleConfirmationView: View {
    @Bindable var model: PRViewerModel
    let openBrowser: (URL) -> Void

    var body: some View {
        if let confirmation = model.lifecycleConfirmation {
            VStack(alignment: .leading, spacing: 12) {
                Label(confirmation.action.title, systemImage: confirmation.action.symbol).font(.headline)
                Text("\(model.address.repository.fullName) #\(model.address.number)").foregroundStyle(.secondary)
                Text(confirmation.action.detail)
                if let error = confirmation.error {
                    Label(error, systemImage: "exclamationmark.triangle")
                        .foregroundStyle(.secondary).textSelection(.enabled)
                } else if !model.lifecycleBusy, !model.canConfirmLifecycle {
                    Text("The pull request is refreshing or its state has changed. Check its current status before continuing.")
                        .foregroundStyle(.secondary)
                }
                HStack {
                    if confirmation.isUnconfirmed {
                        Button("Open in Browser") { openBrowser(model.address.url) }
                    }
                    Spacer()
                    if model.lifecycleBusy { ProgressView().controlSize(.small) }
                    Button(confirmation.isUnconfirmed ? "Done" : "Cancel") { model.lifecycleConfirmationPresented = false }
                        .keyboardShortcut(.cancelAction).disabled(model.lifecycleBusy)
                    if confirmation.isUnconfirmed {
                        Button("Check GitHub") { model.checkLifecycleConfirmation() }
                            .disabled(model.isWriting)
                    } else {
                        Button(confirmation.action.title, role: confirmation.action == .close ? .destructive : nil) {
                            model.confirmLifecycle()
                        }
                        .disabled(!model.canConfirmLifecycle)
                    }
                }
                .buttonStyle(.bordered)
            }
            .padding(24).frame(width: 440)
            .interactiveDismissDisabled(model.lifecycleBusy)
        }
    }
}

private extension PRLifecycleAction {
    var title: String {
        switch self {
        case .readyForReview: "Ready for review"
        case .convertToDraft: "Convert to draft"
        case .close: "Close pull request"
        case .reopen: "Reopen pull request"
        case .archive: "Archive pull request"
        case .unarchive: "Unarchive pull request"
        case .lock: "Lock conversation"
        case .unlock: "Unlock conversation"
        }
    }

    var symbol: String {
        switch self {
        case .readyForReview: "checkmark.bubble"
        case .convertToDraft: "pencil"
        case .close: "xmark.circle"
        case .reopen: "arrow.counterclockwise"
        case .archive, .unarchive: "archivebox"
        case .lock: "lock"
        case .unlock: "lock.open"
        }
    }

    var detail: String {
        switch self {
        case .readyForReview: "GitHub will request reviews from code owners."
        case .convertToDraft: "This pull request must be marked ready again before it can merge."
        case .close: "This closes the pull request without merging it."
        case .reopen: "This reopens the pull request on GitHub."
        case .archive: "This closes the pull request and marks it as archived."
        case .unarchive: "This removes the archived mark. The pull request stays closed."
        case .lock: "Only people with write access can comment."
        case .unlock: "Everyone with access can comment again."
        }
    }
}
