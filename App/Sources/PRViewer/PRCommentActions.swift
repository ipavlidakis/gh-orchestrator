import AppKit
import GitHubCoreModels
import SwiftUI

struct PRCommentActions: View {
    let model: PRViewerModel
    let comment: PRComment
    private var canEdit: Bool { model.supportsCommentEditing && (comment.viewerCanUpdate == true || model.hasCommentEditDraft(comment.id)) }

    var body: some View {
        if canEdit || comment.canDelete {
            Menu {
                if canEdit {
                    Button(model.hasCommentEditDraft(comment.id) ? "Resume edit" : "Edit comment") { model.openCommentEditor(comment.id) }
                }
                if comment.canDelete {
                    Button("Delete comment", role: .destructive) { model.requestCommentDeletion(comment.id) }
                }
            } label: { Image(systemName: "ellipsis").frame(width: 28, height: 28) }
                .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                .disabled(model.isWriting)
                .accessibilityLabel("Actions for comment by \(comment.author?.login ?? "you")")
                .help("Comment actions")
        }
    }
}

@MainActor
final class PRCommentContextMenu: NSObject {
    private let model: PRViewerModel
    private let id: String

    init(model: PRViewerModel, id: String) {
        self.model = model
        self.id = id
    }

    func show(at point: NSPoint, in view: NSView) {
        guard !model.isWriting else { return }
        let menu = NSMenu()
        if model.canOpenCommentEditor(id) {
            menu.addItem(item(model.hasCommentEditDraft(id) ? "Resume edit" : "Edit comment", action: #selector(edit)))
        }
        if model.canDeleteComment(id) {
            menu.addItem(item("Delete comment", action: #selector(delete)))
        }
        guard !menu.items.isEmpty else { return }
        _ = withExtendedLifetime(self) { menu.popUp(positioning: nil, at: point, in: view) }
    }

    private func item(_ title: String, action: Selector) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
        item.target = self
        return item
    }

    @objc private func edit() { model.openCommentEditor(id) }
    @objc private func delete() { model.requestCommentDeletion(id) }
}
