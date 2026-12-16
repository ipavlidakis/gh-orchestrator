import GitHubCoreModels
import SwiftUI

struct ActionsCheckControl<Revision: Sendable>: View {
    let title: String
    let fallbackURL: URL?
    let target: ActionsCheckTarget
    let revision: Revision
    let provider: any ActionsCheckProviding<Revision>
    let openURL: (URL) -> Void
    let checksDidChange: () -> Void
    @State private var showsDetails = false

    var body: some View {
        let label = "Actions details for \(title)"
        Button(label, systemImage: symbol) { showsDetails = true }
            .labelStyle(.iconOnly)
            .foregroundStyle(.secondary)
            .buttonStyle(.borderless)
            .frame(width: 28, height: 28)
            .help(label)
            .popover(isPresented: $showsDetails) {
                ActionsCheckPanel(
                    title: title, fallbackURL: fallbackURL,
                    model: ActionsCheckPanelModel(provider: provider, revision: revision, target: target),
                    openURL: openURL, checksDidChange: checksDidChange
                )
            }
    }

    private var symbol: String {
        switch target {
        case .job: "doc.text"
        case .run: "info.circle"
        }
    }
}
