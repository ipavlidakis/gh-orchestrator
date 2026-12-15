import AppKit
import GHOrchestratorCore
import SwiftUI
import Vision
import XCTest
@testable import GHOrchestrator

@MainActor
final class DashboardRenderingTests: XCTestCase {
    func testServiceRecoveryShowsLocalProgressGuidanceAndTheLatestRows() async throws {
        let waiting = try await renderDashboard(
            conclusion: "success", scheme: .light, serviceConnection: .connecting
        )
        let waitingText = try renderedText(waiting)
        XCTAssertTrue(waitingText.contains("connecting to the github service"), waitingText)
        XCTAssertFalse(waitingText.contains("improve dashboard readability"), waitingText)

        let recovering = try await renderDashboard(
            conclusion: "success", scheme: .light, serviceConnection: .reconnecting
        )
        let recoveringText = try renderedText(recovering)
        XCTAssertTrue(recoveringText.contains("reconnecting to the github service"), recoveringText)
        XCTAssertTrue(recoveringText.contains("quit and reopen"), recoveringText)
        XCTAssertTrue(recoveringText.contains("improve dashboard readability"), recoveringText)
        XCTAssertTrue(recoveringText.contains("updated 1 h ago") || recoveringText.contains("updated 1h ago"), recoveringText)
        XCTAssertFalse(recoveringText.contains("after github allows requests"), recoveringText)

        let failed = try await renderDashboard(
            conclusion: "success", scheme: .light, serviceConnection: .connecting,
            failure: BackendXPCFailure.unavailable.localizedDescription
        )
        let failedText = try renderedText(failed)
        XCTAssertTrue(failedText.contains("refresh failed"), failedText)
        XCTAssertTrue(failedText.contains("could not complete this request"), failedText)
        XCTAssertFalse(failedText.contains("connecting to the github service"), failedText)
    }

    private func renderedText(_ bitmap: NSBitmapImageRep) throws -> String {
        let request = VNRecognizeTextRequest()
        try VNImageRequestHandler(cgImage: XCTUnwrap(bitmap.cgImage), options: [:]).perform([request])
        return (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: " ").lowercased()
    }

    func testConflictBadgesAndReadySummaryInBothAppearances() async throws {
        for scheme in [ColorScheme.light, .dark] {
            for (state, label) in [(MergeableState.conflicting, "Conflicts"), (.mergeable, "No conflicts"), (.unknown, "Checking conflicts")] {
                let bitmap = try await renderDashboard(conclusion: "success", scheme: scheme, mergeable: state)
                let request = VNRecognizeTextRequest()
                try VNImageRequestHandler(cgImage: XCTUnwrap(bitmap.cgImage), options: [:]).perform([request])
                let text = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: "\n")
                XCTAssertTrue(text.contains(label), "Missing \(label) badge in \(scheme): \(text)")
                let ready = text.contains("1 ready")
                XCTAssertEqual(ready, state == .mergeable, "Conflicting or unknown PRs cannot count as ready")
            }
        }
    }

    func testUnavailableVerdictHasItsOwnLabelAndIsNeverReady() async throws {
        for scheme in [ColorScheme.light, .dark] {
            let bitmap = try await renderDashboard(conclusion: "success", scheme: scheme, verdict: .unavailable)
            let request = VNRecognizeTextRequest()
            try VNImageRequestHandler(cgImage: XCTUnwrap(bitmap.cgImage), options: [:]).perform([request])
            let text = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: "\n")
            XCTAssertTrue(text.contains("Checks unavailable"), text)
            XCTAssertFalse(text.contains("No checks"), text)
            XCTAssertFalse(text.contains("1 ready"), text)
        }
    }

    func testSkippedJobRendersWithoutFailureColorInBothAppearances() async throws {
        for scheme in [ColorScheme.light, .dark] {
            let skipped = try await renderDashboard(conclusion: "skipped", scheme: scheme)
            let failed = try await renderDashboard(conclusion: "failure", scheme: scheme)
            XCTAssertEqual(redPixelCount(in: skipped), 0, "Skipped jobs must be neutral in \(scheme) mode")
            XCTAssertGreaterThan(redPixelCount(in: failed), 10, "Failed jobs must retain their failure icon")
            XCTAssertTrue(lastRenderedAccessibilityLabels.contains("Sort"), "The sorting control must be present in \(scheme) mode")
        }
    }

    private var lastRenderedAccessibilityLabels: Set<String> = []

    private func collectAccessibilityLabels(from element: Any, into labels: inout Set<String>, depth: Int = 0) {
        guard depth < 40 else { return }
        if let object = element as? NSAccessibilityProtocol {
            if let label = object.accessibilityLabel(), !label.isEmpty { labels.insert(label) }
            for child in (object.accessibilityChildren() ?? []) {
                collectAccessibilityLabels(from: child, into: &labels, depth: depth + 1)
            }
        }
    }

    private func renderDashboard(
        conclusion: String,
        scheme: ColorScheme,
        mergeable: MergeableState = .mergeable,
        verdict: CheckRollupState = .passing,
        serviceConnection: DashboardRefreshScheduler.ServiceConnection? = nil,
        failure: String? = nil
    ) async throws -> NSBitmapImageRep {
        let storageURL = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let store = SettingsStore(storageURL: storageURL)
        defer { try? FileManager.default.removeItem(at: storageURL) }
        let repository = ObservedRepository(owner: "example", name: "repo")
        store.settings.observedRepositories = [repository]
        let driver = DashboardUpdateFixture()
        let model = MenuBarDashboardModel(
            settingsStore: store, refreshScheduler: driver, authenticationState: .authenticated(username: "example")
        )
        let url = URL(string: "https://github.com/example/repo/pull/1")!
        let pullRequest = PullRequestItem(
            repository: repository,
            number: 1,
            title: "Improve dashboard readability",
            url: url,
            isDraft: false,
            updatedAt: .now,
            reviewStatus: .approved,
            mergeable: mergeable,
            unresolvedReviewThreadCount: 0,
            checkRollupState: verdict,
            workflowRuns: [WorkflowRunItem(
                id: 1,
                name: "CI",
                status: "completed",
                jobs: [ActionJobItem(id: 1, name: "CI / Optional job", status: "completed", conclusion: conclusion, detailsURL: url)]
            )]
        )
        model.state = .loaded([RepositorySection(repository: repository, pullRequests: [pullRequest])])
        if let serviceConnection {
            model.lastRefreshedAt = Date().addingTimeInterval(-3_600)
            driver.onUpdate?(.serviceConnection(serviceConnection))
        }
        if let failure {
            driver.onUpdate?(.failed(failure))
        }
        if verdict != .unavailable {
            model.expandedChecksPullRequestIDs = [pullRequest.id]
        }
        let updates = SoftwareUpdateModel(store: store, checker: StubSoftwareUpdateChecker(), installer: DMGSoftwareUpdateInstaller())
        let view = MenuBarPlaceholderView(
            model: model,
            softwareUpdateModel: updates,
            openSettingsAction: {},
            openURLAction: { _ in },
            onMenuVisibilityChange: { _ in }
        )
        .frame(width: 440, height: 620, alignment: .topLeading)
        .environment(\.colorScheme, scheme)
        .background(Color(nsColor: .windowBackgroundColor))

        let hostingView = NSHostingView(rootView: view)
        let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 440, height: 620), styleMask: .borderless, backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: scheme == .light ? .aqua : .darkAqua)
        window.contentView = hostingView
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        defer { window.orderOut(nil) }
        try await Task.sleep(for: .milliseconds(100))
        hostingView.layoutSubtreeIfNeeded()
        window.display()
        let bitmap = try XCTUnwrap(hostingView.bitmapImageRepForCachingDisplay(in: hostingView.bounds))
        hostingView.cacheDisplay(in: hostingView.bounds, to: bitmap)
        var labels: Set<String> = []
        for _ in 0..<100 {
            labels = []
            collectAccessibilityLabels(from: hostingView, into: &labels)
            if labels.contains("Sort") { break }
            try await Task.sleep(for: .milliseconds(10))
        }
        lastRenderedAccessibilityLabels = labels
        if conclusion == "skipped" || mergeable == .conflicting || verdict == .unavailable {
            let directory = ProcessInfo.processInfo.environment["AGENT_SCREENSHOTS_DIR"].map { URL(fileURLWithPath: $0) }
                ?? FileManager.default.temporaryDirectory
            let scenario = verdict == .unavailable ? "unavailable" : mergeable.rawValue.lowercased()
            let outputURL = directory.appendingPathComponent("gh-orchestrator-dashboard-\(scenario)-\(scheme).png")
            try XCTUnwrap(bitmap.representation(using: .png, properties: [:])).write(to: outputURL)
            print("Dashboard visual evidence: \(outputURL.path)")
        }
        return bitmap
    }

    private func redPixelCount(in bitmap: NSBitmapImageRep) -> Int {
        var count = 0
        for y in 0..<bitmap.pixelsHigh {
            for x in 0..<bitmap.pixelsWide {
                guard let color = bitmap.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB) else { continue }
                if color.redComponent > 0.7 && color.greenComponent < 0.55 && color.blueComponent < 0.55 {
                    count += 1
                }
            }
        }
        return count
    }
}
