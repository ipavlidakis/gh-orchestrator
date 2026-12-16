import GitHubCoreModels
import SwiftUI

struct PRReviewComposer: View {
    let model: PRViewerModel
    let openBrowser: (URL) -> Void
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @FocusState private var editorFocused: Bool

    private var frozen: Bool { model.reviewBusy || model.reviewDraft.uncertain != nil }

    var body: some View {
        @Bindable var draft = model.reviewDraft
        VStack(alignment: .leading, spacing: 12) {
            controls
            if let revision = draft.revision {
                Text("Base \(revision.baseRefOid.prefix(8)) · Head \(revision.headRefOid.prefix(8))")
                    .font(.caption.monospaced()).foregroundStyle(.secondary)
                    .help("Base \(revision.baseRefOid) · Head \(revision.headRefOid)")
            }
            Picker("Review outcome", selection: $draft.event) {
                ForEach(PRReviewEvent.allCases, id: \.self) { event in
                    Text(event.title).tag(event)
                        .disabled(model.summary?.reviewRestriction(for: event) != nil)
                }
            }
            .pickerStyle(.segmented)
            .disabled(frozen)

            ZStack(alignment: .topLeading) {
                if draft.body.isEmpty {
                    Text("Review summary…").foregroundStyle(.secondary)
                        .padding(.leading, 14).padding(.top, 12).allowsHitTesting(false)
                }
                TextEditor(text: $draft.body)
                    .scrollContentBackground(.hidden).padding(8)
                    .focused($editorFocused).accessibilityLabel("Review summary")
                    .disabled(frozen)
            }
            .font(.system(size: 14))
            .frame(height: 168)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10))

            if !draft.annotations.isEmpty { annotations }
            feedback
            Text(draft.event == .requestChanges ? "Request changes requires a summary. GitHub Markdown supported." : "GitHub Markdown supported.")
                .font(.caption).foregroundStyle(.secondary)
        }
        .padding(24).frame(width: 560)
        .interactiveDismissDisabled(model.reviewBusy)
        .defaultFocus($editorFocused, true)
    }

    @ViewBuilder private var controls: some View {
        if #available(macOS 26, *), !reduceTransparency {
            GlassEffectContainer { actions.buttonStyle(.glass) }
        } else { actions.buttonStyle(.bordered) }
    }

    private var actions: some View {
        HStack {
            Button("Cancel") { model.reviewDraft.isPresented = false }
                .disabled(model.reviewBusy)
                .keyboardShortcut(.cancelAction)
            Text("Review pull request").font(.headline).frame(maxWidth: .infinity)
            if model.reviewBusy { ProgressView().controlSize(.small) }
            Button("Submit review") { model.submitReview() }
                .disabled(!model.canSubmitReview)
                .keyboardShortcut(.return, modifiers: .command)
        }
    }

    private var annotations: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(model.reviewDraft.annotations, id: \.selection) { annotation in
                    let selection = annotation.selection
                    HStack(alignment: .top, spacing: 12) {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(lineContext(selection)).font(.caption.monospaced())
                                .lineLimit(1).truncationMode(.middle).help(lineContext(selection))
                            TextField("Line comment", text: Binding(
                                get: { model.reviewDraft.annotations.first { $0.selection == selection }?.body ?? "" },
                                set: { model.reviewDraft.setAnnotation(selection, body: $0) }
                            ), axis: .vertical)
                            .lineLimit(1...4).disabled(frozen)
                        }
                        Button("Remove line comment", systemImage: "xmark.circle") {
                            model.reviewDraft.annotations.removeAll { $0.selection == selection }
                        }
                        .labelStyle(.iconOnly)
                        .help("Remove line comment on \(lineContext(selection))")
                        .accessibilityLabel("Remove line comment on \(lineContext(selection))")
                        .disabled(frozen)
                    }
                }
            }
        }
        .frame(maxHeight: 160)
    }

    @ViewBuilder private var feedback: some View {
        let draft = model.reviewDraft
        if let error = draft.error {
            Label(error, systemImage: "exclamationmark.triangle").font(.caption).textSelection(.enabled)
        }
        if draft.uncertain != nil {
            HStack {
                Button("Check for posted review") { model.checkReviewConfirmation() }
                    .disabled(model.reviewBusy)
                Button("Open in Browser") { openBrowser(model.address.url) }
            }
        } else if model.reviewRevisionChanged {
            Label(draft.annotations.isEmpty ? "The pull request revision changed. Review the current changes before submitting."
                  : "The pull request revision changed. Remove annotations and reselect lines on the current diff.",
                  systemImage: "exclamationmark.triangle").font(.caption)
            if draft.annotations.isEmpty {
                Button("Use current revision") { model.useDisplayedReviewRevision() }
                    .disabled(model.loading.contains("Summary"))
            }
        } else if draft.requiresRefresh {
            Button("Refresh review revision") { model.refreshReviewRevision() }
                .disabled(model.reviewBusy)
        }
        if draft.uncertain == nil, let restriction = model.summary?.reviewRestriction(for: draft.event) {
            Text(restriction.localizedDescription).font(.caption).foregroundStyle(.secondary)
        }
    }

    private func lineContext(_ selection: PRDiffLineSelection) -> String {
        let start = selection.startSide == .left ? "Old" : "New"
        if !selection.isRange { return "\(selection.path) · \(start) line \(selection.start)" }
        let end = selection.endSide == .left ? "Old" : "New"
        return "\(selection.path) · \(start) \(selection.start)–\(end) \(selection.end)"
    }
}

private extension PRReviewEvent {
    var title: String {
        switch self {
        case .comment: "Comment"
        case .approve: "Approve"
        case .requestChanges: "Request changes"
        }
    }
}
