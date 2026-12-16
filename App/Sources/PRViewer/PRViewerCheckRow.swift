import GitHubCoreModels
import SwiftUI

struct PRViewerCheckRow: View {
    let check: PRCheck
    let model: PRViewerModel
    let openBrowser: (URL) -> Void

    var body: some View {
        HStack(spacing: 4) {
            Group {
                if let url = check.url {
                    Button { openBrowser(url) } label: { label }.buttonStyle(.plain)
                } else {
                    label
                }
            }
            .help("\(check.name): \(check.conclusion ?? check.status)")
            .accessibilityLabel("\(check.name): \(check.conclusion ?? check.status)")

            if let target = check.actionsTarget(in: model.address.repository),
               let revision = model.actionsCheckRevision, revision.headOID != nil,
               let provider = model.actionsCheckProvider {
                ActionsCheckControl(
                    title: check.name, fallbackURL: check.url, target: target, revision: revision,
                    provider: provider, openURL: openBrowser,
                    checksDidChange: { model.reloadActionsChecks(for: revision) }
                )
                .id(target)
                .id(revision)
            }
        }
    }

    private var label: some View {
        let tint = PRViewerCheckCounts.tint(check)
        return HStack(spacing: 12) {
            Image(systemName: symbol(for: tint)).foregroundStyle(tint.color)
            Text(check.name).foregroundStyle(.primary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func symbol(for tint: StatusTint) -> String {
        switch tint {
        case .success: "checkmark.circle.fill"
        case .danger: "xmark.circle.fill"
        case .neutral: "minus.circle"
        case .warning: "clock"
        }
    }
}
