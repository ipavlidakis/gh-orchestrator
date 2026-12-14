import Foundation
import GHOrchestratorCore
import Observation

@Observable
final class SettingsModel {
    struct WorkflowJobKey: Hashable {
        let repositoryID: String
        private let workflowName: String

        init(repositoryID: String, workflowName: String) {
            self.repositoryID = RepositoryNotificationSettings.normalizedRepositoryID(repositoryID)
            self.workflowName = RepositoryNotificationSettings.normalizedWorkflowName(workflowName)
        }
    }

    private var isUpdatingPollingIntervalText = false

    let store: SettingsStore
    private let manualRefreshAction: (() -> Void)?
    private let signInAction: (() -> Void)?
    private let signOutAction: (() -> Void)?
    private let requestNotificationAuthorizationAction: (() -> Void)?
    private let openLoginItemsSettingsAction: (() -> Void)?
    private let workflowListService: (any ActionsWorkflowListing)?
    private let workflowJobListService: (any ActionsWorkflowJobListing)?
    private let actionsInsightsService: (any ActionsInsightsLoading)?
    private let repositoryListService: (any RepositoryListing)?
    private let repositorySuggestions: (() -> [ObservedRepository])?
    private let sendNotificationPreviewAction: (@MainActor (RepositoryNotificationEvent) async throws -> Void)?

    @ObservationIgnored
    private var workflowListTasksByRepositoryID: [String: Task<Void, Never>] = [:]

    @ObservationIgnored
    private var workflowJobListTasksByKey: [WorkflowJobKey: Task<Void, Never>] = [:]

    @ObservationIgnored
    private var actionsInsightsTask: Task<Void, Never>?

    @ObservationIgnored
    private var repositoryListTask: Task<Void, Never>?

    @ObservationIgnored
    private var isActionsInsightsPaneVisible = false

    var pollingIntervalText: String {
        didSet {
            syncPollingInterval()
        }
    }

    private(set) var pollingIntervalValidationMessage: String?

    var authenticationState: GitHubAuthenticationState {
        didSet {
            guard authenticationState != oldValue else { return }
            repositoryListTask?.cancel()
            repositoryListTask = nil
            discoveredRepositories = []
            repositoryListState = .idle
            workflowListTasksByRepositoryID.values.forEach { $0.cancel() }
            workflowListTasksByRepositoryID.removeAll()
            workflowJobListTasksByKey.values.forEach { $0.cancel() }
            workflowJobListTasksByKey.removeAll()
            workflowListStatesByRepositoryID.removeAll()
            workflowJobListStatesByKey.removeAll()
            workflowItemsByRepositoryID.removeAll()
            actionsInsightsTask?.cancel()
            actionsInsightsTask = nil
            actionsInsightsState = .idle
            if case .authenticated = authenticationState {
                advanceActionsInsightsCascade()
            }
        }
    }
    private(set) var discoveredRepositories: [ObservedRepository] = []
    private(set) var repositoryListState: SettingsRepositoryListState = .idle
    var notificationAuthorizationStatus: LocalNotificationAuthorizationStatus
    var workflowListStatesByRepositoryID: [String: SettingsWorkflowListState] = [:]
    var workflowJobListStatesByKey: [WorkflowJobKey: SettingsWorkflowListState] = [:]
    var workflowItemsByRepositoryID: [String: [ActionsWorkflowItem]] = [:]
    var actionsInsightsState: SettingsActionsInsightsState = .idle
#if DEBUG
    let notificationDebugPreview = NotificationDebugPreviewModel()
#endif
    var hideDockIcon: Bool {
        didSet {
            syncHideDockIcon()
        }
    }
    var startAtLogin: Bool {
        didSet {
            syncStartAtLogin()
        }
    }
    var startAtLoginRegistrationStatus: StartAtLoginRegistrationStatus
    var startAtLoginErrorMessage: String?

    init(
        store: SettingsStore = SettingsStore(),
        authenticationState: GitHubAuthenticationState = .signedOut,
        notificationAuthorizationStatus: LocalNotificationAuthorizationStatus = .notDetermined,
        startAtLoginRegistrationStatus: StartAtLoginRegistrationStatus = .disabled,
        manualRefreshAction: (() -> Void)? = nil,
        signInAction: (() -> Void)? = nil,
        signOutAction: (() -> Void)? = nil,
        requestNotificationAuthorizationAction: (() -> Void)? = nil,
        openLoginItemsSettingsAction: (() -> Void)? = nil,
        workflowListService: (any ActionsWorkflowListing)? = nil,
        workflowJobListService: (any ActionsWorkflowJobListing)? = nil,
        actionsInsightsService: (any ActionsInsightsLoading)? = nil,
        repositoryListService: (any RepositoryListing)? = nil,
        repositorySuggestions: (() -> [ObservedRepository])? = nil,
        sendNotificationPreviewAction: (@MainActor (RepositoryNotificationEvent) async throws -> Void)? = nil
    ) {
        self.store = store
        self.authenticationState = authenticationState
        self.notificationAuthorizationStatus = notificationAuthorizationStatus
        self.manualRefreshAction = manualRefreshAction
        self.signInAction = signInAction
        self.signOutAction = signOutAction
        self.requestNotificationAuthorizationAction = requestNotificationAuthorizationAction
        self.openLoginItemsSettingsAction = openLoginItemsSettingsAction
        self.workflowListService = workflowListService
        self.workflowJobListService = workflowJobListService
        self.actionsInsightsService = actionsInsightsService
        self.repositoryListService = repositoryListService
        self.repositorySuggestions = repositorySuggestions
        self.sendNotificationPreviewAction = sendNotificationPreviewAction
        self.pollingIntervalText = String(store.settings.pollingIntervalSeconds)
        self.pollingIntervalValidationMessage = nil
        self.hideDockIcon = store.settings.hideDockIcon
        self.startAtLogin = store.settings.startAtLogin
        self.startAtLoginRegistrationStatus = startAtLoginRegistrationStatus
        self.startAtLoginErrorMessage = nil
    }

    deinit {
        workflowListTasksByRepositoryID.values.forEach { $0.cancel() }
        workflowJobListTasksByKey.values.forEach { $0.cancel() }
        actionsInsightsTask?.cancel()
        repositoryListTask?.cancel()
    }

    var pullRequestSortOrder: PullRequestSortOrder {
        get { store.settings.pullRequestSortOrder }
        set { store.settings.pullRequestSortOrder = newValue }
    }

    var pullRequestOpenDestination: PullRequestOpenDestination {
        get { store.settings.pullRequestOpenDestination }
        set { store.settings.pullRequestOpenDestination = newValue }
    }

    var repositorySortOrder: RepositorySortOrder {
        get { store.settings.repositorySortOrder }
        set { store.settings.repositorySortOrder = newValue }
    }

    var settings: AppSettings {
        store.settings
    }

    var authenticationDescription: String {
        switch authenticationState {
        case .notConfigured:
            return "OAuth is not configured for this build"
        case .signedOut:
            return "Not signed in"
        case .authorizing(let userCode, _):
            if let userCode, !userCode.isEmpty {
                return "Waiting for code \(userCode) to be approved"
            }

            return "Requesting a GitHub device sign-in code"
        case .authenticated(let username):
            return "Signed in as \(username)"
        case .authFailure(let message):
            return "Authentication failed: \(message)"
        }
    }

    var hasManualRefreshAction: Bool {
        manualRefreshAction != nil
    }

    var canStartSignIn: Bool {
        guard signInAction != nil else {
            return false
        }

        switch authenticationState {
        case .authorizing, .notConfigured:
            return false
        case .signedOut, .authenticated, .authFailure:
            return true
        }
    }

    var canSignOut: Bool {
        if case .authenticated = authenticationState {
            return signOutAction != nil
        }

        return false
    }

    var observedRepositories: [ObservedRepository] {
        store.settings.observedRepositories
    }

    func repositories(matching query: String) -> [ObservedRepository] {
        let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
        var repositories = observedRepositories
        if !query.isEmpty {
            repositories += discoveredRepositories
            if case .authenticated = authenticationState {
                repositories += repositorySuggestions?() ?? []
            }
        }
        var seen = Set<String>()
        return repositories.filter {
            seen.insert($0.normalizedLookupKey).inserted &&
            (query.isEmpty || $0.fullName.localizedCaseInsensitiveContains(query))
        }.sorted { $0.fullName.localizedStandardCompare($1.fullName) == .orderedAscending }
    }

    func loadRepositoryCatalogIfNeeded() {
        guard repositoryListState == .idle else { return }
        refreshRepositoryCatalog()
    }

    func refreshRepositoryCatalog() {
        repositoryListTask?.cancel()
        repositoryListTask = nil
        guard case .authenticated = authenticationState else {
            repositoryListState = .failed("Sign in to search your GitHub repositories.")
            return
        }
        guard let repositoryListService else {
            repositoryListState = .failed("Repository search is unavailable.")
            return
        }
        repositoryListState = .loading
        repositoryListTask = Task { @MainActor [weak self, repositoryListService] in
            do {
                let repositories = try await repositoryListService.listRepositories()
                guard !Task.isCancelled, let self else { return }
                self.discoveredRepositories = repositories
                self.repositoryListState = .loaded
                self.repositoryListTask = nil
            } catch {
                guard !Task.isCancelled, let self else { return }
                self.repositoryListState = .failed(error.localizedDescription)
                self.repositoryListTask = nil
            }
        }
    }

    func configureRepository(_ repository: ObservedRepository) {
        guard !observedRepositories.contains(where: { $0.normalizedLookupKey == repository.normalizedLookupKey }) else { return }
        store.settings.observedRepositories.append(repository)
    }

    var actionsInsightsSelectedRepository: ObservedRepository? {
        if let repositoryID = store.settings.actionsInsightsSelection.repositoryID,
           let repository = store.settings.observedRepositories.first(where: {
               $0.normalizedLookupKey == RepositoryNotificationSettings.normalizedRepositoryID(repositoryID)
           }) {
            return repository
        }

        return store.settings.observedRepositories.first
    }

    var actionsInsightsSelectedRepositoryID: String? {
        actionsInsightsSelectedRepository?.id
    }

    var actionsInsightsSelectedWorkflow: ActionsWorkflowItem? {
        guard let repository = actionsInsightsSelectedRepository else {
            return nil
        }

        let workflows = availableWorkflows(repositoryID: repository.id)
        let selection = store.settings.actionsInsightsSelection

        if let workflowID = selection.workflowID,
           let workflow = workflows.first(where: { $0.id == workflowID }) {
            return workflow
        }

        if let workflowName = selection.workflowName,
           let workflow = workflows.first(where: {
               RepositoryNotificationSettings.normalizedWorkflowName($0.name) ==
                   RepositoryNotificationSettings.normalizedWorkflowName(workflowName)
           }) {
            return workflow
        }

        return workflows.first
    }

    var actionsInsightsSelectedWorkflowID: Int? {
        actionsInsightsSelectedWorkflow?.id
    }

    enum ActionsInsightsJobChoice: Equatable {
        case allJobs
        case job(String)
    }

    /// The job the dashboard uses: the saved choice when still valid, otherwise the first job of the
    /// selected workflow. `nil` while jobs are loading or when the workflow has none.
    var actionsInsightsResolvedJobChoice: ActionsInsightsJobChoice? {
        guard let repository = actionsInsightsSelectedRepository,
              let workflow = actionsInsightsSelectedWorkflow,
              case .loaded(let jobNames) = workflowJobListState(repositoryID: repository.id, workflowName: workflow.name)
        else {
            return nil
        }

        let selection = store.settings.actionsInsightsSelection
        if selection.includesAllJobs {
            return .allJobs
        }

        if let jobName = selection.jobName,
           let match = jobNames.first(where: { $0.caseInsensitiveCompare(jobName) == .orderedSame }) {
            return .job(match)
        }

        return jobNames.first.map(ActionsInsightsJobChoice.job)
    }

    /// The job name sent to the insights service; `nil` means workflow-level (all jobs).
    var actionsInsightsSelectedJobName: String? {
        if case .job(let jobName) = actionsInsightsResolvedJobChoice {
            return jobName
        }

        return nil
    }

    var canRefreshActionsInsights: Bool {
        guard case .authenticated = authenticationState else {
            return false
        }

        return actionsInsightsSelectedRepository != nil &&
            actionsInsightsSelectedWorkflow != nil &&
            actionsInsightsResolvedJobChoice != nil
    }

    var actionsInsightsPeriod: ActionsInsightsPeriod {
        get { store.settings.actionsInsightsSelection.period }
        set {
            updateActionsInsightsSelection { selection in
                selection.period = newValue
            }
            reloadActionsInsightsAfterSelectionChange()
        }
    }

    var notificationAuthorizationDescription: String {
        notificationAuthorizationStatus.description
    }

    var canRequestNotificationAuthorization: Bool {
        guard requestNotificationAuthorizationAction != nil else {
            return false
        }

        switch notificationAuthorizationStatus {
        case .notDetermined, .unknown:
            return true
        case .denied, .authorized, .provisional, .ephemeral:
            return false
        }
    }

    var pollingIntervalStepperValue: Int {
        Int(pollingIntervalText) ?? store.settings.pollingIntervalSeconds
    }

    var pollingIntervalAdvisoryMessage: String? {
        guard pollingIntervalValidationMessage == nil,
              store.settings.pollingIntervalSeconds < AppSettings.defaultPollingIntervalSeconds
        else {
            return nil
        }

        return "Short polling intervals can hit GitHub API rate limits, especially with many repositories or Actions checks. Use 60 seconds or longer unless you need faster updates."
    }

    var startAtLoginSubtitle: String {
        if let startAtLoginStatusMessage {
            return startAtLoginStatusMessage
        }

        return "Launch GHOrchestrator automatically when you sign in."
    }

    var startAtLoginStatusMessage: String? {
        if let startAtLoginErrorMessage {
            return "Could not update login item: \(startAtLoginErrorMessage)"
        }

        switch startAtLoginRegistrationStatus {
        case .enabled:
            return startAtLogin ? "GHOrchestrator is registered to launch at login." : nil
        case .disabled:
            return nil
        case .requiresApproval:
            return "macOS needs approval in Login Items before GHOrchestrator can launch at login."
        case .notFound:
            return "macOS could not find GHOrchestrator as a login item. Move the app to Applications and try again."
        case .unknown:
            return "macOS returned an unrecognized login item state."
        }
    }

    var canOpenLoginItemsSettings: Bool {
        openLoginItemsSettingsAction != nil &&
            (startAtLoginErrorMessage != nil ||
             startAtLoginRegistrationStatus == .requiresApproval ||
             startAtLoginRegistrationStatus == .notFound ||
             startAtLoginRegistrationStatus == .unknown)
    }

    var graphQLSearchResultLimit: Int {
        get { store.settings.graphQLSearchResultLimit }
        set {
            store.settings.graphQLSearchResultLimit = AppSettings.clampGraphQLConnectionLimit(newValue)
        }
    }

    var graphQLReviewThreadLimit: Int {
        get { store.settings.graphQLReviewThreadLimit }
        set {
            store.settings.graphQLReviewThreadLimit = AppSettings.clampGraphQLConnectionLimit(newValue)
        }
    }

    var graphQLReviewThreadCommentLimit: Int {
        get { store.settings.graphQLReviewThreadCommentLimit }
        set {
            store.settings.graphQLReviewThreadCommentLimit = AppSettings.clampGraphQLReviewThreadCommentLimit(newValue)
        }
    }

    var graphQLCheckContextLimit: Int {
        get { store.settings.graphQLCheckContextLimit }
        set {
            store.settings.graphQLCheckContextLimit = AppSettings.clampGraphQLConnectionLimit(newValue)
        }
    }

    var graphQLDashboardLimitAdvisoryMessage: String {
        "Review threads, comments, and check contexts are loaded when you expand a pull request."
    }

    var deviceAuthorizationUserCode: String? {
        guard case .authorizing(let userCode, _) = authenticationState else {
            return nil
        }

        return userCode
    }

    var deviceAuthorizationVerificationURI: URL? {
        guard case .authorizing(_, let verificationURI) = authenticationState else {
            return nil
        }

        return verificationURI
    }

    func reloadFromStore() {
        pollingIntervalText = String(store.settings.pollingIntervalSeconds)
        pollingIntervalValidationMessage = nil
        hideDockIcon = store.settings.hideDockIcon
        startAtLogin = store.settings.startAtLogin
    }

    func requestManualRefresh() {
        manualRefreshAction?()
    }

    func requestSignIn() {
        signInAction?()
    }

    func requestSignOut() {
        signOutAction?()
    }

    func requestNotificationAuthorization() {
        requestNotificationAuthorizationAction?()
    }

    func requestOpenLoginItemsSettings() {
        openLoginItemsSettingsAction?()
    }

#if DEBUG
    var canSendNotificationDebugPreview: Bool {
        sendNotificationPreviewAction != nil
    }

    func requestNotificationDebugPreview() {
        guard let sendNotificationPreviewAction else {
            return
        }

        let event: RepositoryNotificationEvent
        do {
            event = try notificationDebugPreview.makeEvent()
        } catch {
            notificationDebugPreview.deliveryState = .failed(error.localizedDescription)
            return
        }

        notificationDebugPreview.deliveryState = .sending

        Task { @MainActor in
            do {
                try await sendNotificationPreviewAction(event)
                notificationDebugPreview.deliveryState = .delivered("Preview delivered.")
            } catch {
                notificationDebugPreview.deliveryState = .failed("Could not deliver preview: \(error.localizedDescription)")
            }
        }
    }
#endif

    func setActionsInsightsRepositoryID(_ repositoryID: String?) {
        let normalizedRepositoryID = repositoryID.map(RepositoryNotificationSettings.normalizedRepositoryID)
        if let normalizedRepositoryID, ObservedRepository(rawValue: normalizedRepositoryID) == nil { return }
        guard normalizedRepositoryID != store.settings.actionsInsightsSelection.repositoryID else { return }
        if let normalizedRepositoryID, let repository = ObservedRepository(rawValue: normalizedRepositoryID) {
            configureRepository(repository)
        }
        var settings = store.settings
        var previousSelection = settings.actionsInsightsSelection
        previousSelection.repositoryID = actionsInsightsSelectedRepository?.normalizedLookupKey
        if let previousID = previousSelection.repositoryID {
            settings.actionsInsightsSelectionsByRepositoryID[previousID] = previousSelection
        }
        if let normalizedRepositoryID {
            settings.actionsInsightsSelection = settings.actionsInsightsSelectionsByRepositoryID[normalizedRepositoryID] ?? ActionsInsightsSelection(repositoryID: normalizedRepositoryID)
            settings.actionsInsightsSelectionsByRepositoryID[normalizedRepositoryID] = settings.actionsInsightsSelection
        } else {
            settings.actionsInsightsSelection = ActionsInsightsSelection(period: previousSelection.period)
        }
        store.settings = settings
        reloadActionsInsightsAfterSelectionChange()
        loadActionsInsightsDependenciesIfNeeded()
    }

    func setActionsInsightsWorkflowID(_ workflowID: Int?) {
        let workflow = workflowID.flatMap { id in
            actionsInsightsSelectedRepository.flatMap {
                availableWorkflows(repositoryID: $0.id).first(where: { $0.id == id })
            }
        }

        updateActionsInsightsSelection { selection in
            selection.workflowID = workflow?.id
            selection.workflowName = workflow?.name
            selection.jobName = nil
            selection.includesAllJobs = false
        }
        reloadActionsInsightsAfterSelectionChange()

        if let repository = actionsInsightsSelectedRepository,
           let workflow {
            loadWorkflowJobNamesIfNeeded(repositoryID: repository.id, workflow: workflow)
        }
    }

    func setActionsInsightsJobName(_ jobName: String?) {
        let trimmed = jobName?.trimmingCharacters(in: .whitespacesAndNewlines)
        updateActionsInsightsSelection { selection in
            selection.jobName = trimmed?.isEmpty == false ? trimmed : nil
            selection.includesAllJobs = selection.jobName == nil
        }
        reloadActionsInsightsAfterSelectionChange()
    }

    /// The Insights pane calls these as it appears and disappears so that background list loads
    /// (shared with Notifications) only drive the dashboard while the pane is on screen.
    func actionsInsightsPaneDidAppear() {
        isActionsInsightsPaneVisible = true
        loadActionsInsightsDependenciesIfNeeded()
        loadActionsInsightsIfNeeded()
    }

    func actionsInsightsPaneDidDisappear() {
        isActionsInsightsPaneVisible = false
    }

    /// Called when a workflow or job list finishes loading: defaults (first workflow, first job)
    /// resolve, further lists load, and the dashboard loads once every filter is available.
    private func advanceActionsInsightsCascade() {
        guard isActionsInsightsPaneVisible else {
            return
        }

        loadActionsInsightsDependenciesIfNeeded()
        loadActionsInsightsIfNeeded()
    }

    private func loadActionsInsightsIfNeeded() {
        guard case .idle = actionsInsightsState, canRefreshActionsInsights else {
            return
        }

        refreshActionsInsights()
    }

    /// Selection changes load the dashboard right away. Without a complete selection
    /// (for example right after switching repository) the previous results are cleared instead.
    private func reloadActionsInsightsAfterSelectionChange() {
        if canRefreshActionsInsights {
            refreshActionsInsights()
        } else {
            actionsInsightsTask?.cancel()
            actionsInsightsTask = nil
            actionsInsightsState = .idle
        }
    }

    func loadActionsInsightsDependenciesIfNeeded() {
        guard let repository = actionsInsightsSelectedRepository else {
            return
        }

        loadWorkflowNamesIfNeeded(repositoryID: repository.id)

        if let workflow = actionsInsightsSelectedWorkflow {
            loadWorkflowJobNamesIfNeeded(repositoryID: repository.id, workflow: workflow)
        }
    }

    func refreshActionsInsights(now: Date = Date()) {
        actionsInsightsTask?.cancel()

        guard let actionsInsightsService else {
            actionsInsightsState = .failed("Sign in before loading Actions insights.")
            return
        }

        guard case .authenticated = authenticationState else {
            actionsInsightsState = .failed("Sign in with GitHub before loading Actions insights.")
            return
        }

        guard let repository = actionsInsightsSelectedRepository else {
            actionsInsightsState = .failed("Add a repository before loading Actions insights.")
            return
        }

        guard let workflow = actionsInsightsSelectedWorkflow else {
            actionsInsightsState = .failed("Load and choose a workflow before loading Actions insights.")
            loadWorkflowNamesIfNeeded(repositoryID: repository.id)
            return
        }

        guard actionsInsightsResolvedJobChoice != nil else {
            actionsInsightsState = .idle
            loadWorkflowJobNamesIfNeeded(repositoryID: repository.id, workflow: workflow)
            return
        }

        let selectedJobName = actionsInsightsSelectedJobName
        let selectedPeriod = actionsInsightsPeriod
        actionsInsightsState = .loading

        let task = Task { @MainActor [actionsInsightsService] in
            guard !Task.isCancelled else { return }
            do {
                let dashboard = try await actionsInsightsService.loadInsights(
                    repository: repository,
                    workflow: workflow,
                    jobName: selectedJobName,
                    period: selectedPeriod,
                    now: now
                )
                guard !Task.isCancelled else { return }
                self.actionsInsightsState = .loaded(dashboard)
                self.actionsInsightsTask = nil
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled else { return }
                self.actionsInsightsState = .failed(error.localizedDescription)
                self.actionsInsightsTask = nil
            }
        }

        actionsInsightsTask = task
    }

    func removeObservedRepositories(withIDs ids: Set<String>) {
        let normalizedIDs = Set(ids.map(RepositoryNotificationSettings.normalizedRepositoryID))
        let removedIDs = normalizedIDs.intersection(observedRepositories.map(\.normalizedLookupKey))
        guard !removedIDs.isEmpty else {
            return
        }

        let previousInsightsRepositoryID = actionsInsightsSelectedRepositoryID
        var updatedSettings = store.settings
        updatedSettings.observedRepositories.removeAll { removedIDs.contains($0.normalizedLookupKey) }
        updatedSettings.reconcileNotificationSettingsWithObservedRepositories()
        updatedSettings.reconcileActionsInsightsSelectionWithObservedRepositories()
        store.settings = updatedSettings
        for repositoryID in removedIDs {
            workflowListTasksByRepositoryID.removeValue(forKey: repositoryID)?.cancel()
            workflowListStatesByRepositoryID.removeValue(forKey: repositoryID)
            workflowItemsByRepositoryID.removeValue(forKey: repositoryID)

        }
        let jobKeys = workflowJobListStatesByKey.keys.filter { removedIDs.contains($0.repositoryID) }
        for key in jobKeys {
            workflowJobListTasksByKey.removeValue(forKey: key)?.cancel()
            workflowJobListStatesByKey.removeValue(forKey: key)
        }
        if actionsInsightsSelectedRepositoryID != previousInsightsRepositoryID {
            reloadActionsInsightsAfterSelectionChange()
            loadActionsInsightsDependenciesIfNeeded()
        }
    }

    func repositoryNotificationSettings(
        for repository: ObservedRepository
    ) -> RepositoryNotificationSettings {
        store.settings.effectiveNotificationSettings(for: repository)
    }

    func isRepositoryNotificationsEnabled(repositoryID: String) -> Bool {
        store.settings
            .notificationSettings(forRepositoryID: repositoryID)?
            .enabled ?? false
    }

    func setRepositoryNotificationsEnabled(
        _ isEnabled: Bool,
        repositoryID: String
    ) {
        updateRepositoryNotificationSettings(repositoryID: repositoryID) { settings in
            settings.enabled = isEnabled
        }
    }

    func isNotificationTriggerEnabled(
        _ trigger: RepositoryNotificationTrigger,
        repositoryID: String
    ) -> Bool {
        repositoryNotificationSettings(forRepositoryID: repositoryID).enabledTriggers.contains(trigger)
    }

    func setNotificationTrigger(
        _ trigger: RepositoryNotificationTrigger,
        isEnabled: Bool,
        repositoryID: String
    ) {
        updateRepositoryNotificationSettings(repositoryID: repositoryID) { settings in
            if isEnabled {
                settings.enabledTriggers.insert(trigger)
            } else {
                settings.enabledTriggers.remove(trigger)
            }
        }
    }

    func workflowNameFilterText(repositoryID: String) -> String {
        repositoryNotificationSettings(forRepositoryID: repositoryID)
            .workflowNameFilters
            .joined(separator: "\n")
    }

    func setWorkflowNameFilterText(
        _ text: String,
        repositoryID: String
    ) {
        updateRepositoryNotificationSettings(repositoryID: repositoryID) { settings in
            settings.workflowNameFilters = RepositoryNotificationSettings.parseWorkflowNameFilters(from: text)
        }
    }

    func workflowListState(repositoryID: String) -> SettingsWorkflowListState {
        workflowListStatesByRepositoryID[
            RepositoryNotificationSettings.normalizedRepositoryID(repositoryID)
        ] ?? .idle
    }

    func loadWorkflowNamesIfNeeded(repositoryID: String) {
        let normalizedRepositoryID = RepositoryNotificationSettings.normalizedRepositoryID(repositoryID)
        switch workflowListState(repositoryID: normalizedRepositoryID) {
        case .idle, .failed:
            loadWorkflowNames(repositoryID: normalizedRepositoryID)
        case .loading, .loaded:
            return
        }
    }

    func refreshWorkflowNames(repositoryID: String) {
        let normalizedRepositoryID = RepositoryNotificationSettings.normalizedRepositoryID(repositoryID)
        workflowListTasksByRepositoryID[normalizedRepositoryID]?.cancel()
        workflowListTasksByRepositoryID[normalizedRepositoryID] = nil
        loadWorkflowNames(repositoryID: normalizedRepositoryID)
    }

    func availableWorkflowNames(repositoryID: String) -> [String] {
        workflowListState(repositoryID: repositoryID).workflowNames
    }

    func availableWorkflows(repositoryID: String) -> [ActionsWorkflowItem] {
        workflowItemsByRepositoryID[
            RepositoryNotificationSettings.normalizedRepositoryID(repositoryID)
        ] ?? []
    }

    func isWorkflowNameFilterSelected(
        _ workflowName: String,
        repositoryID: String
    ) -> Bool {
        let normalizedWorkflowName = RepositoryNotificationSettings.normalizedWorkflowName(workflowName)
        return repositoryNotificationSettings(forRepositoryID: repositoryID)
            .workflowNameFilters
            .contains(normalizedWorkflowName)
    }

    func setWorkflowNameFilter(
        _ workflowName: String,
        isSelected: Bool,
        repositoryID: String
    ) {
        let normalizedWorkflowName = RepositoryNotificationSettings.normalizedWorkflowName(workflowName)
        guard !normalizedWorkflowName.isEmpty else {
            return
        }

        updateRepositoryNotificationSettings(repositoryID: repositoryID) { settings in
            var filters = settings.workflowNameFilters

            if isSelected {
                if !filters.contains(normalizedWorkflowName) {
                    filters.append(normalizedWorkflowName)
                }
            } else {
                filters.removeAll { $0 == normalizedWorkflowName }
            }

            settings.workflowNameFilters = RepositoryNotificationSettings.normalizedWorkflowNameFilters(filters)
        }
    }

    func clearWorkflowNameFilters(repositoryID: String) {
        updateRepositoryNotificationSettings(repositoryID: repositoryID) { settings in
            settings.workflowNameFilters = []
        }
    }

    func workflowNameFilterSummary(repositoryID: String) -> String {
        let filters = repositoryNotificationSettings(forRepositoryID: repositoryID).workflowNameFilters
        guard !filters.isEmpty else {
            return "All workflows"
        }

        return "\(filters.count) selected"
    }

    func workflowJobListState(
        repositoryID: String,
        workflowName: String
    ) -> SettingsWorkflowListState {
        workflowJobListStatesByKey[
            WorkflowJobKey(
                repositoryID: repositoryID,
                workflowName: workflowName
            )
        ] ?? .idle
    }

    func loadWorkflowJobNamesIfNeeded(
        repositoryID: String,
        workflow: ActionsWorkflowItem
    ) {
        let key = WorkflowJobKey(
            repositoryID: repositoryID,
            workflowName: workflow.name
        )

        switch workflowJobListStatesByKey[key] ?? .idle {
        case .idle, .failed:
            loadWorkflowJobNames(
                repositoryID: repositoryID,
                workflow: workflow
            )
        case .loading, .loaded:
            return
        }
    }

    func refreshWorkflowJobNames(
        repositoryID: String,
        workflow: ActionsWorkflowItem
    ) {
        let key = WorkflowJobKey(
            repositoryID: repositoryID,
            workflowName: workflow.name
        )
        workflowJobListTasksByKey[key]?.cancel()
        workflowJobListTasksByKey[key] = nil
        loadWorkflowJobNames(
            repositoryID: repositoryID,
            workflow: workflow
        )
    }

    func isWorkflowJobNameFilterSelected(
        _ jobName: String,
        repositoryID: String,
        workflowName: String
    ) -> Bool {
        let normalizedWorkflowName = RepositoryNotificationSettings.normalizedWorkflowName(workflowName)
        let normalizedJobName = RepositoryNotificationSettings.normalizedWorkflowJobName(jobName)
        return repositoryNotificationSettings(forRepositoryID: repositoryID)
            .workflowJobNameFiltersByWorkflowName[normalizedWorkflowName]?
            .contains(normalizedJobName) ?? false
    }

    func setWorkflowJobNameFilter(
        _ jobName: String,
        isSelected: Bool,
        repositoryID: String,
        workflowName: String
    ) {
        let normalizedWorkflowName = RepositoryNotificationSettings.normalizedWorkflowName(workflowName)
        let normalizedJobName = RepositoryNotificationSettings.normalizedWorkflowJobName(jobName)
        guard !normalizedWorkflowName.isEmpty, !normalizedJobName.isEmpty else {
            return
        }

        updateRepositoryNotificationSettings(repositoryID: repositoryID) { settings in
            var filtersByWorkflowName = settings.workflowJobNameFiltersByWorkflowName
            var filters = filtersByWorkflowName[normalizedWorkflowName] ?? []

            if isSelected {
                if !filters.contains(normalizedJobName) {
                    filters.append(normalizedJobName)
                }
            } else {
                filters.removeAll { $0 == normalizedJobName }
            }

            filtersByWorkflowName[normalizedWorkflowName] = filters
            settings.workflowJobNameFiltersByWorkflowName = RepositoryNotificationSettings.normalizedWorkflowJobNameFilters(filtersByWorkflowName)
        }
    }

    func clearWorkflowJobNameFilters(
        repositoryID: String,
        workflowName: String
    ) {
        let normalizedWorkflowName = RepositoryNotificationSettings.normalizedWorkflowName(workflowName)
        updateRepositoryNotificationSettings(repositoryID: repositoryID) { settings in
            settings.workflowJobNameFiltersByWorkflowName[normalizedWorkflowName] = nil
        }
    }

    func workflowJobNameFilterSummary(
        repositoryID: String,
        workflowName: String
    ) -> String {
        let normalizedWorkflowName = RepositoryNotificationSettings.normalizedWorkflowName(workflowName)
        let filters = repositoryNotificationSettings(forRepositoryID: repositoryID)
            .workflowJobNameFiltersByWorkflowName[normalizedWorkflowName] ?? []

        guard !filters.isEmpty else {
            return "All jobs"
        }

        return "\(filters.count) selected"
    }

    private func syncPollingInterval() {
        guard !isUpdatingPollingIntervalText else {
            return
        }

        let trimmed = pollingIntervalText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let parsed = Int(trimmed) else {
            pollingIntervalValidationMessage = "Polling interval must be a whole number."
            return
        }

        let clamped = AppSettings.clampPollingInterval(parsed)
        pollingIntervalValidationMessage = parsed == clamped ? nil : "Polling interval must be between 15 and 900 seconds."

        if pollingIntervalText != String(clamped) {
            isUpdatingPollingIntervalText = true
            pollingIntervalText = String(clamped)
            isUpdatingPollingIntervalText = false
        }

        if store.settings.pollingIntervalSeconds != clamped {
            store.settings.pollingIntervalSeconds = clamped
        }
    }

    private func syncHideDockIcon() {
        if store.settings.hideDockIcon != hideDockIcon {
            store.settings.hideDockIcon = hideDockIcon
        }
    }

    private func syncStartAtLogin() {
        if store.settings.startAtLogin != startAtLogin {
            store.settings.startAtLogin = startAtLogin
        }
    }

    private func updateActionsInsightsSelection(
        mutate: (inout ActionsInsightsSelection) -> Void
    ) {
        var settings = store.settings
        settings.actionsInsightsSelection.repositoryID = actionsInsightsSelectedRepository?.normalizedLookupKey
        mutate(&settings.actionsInsightsSelection)
        if let repositoryID = settings.actionsInsightsSelection.repositoryID {
            settings.actionsInsightsSelectionsByRepositoryID[repositoryID] = settings.actionsInsightsSelection
        }
        store.settings = settings
    }

    private func repositoryNotificationSettings(
        forRepositoryID repositoryID: String
    ) -> RepositoryNotificationSettings {
        guard let repository = store.settings.observedRepositories.first(where: {
            $0.normalizedLookupKey == RepositoryNotificationSettings.normalizedRepositoryID(repositoryID)
        }) else {
            return RepositoryNotificationSettings(repositoryID: repositoryID)
        }

        return repositoryNotificationSettings(for: repository)
    }

    private func updateRepositoryNotificationSettings(
        repositoryID: String,
        mutate: (inout RepositoryNotificationSettings) -> Void
    ) {
        let normalizedRepositoryID = RepositoryNotificationSettings.normalizedRepositoryID(repositoryID)
        guard let repository = store.settings.observedRepositories.first(where: {
            $0.normalizedLookupKey == normalizedRepositoryID
        }) else {
            return
        }

        var settings = store.settings.effectiveNotificationSettings(for: repository)
        mutate(&settings)
        store.settings.updateNotificationSettings(settings)
    }

    private func loadWorkflowNames(repositoryID: String) {
        guard let repository = observedRepositories.first(where: { $0.normalizedLookupKey == repositoryID }) else {
            return
        }

        guard let workflowListService else {
            workflowListStatesByRepositoryID[repositoryID] = .failed("Sign in before loading repository workflows.")
            return
        }

        workflowListStatesByRepositoryID[repositoryID] = .loading

        let task = Task { @MainActor [workflowListService] in
            guard !Task.isCancelled else { return }
            do {
                let workflows = try await workflowListService.listWorkflows(repository: repository)
                guard !Task.isCancelled else { return }
                self.workflowListStatesByRepositoryID[repositoryID] = .loaded(workflows.map(\.name))
                self.workflowItemsByRepositoryID[repositoryID] = workflows
                self.workflowListTasksByRepositoryID[repositoryID] = nil
                self.advanceActionsInsightsCascade()
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled else { return }
                self.workflowListStatesByRepositoryID[repositoryID] = .failed(error.localizedDescription)
                self.workflowListTasksByRepositoryID[repositoryID] = nil
            }
        }

        workflowListTasksByRepositoryID[repositoryID] = task
    }

    private func loadWorkflowJobNames(
        repositoryID: String,
        workflow: ActionsWorkflowItem
    ) {
        let key = WorkflowJobKey(
            repositoryID: repositoryID,
            workflowName: workflow.name
        )

        guard let repository = observedRepositories.first(where: {
            $0.normalizedLookupKey == key.repositoryID
        }) else {
            return
        }

        guard let workflowJobListService else {
            workflowJobListStatesByKey[key] = .failed("Sign in before loading workflow jobs.")
            return
        }

        workflowJobListStatesByKey[key] = .loading

        let task = Task { @MainActor [workflowJobListService] in
            guard !Task.isCancelled else { return }
            do {
                let jobNames = try await workflowJobListService.listJobNames(
                    repository: repository,
                    workflow: workflow
                )
                guard !Task.isCancelled else { return }
                self.workflowJobListStatesByKey[key] = .loaded(jobNames)
                self.workflowJobListTasksByKey[key] = nil
                self.advanceActionsInsightsCascade()
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled else { return }
                self.workflowJobListStatesByKey[key] = .failed(error.localizedDescription)
                self.workflowJobListTasksByKey[key] = nil
            }
        }

        workflowJobListTasksByKey[key] = task
    }

}
