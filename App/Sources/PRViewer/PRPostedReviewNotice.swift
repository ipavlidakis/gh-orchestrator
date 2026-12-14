import SwiftUI

struct PRPostedReviewNotice: View {
    let review: PRReviewDraft.PostedReview
    let openBrowser: (URL) -> Void
    let dismiss: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Label("Review posted for \(review.revision.headRefOid.prefix(8)). The pull request revision has changed.",
                  systemImage: "exclamationmark.triangle")
            Spacer()
            if let url = review.url { Button("View review") { openBrowser(url) } }
            Button("Dismiss", systemImage: "xmark", action: dismiss)
                .labelStyle(.iconOnly)
                .accessibilityLabel("Dismiss review notice")
                .help("Dismiss review notice")
        }
        .font(.caption).padding(8)
    }
}
