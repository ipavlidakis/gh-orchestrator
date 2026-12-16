import Foundation
import GHOrchestratorCore
import Observation
import enum GitHubCoreModels.DashboardDetailError
import struct GitHubCoreModels.DashboardRevisionReference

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
    private let refreshScheduler: any DashboardRefreshDriving

    @ObservationIgnored
    private var settingsChangeHandlerID: UUID?

    @ObservationIgnored
    private var appliedPullRequestScope: PullRequestScope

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
    private(set) var serviceConnection: DashboardServiceConnection?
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

#if !RUST_ONLY_BACKEND
    convenience init(
        settingsStore: SettingsStore = SettingsStore(),
        dataSource: any DashboardDataSource,
        sleeper: any DashboardSleepProviding = TaskSleepProvider(),
        authenticationState: GitHubAuthenticationState = .signedOut
    ) {
        self.init(
            settingsStore: settingsStore,
            refreshScheduler: DashboardRefreshScheduler(dataSource: dataSource, sleeper: sleeper),
            authenticationState: authenticationState
        )
    }

#endif

    init(
        settingsStore: SettingsStore,
        refreshScheduler: any DashboardRefreshDriving,
        authenticationState: GitHubAuthenticationState
    ) {
        self.settingsStore = settingsStore
        self.refreshScheduler = refreshScheduler
        self.dataSource = refreshScheduler.dataSource
        self.authenticationState = authenticationState
        self.appliedPullRequestScope = settingsStore.settings.dashboardPullRequestScope

        refreshScheduler.onUpdate = { [weak self] update in
            self?.applyRefreshUpdate(update)
        }
        settingsChangeHandlerID = settingsStore.addSettingsChangeHandler { [weak self, weak refreshScheduler] old, new in
            refreshScheduler?.settingsDidChange(from: old, to: new)
            Task { @MainActor in
                guard let self else { return }
                if let focused = self.focusedRepositoryID,
                   old.observedRepositories.contains(where: { $0.normalizedLookupKey == focused }),
                   !self.settingsStore.settings.observedRepositories.contains(where: { $0.normalizedLookupKey == focused }) {
                    self.focusedRepositoryID = nil
                }
                if self.appliedPullRequestScope != self.pullRequestScope {
                    self.appliedPullRequestScope = self.pullRequestScope
                    self.clearDashboard()
                } else if old.dashboardFocusedRepositoryID != new.dashboardFocusedRepositoryID {
                    self.reconcileDetailVisibility()
                }
                let detailLimitsChanged = old.graphQLCheckContextLimit != new.graphQLCheckContextLimit
                    || old.graphQLReviewThreadLimit != new.graphQLReviewThreadLimit
                    || old.graphQLReviewThreadCommentLimit != new.graphQLReviewThreadCommentLimit
                if detailLimitsChanged, self.detailSelection != nil {
                    self.cancelDetail()
                    self.loadExpandedDetail()
                }
                self.refreshScheduler.applySettings(self.settingsStore.settings)
            }
        }
        showAuthenticationState()
        setAuthenticationState(authenticationState)
    }

    deinit {
        if let settingsChangeHandlerID {
            settingsStore.removeSettingsChangeHandler(id: settingsChangeHandlerID)
        }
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

    nonisolated func authenticationWillChange() {
        refreshScheduler.authenticationWillChange()
    }

    func setAuthenticationState(_ authenticationState: GitHubAuthenticationState) {
        refreshScheduler.setAuthenticationState(authenticationState, settings: settingsStore.settings) {
            self.authenticationState = authenticationState
            clearDashboard()
            lastRefreshedAt = nil
            showAuthenticationState()
        }
    }

    private func showAuthenticationState() {
        switch authenticationState {
        case .notConfigured: state = .notConfigured
        case .signedOut: state = .signedOut
        case .authorizing: state = .authorizing
        case .authFailure(let message): state = .authFailure(message)
        case .authenticated: break
        }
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
        refreshScheduler.refresh(settings: settingsStore.settings)
    }

    private func applyRefreshUpdate(_ update: DashboardRefreshUpdate) {
        switch update {
        case .serviceConnection(let connection):
            guard serviceConnection != connection else { return }
            if connection == .connecting {
                clearDashboard()
                lastRefreshedAt = nil
            } else if connection != nil, isRefreshing {
                state = stateBeforeLoading
            }
            serviceConnection = connection
        case .loading:
            if !isRefreshing { stateBeforeLoading = state }
            state = .loading
        case .loaded(let result, let scope):
            applyLoadedSections(result, scope: scope)
        case .failed(let message):
            serviceConnection = nil
            applyRefreshFailure(message)
        case .cancelled:
            if isRefreshing { state = stateBeforeLoading }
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

    var actionsCheckProvider: (any ActionsCheckProviding<DashboardRevisionReference>)? { dataSource.actionsCheckProvider }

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
                    self.refreshScheduler.refresh(settings: self.settingsStore.settings, afterMutation: true)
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
        serviceConnection = nil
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
        let visibleState = isRefreshing ? stateBeforeLoading : state
        switch visibleState {
        case .loaded, .empty:
            refreshWarningMessage = message
            state = visibleState
        default:
            refreshWarningMessage = message
            state = .commandFailure(message)
        }

        if detailSelection?.kind == .checks, checksDetail == .unloaded {
            checksDetail = .failed(message, nil)
        }
    }
}
