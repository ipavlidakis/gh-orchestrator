import Foundation
import GHOrchestratorCore
import Observation
import enum GitHubCore.DashboardDetailError
import struct GitHubCore.DashboardRevisionReference

@MainActor
@Observable
final class MenuBarDashboardModel {
    enum State: Equatable {
        case idle
        case loading
        case notConfigured
        case signedOut
        case authorizing
        case empty
        case authFailure(String)
        case commandFailure(String)
        case loaded([RepositorySection])
    }

    let settingsStore: SettingsStore

    private let dataSource: any DashboardDataSource
    private let sleeper: any DashboardSleepProviding

    @ObservationIgnored
    private var refreshTask: Task<Void, Never>?

    @ObservationIgnored
    private var pollingTask: Task<Void, Never>?

    @ObservationIgnored
    private var refreshGeneration = 0

    @ObservationIgnored
    private var retryTasksByJobID: [Int: Task<Void, Never>] = [:]

    @ObservationIgnored
    private var stateBeforeLoading: State = .idle

    @ObservationIgnored
    private var detailTask: Task<Void, Never>?
    @ObservationIgnored
    private var detailGeneration = 0

    private var revisions: [String: DashboardRevisionReference] = [:]
    private var detailSelection: DetailSelection?
    private var checksDetail = DashboardDetailState<DashboardChecks>.unloaded
    private var commentsDetail = DashboardDetailState<DashboardComments>.unloaded
    private var loadedScope: PullRequestScope?

    private struct DetailSelection: Equatable {
        enum Kind { case checks, comments }

        let id: String
        let kind: Kind
        let revision: DashboardRevisionReference
        let verdict: CheckRollupState
    }

    var state: State = .idle
    var authenticationState: GitHubAuthenticationState
    var isMenuVisible = false
    var pullRequestScope: PullRequestScope {
        get { settingsStore.settings.dashboardPullRequestScope }
        set { settingsStore.settings.dashboardPullRequestScope = newValue }
    }
    var focusedRepositoryID: String? {
        get { settingsStore.settings.dashboardFocusedRepositoryID }
        set { settingsStore.settings.dashboardFocusedRepositoryID = newValue }
    }
    var collapsedRepositoryIDs = Set<String>()
    var expandedChecksPullRequestIDs = Set<String>()
    var expandedCommentPullRequestIDs = Set<String>()
    var retryingJobIDs = Set<Int>()
    var retryErrorMessagesByJobID: [Int: String] = [:]
    var refreshWarningMessage: String?
    private(set) var accessWarningMessage: String?
    var lastRefreshedAt: Date?

    var isRefreshing: Bool {
        if case .loading = state {
            return true
        }

        return false
    }

    var contentState: State {
        if let loadedScope, loadedScope != pullRequestScope { return .idle }
        let visibleState = isRefreshing ? stateBeforeLoading : state
        guard case .loaded(let sections) = visibleState else { return visibleState }
        let filtered = sections.filter {
            focusedRepositoryID == nil || $0.repository.normalizedLookupKey == focusedRepositoryID
        }
        guard !filtered.isEmpty else { return .empty }
        return .loaded(RepositorySectionAggregationService().makeSections(
            observedRepositories: filtered.map(\.repository),
            pullRequests: filtered.flatMap(\.pullRequests),
            sortOrder: settingsStore.settings.pullRequestSortOrder,
            repositorySortOrder: settingsStore.settings.repositorySortOrder
        ))
    }

    var availableRepositories: [ObservedRepository] {
        let visibleState = isRefreshing ? stateBeforeLoading : state
        var repositories = settingsStore.settings.observedRepositories
        if case .loaded(let sections) = visibleState {
            repositories += sections.map(\.repository)
        }
        if let focusedRepositoryID, let repository = ObservedRepository(rawValue: focusedRepositoryID) {
            repositories.append(repository)
        }
        var seen = Set<String>()
        return repositories.filter { seen.insert($0.normalizedLookupKey).inserted }
            .sorted { $0.fullName.localizedStandardCompare($1.fullName) == .orderedAscending }
    }

    /// Pull requests that need the user's attention: failing checks or requested changes.
    var attentionCount: Int {
        guard case .loaded(let sections) = contentState else { return 0 }
        return sections.flatMap(\.pullRequests).filter {
            $0.checkRollupState == .failing || $0.reviewStatus == .changesRequested
        }.count
    }

    var areDashboardFiltersDisabled: Bool {
        if case .commandFailure = state { return false }
        return refreshWarningMessage != nil
    }

    init(
        settingsStore: SettingsStore = SettingsStore(),
        dataSource: any DashboardDataSource,
        sleeper: any DashboardSleepProviding = TaskSleepProvider(),
        authenticationState: GitHubAuthenticationState = .signedOut
    ) {
        self.settingsStore = settingsStore
        self.dataSource = dataSource
        self.sleeper = sleeper
        self.authenticationState = authenticationState

        self.settingsStore.onSettingsChange = { [weak self] oldSettings, newSettings in
            Task { @MainActor in
                guard let self else {
                    return
                }

                let repositoriesChanged = oldSettings.observedRepositories != newSettings.observedRepositories
                let pollingIntervalChanged = oldSettings.pollingIntervalSeconds != newSettings.pollingIntervalSeconds
                let categoryChanged = oldSettings.dashboardPullRequestScope != newSettings.dashboardPullRequestScope
                let searchLimitChanged = oldSettings.graphQLSearchResultLimit != newSettings.graphQLSearchResultLimit
                let detailLimitsChanged = oldSettings.graphQLCheckContextLimit != newSettings.graphQLCheckContextLimit
                    || oldSettings.graphQLReviewThreadLimit != newSettings.graphQLReviewThreadLimit
                    || oldSettings.graphQLReviewThreadCommentLimit != newSettings.graphQLReviewThreadCommentLimit
                if let focused = self.focusedRepositoryID,
                   oldSettings.observedRepositories.contains(where: { $0.normalizedLookupKey == focused }),
                   !newSettings.observedRepositories.contains(where: { $0.normalizedLookupKey == focused }) {
                    self.focusedRepositoryID = nil
                }
                if categoryChanged {
                    self.clearDashboard()
                } else if oldSettings.dashboardFocusedRepositoryID != newSettings.dashboardFocusedRepositoryID {
                    self.reconcileDetailVisibility()
                }
                if detailLimitsChanged, self.detailSelection != nil {
                    self.cancelDetail()
                    self.loadExpandedDetail()
                }
                if repositoriesChanged || pollingIntervalChanged || categoryChanged || searchLimitChanged {
                    self.refresh()
                    self.restartPolling()
                }
            }
        }
        refresh()
        restartPolling()
    }

    deinit {
        refreshTask?.cancel()
        pollingTask?.cancel()
        detailTask?.cancel()
        retryTasksByJobID.values.forEach { $0.cancel() }
    }

    func setMenuVisible(_ isVisible: Bool) {
        guard self.isMenuVisible != isVisible else {
            return
        }

        self.isMenuVisible = isVisible
        if isVisible {
            loadExpandedDetail()
        } else {
            cancelDetail()
        }
    }

    func setAuthenticationState(_ authenticationState: GitHubAuthenticationState) {
        guard self.authenticationState != authenticationState else {
            return
        }

        self.authenticationState = authenticationState
        clearDashboard()
        lastRefreshedAt = nil
        refresh()
    }

    func setPullRequestScope(_ pullRequestScope: PullRequestScope) {
        guard self.pullRequestScope != pullRequestScope else {
            return
        }

        self.pullRequestScope = pullRequestScope
    }

    func setFocusedRepositoryID(_ repositoryID: String?) {
        let normalizedRepositoryID = normalizedRepositoryID(repositoryID)
        let nextRepositoryID = normalizedRepositoryID.flatMap { repositoryID in
            availableRepositories.contains {
                $0.normalizedLookupKey == repositoryID
            } ? repositoryID : nil
        }

        guard focusedRepositoryID != nextRepositoryID else {
            return
        }

        focusedRepositoryID = nextRepositoryID
        if let nextRepositoryID {
            collapsedRepositoryIDs.remove(nextRepositoryID)
        }
        reconcileDetailVisibility()
    }

    func toggleRepositoryCollapsed(repositoryID: String) {
        let repositoryID = repositoryID.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !repositoryID.isEmpty else {
            return
        }

        if collapsedRepositoryIDs.contains(repositoryID) {
            collapsedRepositoryIDs.remove(repositoryID)
        } else {
            collapsedRepositoryIDs.insert(repositoryID)
        }
        reconcileDetailVisibility()
    }

    func refresh() {
        let settings = settingsStore.settings
        let filter = DashboardFilter(
            pullRequestScope: pullRequestScope,
            focusedRepositoryID: focusedRepositoryID
        )

        refreshTask?.cancel()
        refreshGeneration += 1
        let generation = refreshGeneration

        switch authenticationState {
        case .notConfigured:
            refreshWarningMessage = nil
            state = .notConfigured
            return
        case .signedOut:
            refreshWarningMessage = nil
            state = .signedOut
            return
        case .authorizing:
            refreshWarningMessage = nil
            state = .authorizing
            return
        case .authFailure(let message):
            refreshWarningMessage = nil
            state = .authFailure(message)
            return
        case .authenticated:
            break
        }

        if case .loading = state {
            // Keep the previous stable state snapshot for restoration on cancellation.
        } else {
            stateBeforeLoading = state
        }
        state = .loading

        refreshTask = Task { [dataSource] in
            do {
                let result = try await dataSource.loadDashboard(
                    for: settings,
                    filter: filter
                )
                guard !Task.isCancelled else {
                    return
                }

                await MainActor.run {
                    guard generation == self.refreshGeneration, self.isCurrentListing(settings, scope: filter.pullRequestScope) else {
                        return
                    }

                    self.applyLoadedSections(result, scope: filter.pullRequestScope)
                }
            } catch is CancellationError {
                guard !Task.isCancelled, generation == self.refreshGeneration else { return }
                self.state = self.stateBeforeLoading
            } catch {
                guard !Task.isCancelled else {
                    return
                }

                await MainActor.run {
                    guard generation == self.refreshGeneration, self.isCurrentListing(settings, scope: filter.pullRequestScope) else {
                        return
                    }

                    self.applyRefreshFailure(error.localizedDescription)
                }
            }
        }
    }

    func toggleChecksExpansion(for pullRequestID: String) {
        if expandedChecksPullRequestIDs.contains(pullRequestID) {
            expandedChecksPullRequestIDs.remove(pullRequestID)
        } else {
            expandedChecksPullRequestIDs = [pullRequestID]
            expandedCommentPullRequestIDs.removeAll()
        }
        loadExpandedDetail()
    }

    func toggleCommentsExpansion(for pullRequestID: String) {
        if expandedCommentPullRequestIDs.contains(pullRequestID) {
            expandedCommentPullRequestIDs.remove(pullRequestID)
        } else {
            expandedCommentPullRequestIDs = [pullRequestID]
            expandedChecksPullRequestIDs.removeAll()
        }
        loadExpandedDetail()
    }

    func usesOnDemandDetails(for pullRequestID: String) -> Bool {
        revisions[pullRequestID] != nil
    }

    var actionsCheckProvider: (any ActionsCheckProviding<DashboardRevisionReference>)? { dataSource as? any ActionsCheckProviding<DashboardRevisionReference> }

    func actionsCheckRevision(for pullRequestID: String) -> DashboardRevisionReference? {
        guard detailSelection?.id == pullRequestID, detailSelection?.kind == .checks else { return nil }
        return detailSelection?.revision
    }

    func reloadActionsChecks(for revision: DashboardRevisionReference) {
        guard detailSelection?.revision == revision, detailSelection?.kind == .checks,
              currentDetailSelection() == detailSelection else { return }
        detailTask?.cancel()
        detailTask = nil
        detailGeneration += 1
        loadExpandedDetail()
    }

    func checkDetails(for pullRequestID: String) -> DashboardDetailState<DashboardChecks> {
        detailSelection?.id == pullRequestID ? checksDetail : .unloaded
    }

    func commentDetails(for pullRequestID: String) -> DashboardDetailState<DashboardComments> {
        detailSelection?.id == pullRequestID ? commentsDetail : .unloaded
    }

    func retryExpandedDetail(for pullRequestID: String) {
        guard expandedChecksPullRequestIDs.contains(pullRequestID) || expandedCommentPullRequestIDs.contains(pullRequestID) else {
            return
        }
        loadExpandedDetail()
    }

    func retryWorkflowJob(
        repository: ObservedRepository,
        jobID: Int
    ) {
        guard retryTasksByJobID[jobID] == nil else {
            return
        }

        retryErrorMessagesByJobID[jobID] = nil
        retryingJobIDs.insert(jobID)

        let selection = detailSelection
        let run = checksDetail.value?.workflowRuns.first { run in run.jobs.contains { $0.id == jobID } }
        if selection != nil, run?.status.lowercased() != "completed" {
            retryingJobIDs.remove(jobID)
            return
        }

        let task = Task { [dataSource] in
            do {
                if let selection, let run {
                    try await dataSource.rerunDashboardWorkflowJob(
                        for: selection.revision, runID: run.id, jobID: jobID
                    )
                } else {
                    try await dataSource.rerunWorkflowJob(repository: repository, jobID: jobID)
                }

                guard !Task.isCancelled else {
                    return
                }

                await MainActor.run {
                    self.retryingJobIDs.remove(jobID)
                    self.retryTasksByJobID[jobID] = nil
                    if let selection, self.detailSelection == selection {
                        self.cancelDetail(keepSelection: true)
                    }
                    self.refresh()
                }
            } catch is CancellationError {
                guard !Task.isCancelled else { return }
                await MainActor.run {
                    self.retryingJobIDs.remove(jobID)
                    self.retryTasksByJobID[jobID] = nil
                }
            } catch {
                guard !Task.isCancelled else {
                    return
                }

                await MainActor.run {
                    self.retryingJobIDs.remove(jobID)
                    self.retryTasksByJobID[jobID] = nil
                    self.retryErrorMessagesByJobID[jobID] = error.localizedDescription
                }
            }
        }

        retryTasksByJobID[jobID] = task
    }

    func isRetryingJob(_ jobID: Int) -> Bool {
        retryingJobIDs.contains(jobID)
    }

    func retryErrorMessage(for jobID: Int) -> String? {
        retryErrorMessagesByJobID[jobID]
    }

    private func normalizedRepositoryID(_ repositoryID: String?) -> String? {
        guard let repositoryID else {
            return nil
        }

        let normalized = repositoryID.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return normalized.isEmpty ? nil : normalized
    }

    private func applyLoadedSections(_ result: DashboardRefreshResult, scope: PullRequestScope) {
        let sections = result.sections
        loadedScope = scope
        revisions = result.revisions
        lastRefreshedAt = Date()
        let visibleRepositoryIDs = Set(sections.map(\.repository.normalizedLookupKey))
        let visibleIDs = Set(
            sections.flatMap { section in
                section.pullRequests.map(\.id)
            }
        )
        let visibleJobIDs = Set(
            sections.flatMap { section in
                section.pullRequests.flatMap { pullRequest in
                    pullRequest.workflowRuns.flatMap { workflowRun in
                        workflowRun.jobs.map(\.id)
                    }
                }
            }
        )
        collapsedRepositoryIDs.formIntersection(visibleRepositoryIDs)
        expandedChecksPullRequestIDs.formIntersection(visibleIDs)
        expandedCommentPullRequestIDs.formIntersection(visibleIDs)
        if result.revisions.isEmpty {
            retryingJobIDs.formIntersection(visibleJobIDs)
            retryErrorMessagesByJobID = retryErrorMessagesByJobID.filter { visibleJobIDs.contains($0.key) }
        }

        refreshWarningMessage = nil
        accessWarningMessage = result.accessWarning
        state = sections.isEmpty ? .empty : .loaded(sections)
        if isMenuVisible || detailSelection != nil {
            loadExpandedDetail()
        }
    }

    private func isCurrentListing(_ settings: AppSettings, scope: PullRequestScope) -> Bool {
        let current = settingsStore.settings
        return pullRequestScope == scope && settings.observedRepositories == current.observedRepositories
            && settings.graphQLSearchResultLimit == current.graphQLSearchResultLimit
    }

    private func clearDashboard() {
        cancelDetail()
        revisions = [:]
        loadedScope = nil
        expandedChecksPullRequestIDs.removeAll()
        expandedCommentPullRequestIDs.removeAll()
        retryTasksByJobID.values.forEach { $0.cancel() }
        retryTasksByJobID.removeAll()
        retryingJobIDs.removeAll()
        retryErrorMessagesByJobID.removeAll()
        state = .idle
        stateBeforeLoading = .idle
        refreshWarningMessage = nil
        accessWarningMessage = nil
    }

    private func reconcileDetailVisibility() {
        guard currentDetailSelection() != detailSelection else { return }
        cancelDetail()
        if isMenuVisible {
            loadExpandedDetail()
        }
    }

    private func currentDetailSelection() -> DetailSelection? {
        guard loadedScope == pullRequestScope else { return nil }
        let kind: DetailSelection.Kind = expandedChecksPullRequestIDs.isEmpty ? .comments : .checks
        let id = (kind == .checks ? expandedChecksPullRequestIDs : expandedCommentPullRequestIDs).first
        guard let id, let revision = revisions[id] else { return nil }
        let repository = revision.address.repository.normalizedLookupKey
        guard !collapsedRepositoryIDs.contains(repository),
              focusedRepositoryID == nil || focusedRepositoryID == repository else { return nil }
        let visibleState = isRefreshing ? stateBeforeLoading : state
        guard case .loaded(let sections) = visibleState,
              let row = sections.first(where: { $0.repository.normalizedLookupKey == repository })?.pullRequests
                .first(where: { $0.id == id }) else { return nil }
        return DetailSelection(id: id, kind: kind, revision: revision, verdict: row.checkRollupState)
    }

    private func cancelDetail(keepSelection: Bool = false) {
        detailTask?.cancel()
        detailTask = nil
        detailGeneration += 1
        if !keepSelection { detailSelection = nil }
        checksDetail = .unloaded
        commentsDetail = .unloaded
    }

    private func loadExpandedDetail() {
        guard let selection = currentDetailSelection() else {
            cancelDetail()
            return
        }

        if detailSelection != selection {
            cancelDetail()
        } else if detailTask != nil {
            return
        }

        detailSelection = selection
        let settings = settingsStore.settings
        let generation = detailGeneration
        let previousChecks = checksDetail.value
        let previousComments = commentsDetail.value
        switch selection.kind {
        case .checks: checksDetail = .loading(previousChecks)
        case .comments: commentsDetail = .loading(previousComments)
        }

        detailTask = Task { [weak self, dataSource] in
            defer {
                if let self, self.detailGeneration == generation { self.detailTask = nil }
            }
            do {
                switch selection.kind {
                case .checks:
                    let value = try await dataSource.loadChecks(for: selection.revision, verdict: selection.verdict, settings: settings)
                    guard self?.canPublishDetail(selection, generation: generation, settings: settings) == true else { return }
                    self?.checksDetail = .loaded(value)
                case .comments:
                    let value = try await dataSource.loadComments(for: selection.revision, settings: settings)
                    guard self?.canPublishDetail(selection, generation: generation, settings: settings) == true else { return }
                    self?.commentsDetail = .loaded(value)
                }
            } catch {
                guard self?.canPublishDetail(selection, generation: generation, settings: settings) == true else { return }
                let shouldKeepPrevious = !(error is DashboardDetailError || error is CancellationError)
                let message = error is CancellationError ? "The detail read was interrupted. Try again." : error.localizedDescription
                switch selection.kind {
                case .checks: self?.checksDetail = .failed(message, shouldKeepPrevious ? previousChecks : nil)
                case .comments: self?.commentsDetail = .failed(message, shouldKeepPrevious ? previousComments : nil)
                }
            }
        }
    }

    private func canPublishDetail(_ selection: DetailSelection, generation: Int, settings: AppSettings) -> Bool {
        let current = settingsStore.settings
        return !Task.isCancelled && detailGeneration == generation && currentDetailSelection() == selection
            && settings.graphQLCheckContextLimit == current.graphQLCheckContextLimit
            && settings.graphQLReviewThreadLimit == current.graphQLReviewThreadLimit
            && settings.graphQLReviewThreadCommentLimit == current.graphQLReviewThreadCommentLimit
    }

    private func applyRefreshFailure(_ message: String) {
        switch stateBeforeLoading {
        case .loaded, .empty:
            refreshWarningMessage = message
            state = stateBeforeLoading
        default:
            refreshWarningMessage = message
            state = .commandFailure(message)
        }

        if detailSelection?.kind == .checks, checksDetail == .unloaded {
            checksDetail = .failed(message, nil)
        }

        if isRateLimitFailure(message) {
            cancelPolling()
        }
    }

    private func isRateLimitFailure(_ message: String) -> Bool {
        message.localizedCaseInsensitiveContains("rate limit")
    }

    private func restartPolling() {
        cancelPolling()

        let intervalSeconds = settingsStore.settings.pollingIntervalSeconds
        pollingTask = Task { [sleeper] in
            while !Task.isCancelled {
                do {
                    try await sleeper.sleep(for: .seconds(intervalSeconds))
                } catch {
                    return
                }

                guard !Task.isCancelled else {
                    return
                }

                await MainActor.run {
                    self.refreshFromPolling()
                }
            }
        }
    }

    private func refreshFromPolling() {
        guard !isRefreshing else {
            return
        }

        refresh()
    }

    private func cancelPolling() {
        pollingTask?.cancel()
        pollingTask = nil
    }
}
