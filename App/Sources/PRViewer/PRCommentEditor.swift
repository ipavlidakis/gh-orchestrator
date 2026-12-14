import SwiftUI

struct PRCommentEditor: View {
    @Bindable var model: PRViewerModel
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @FocusState private var editorFocused: Bool

    var body: some View {
        if let draft = model.commentEditDraft {
            VStack(alignment: .leading, spacing: 12) {
                controls
                if let path = draft.path {
                    Text(path).font(.caption.monospaced()).foregroundStyle(.secondary)
                        .lineLimit(1).truncationMode(.middle).help(path)
                }
                TextEditor(text: $model.commentEditBody)
                    .scrollContentBackground(.hidden).padding(8)
                    .focused($editorFocused).accessibilityLabel("Comment text")
                    .disabled(model.commentEditBusy || draft.uncertainBody != nil)
                    .font(.system(size: 14))
                    .frame(height: 168)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10))
                feedback(draft)
                Text("GitHub Markdown supported.").font(.caption).foregroundStyle(.secondary)
            }
            .padding(24).frame(width: 560)
            .interactiveDismissDisabled(model.commentEditBusy)
            .defaultFocus($editorFocused, true)
        }
    }

    @ViewBuilder private var controls: some View {
        if #available(macOS 26, *), !reduceTransparency {
            GlassEffectContainer { actions.buttonStyle(.glass) }
        } else { actions.buttonStyle(.bordered) }
    }

    private var actions: some View {
        HStack {
            Button { model.dismissCommentEditor() } label: { Text("Cancel").foregroundStyle(Color(nsColor: .labelColor)) }
                .disabled(model.commentEditBusy).keyboardShortcut(.cancelAction)
            Text("Edit comment").font(.headline).frame(maxWidth: .infinity)
            if model.commentEditBusy { ProgressView().controlSize(.small) }
            Button { model.saveCommentEdit() } label: { Text("Save changes").foregroundStyle(Color(nsColor: .labelColor)) }
                .disabled(!model.canSaveCommentEdit).keyboardShortcut(.return, modifiers: .command)
        }
    }

    @ViewBuilder private func feedback(_ draft: PRCommentEditDraft) -> some View {
        if let error = draft.error {
            Label(error, systemImage: "exclamationmark.triangle").font(.callout)
                .foregroundStyle(.secondary).textSelection(.enabled)
        }
        if let current = model.currentCommentEditVersion, current != draft.original {
            Text("Current comment on GitHub").font(.caption.weight(.semibold))
            ScrollView {
                Text(current.body).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(height: 72)
            if draft.uncertainBody == nil, model.commentEditPermitted {
                Button("Use current version as editing base") { model.useCurrentCommentVersion() }
                    .disabled(model.isWriting)
            }
        }
        if !model.commentEditPermitted {
            Text("GitHub no longer reports edit permission for this comment. Your draft is still here.")
                .font(.callout).foregroundStyle(.secondary)
        }
        if draft.uncertainBody != nil || draft.needsCurrentComment || !model.commentEditPermitted {
            Button("Check current comment on GitHub") { model.checkCommentEdit() }
                .disabled(model.isWriting)
        }
    }
}
