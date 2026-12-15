import Foundation
import XCTest
@testable import GHOrchestrator
import GHOrchestratorCore

@MainActor
final class MenuBarDashboardModelTests: XCTestCase {
    func testDiscoveredRepositoriesFilterLocallyAndRestoreFocusWithSortPreferences() async throws {
        let first = ObservedRepository(owner: "openai", name: "codex")
        let second = ObservedRepository(owner: "cli", name: "cli")
        let sections = [
            RepositorySection(repository: first, pullRequests: [pullRequest(number: 4)]),
            RepositorySection(repository: second, pullRequests: [pullRequest(number: 11, repository: second), pullRequest(number: 2, repository: second)])
        ]
        let storageURL = makeIsolatedStorageURL()
        let store = SettingsStore(storageURL: storageURL)
        let dataSource = RecordingFilterDashboardDataSource(sections: sections)
        let model = MenuBarDashboardModel(settingsStore: store, dataSource: dataSource, sleeper: RecordingSleeper(), authenticationState: .authenticated(username: "octocat"))
        await waitForLoadedState(on: model)
        XCTAssertEqual(model.availableRepositories, [second, first])
        store.settings.repositorySortOrder = .nameDescending
        guard case .loaded(let allSections) = model.contentState else { return XCTFail("Global results must load without configured repositories") }
        XCTAssertEqual(allSections.map(\.repository), [first, second])

        model.setFocusedRepositoryID(" CLI/CLI ")
        guard case .loaded(let filtered) = model.contentState else { return XCTFail("A discovered repository must be filterable") }
        XCTAssertEqual(filtered.map(\.repository), [second])
        XCTAssertEqual(filtered.first?.pullRequests.map(\.number), [2, 11])
        store.settings.pullRequestSortOrder = .createdNewestFirst
        guard case .loaded(let sorted) = model.contentState else { return XCTFail("Sorting must preserve the repository filter") }
        XCTAssertEqual(sorted.first?.pullRequests.map(\.number), [11, 2])
        let loads = await dataSource.recordedFilters()
        XCTAssertEqual(loads.count, 1, "Filtering and sorting loaded results must not issue another API request")

        let restoredStore = SettingsStore(storageURL: storageURL)
        let restoredSource = RecordingFilterDashboardDataSource(sections: sections)
        let restored = MenuBarDashboardModel(settingsStore: restoredStore, dataSource: restoredSource, sleeper: RecordingSleeper(), authenticationState: .authenticated(username: "octocat"))
        await waitForLoadedState(on: restored)
        XCTAssertEqual(restored.focusedRepositoryID, second.id)
        XCTAssertEqual(restoredStore.settings.pullRequestSortOrder, .createdNewestFirst)
        restored.setPullRequestScope(.reviewRequested)
        await restoredSource.waitForLoadCount(2)
        await waitForLoadedState(on: restored)
        XCTAssertEqual(restored.focusedRepositoryID, second.id)
        restored.setFocusedRepositoryID(nil)
        guard case .loaded(let cleared) = restored.contentState else { return XCTFail("Clearing focus must restore all repository groups") }
        XCTAssertEqual(cleared.map(\.repository), [first, second])
    }

    func testFailedCategorySwitchDoesNotShowPreviousCategoryUnderNewLabel() async throws {
        let sections = [RepositorySection(repository: ObservedRepository(owner: "openai", name: "codex"), pullRequests: [pullRequest(number: 1)])]
        let source = FailingAfterFirstLoadDashboardDataSource(firstSections: sections, errorMessage: "network unavailable")
        let model = MenuBarDashboardModel(settingsStore: SettingsStore(storageURL: makeIsolatedStorageURL()), dataSource: source, sleeper: RecordingSleeper(), authenticationState: .authenticated(username: "octocat"))
        await waitForLoadedState(on: model)
        model.setPullRequestScope(.reviewRequested)
        await waitForCommandFailure(on: model)
        XCTAssertEqual(model.contentState, .commandFailure("network unavailable"))
        XCTAssertFalse(model.areDashboardFiltersDisabled, "A failed category must allow the user to choose another category")
    }

    func testDashboardSelectionsSurviveVisibilityChangesAndRelaunch() async throws {
        let storageURL = makeIsolatedStorageURL()
        let store = SettingsStore(storageURL: storageURL)
        store.settings.observedRepositories = [
            ObservedRepository(owner: "openai", name: "codex"),
            ObservedRepository(owner: "swiftlang", name: "swift")
        ]
        let model = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: MockDashboardDataSource(sections: []),
            sleeper: RecordingSleeper()
        )
        model.setPullRequestScope(.reviewRequested)
        model.setFocusedRepositoryID(" SwiftLang/Swift ")
        store.settings.pullRequestSortOrder = .createdNewestFirst
        store.settings.repositorySortOrder = .teamDescending

        model.setMenuVisible(true)
        model.setMenuVisible(false)
        model.setAuthenticationState(.authenticated(username: "octocat"))
        model.setMenuVisible(true)
        XCTAssertEqual(model.pullRequestScope, .reviewRequested)
        XCTAssertEqual(model.focusedRepositoryID, "swiftlang/swift")

        let restoredStore = SettingsStore(storageURL: storageURL)
        let dataSource = RecordingFilterDashboardDataSource(sections: [])
        let restoredModel = MenuBarDashboardModel(
            settingsStore: restoredStore,
            dataSource: dataSource,
            sleeper: RecordingSleeper(),
            authenticationState: .authenticated(username: "octocat")
        )
        await dataSource.waitForLoadCount(1)
        XCTAssertEqual(restoredModel.pullRequestScope, .reviewRequested)
        XCTAssertEqual(restoredModel.focusedRepositoryID, "swiftlang/swift")
        XCTAssertEqual(restoredStore.settings.pullRequestSortOrder, .createdNewestFirst)
        XCTAssertEqual(restoredStore.settings.repositorySortOrder, .teamDescending)
        let filters = await dataSource.recordedFilters()
        XCTAssertEqual(filters.first, DashboardFilter(pullRequestScope: .reviewRequested, focusedRepositoryID: "swiftlang/swift"))

        restoredModel.setPullRequestScope(.mine)
        restoredModel.setFocusedRepositoryID(nil)
        let clearedStore = SettingsStore(storageURL: storageURL)
        let clearedModel = MenuBarDashboardModel(
            settingsStore: clearedStore,
            dataSource: MockDashboardDataSource(sections: []),
            sleeper: RecordingSleeper()
        )
        XCTAssertEqual(clearedModel.pullRequestScope, .mine)
        XCTAssertNil(clearedModel.focusedRepositoryID)
        XCTAssertEqual(clearedStore.settings.pullRequestSortOrder, .createdNewestFirst)
        XCTAssertEqual(clearedStore.settings.repositorySortOrder, .teamDescending)
    }

    func testRemovingFocusedRepositoryClearsSavedFilter() async throws {
        let storageURL = makeIsolatedStorageURL()
        let store = SettingsStore(storageURL: storageURL)
        store.settings.observedRepositories = [
            ObservedRepository(owner: "openai", name: "codex"),
            ObservedRepository(owner: "swiftlang", name: "swift")
        ]
        let dataSource = RecordingFilterDashboardDataSource(sections: [])
        let model = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: dataSource,
            sleeper: RecordingSleeper(),
            authenticationState: .authenticated(username: "octocat")
        )
        await dataSource.waitForLoadCount(1)
        model.setPullRequestScope(.reviewRequested)
        model.setFocusedRepositoryID("swiftlang/swift")
        await dataSource.waitForLoadCount(2)

        store.settings.observedRepositories.removeAll { $0.normalizedLookupKey == "swiftlang/swift" }
        let deadline = ContinuousClock.now.advanced(by: .seconds(2))
        while model.focusedRepositoryID != nil && ContinuousClock.now < deadline {
            try await Task.sleep(for: .milliseconds(5))
        }
        XCTAssertNil(model.focusedRepositoryID)
        let restoredStore = SettingsStore(storageURL: storageURL)
        XCTAssertNil(restoredStore.settings.dashboardFocusedRepositoryID)
        XCTAssertEqual(restoredStore.settings.dashboardPullRequestScope, .reviewRequested)
        await dataSource.waitForLoadCount(3)
        let filters = await dataSource.recordedFilters()
        XCTAssertEqual(filters.last, DashboardFilter(pullRequestScope: .reviewRequested))
    }

    func testSortPreferenceImmediatelyReordersLoadedContentWithoutRefresh() {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        let model = MenuBarDashboardModel(settingsStore: store, dataSource: MockDashboardDataSource(sections: []), sleeper: RecordingSleeper())
        let repository = ObservedRepository(owner: "example", name: "repo")
        let items = [(90, "Alpha", 100.0), (2, "Zebra", 200.0)].map { number, title, created in
            PullRequestItem(repository: repository, number: number, title: title, url: URL(string: "https://github.com/example/repo/pull/\(number)")!, isDraft: false, createdAt: Date(timeIntervalSince1970: created), updatedAt: .now, reviewStatus: .none, unresolvedReviewThreadCount: 0, checkRollupState: .none)
        }
        let loadedState = MenuBarDashboardModel.State.loaded([RepositorySection(repository: repository, pullRequests: items)])
        model.state = loadedState
        for (order, expected) in [(PullRequestSortOrder.createdNewestFirst, [2, 90]), (.title, [90, 2]), (.createdOldestFirst, [90, 2])] {
            store.settings.pullRequestSortOrder = order
            guard case .loaded(let sections) = model.contentState else { return XCTFail("Sorting must retain loaded content") }
            XCTAssertEqual(sections.first?.pullRequests.map(\.number), expected)
            XCTAssertEqual(model.state, loadedState, "Sorting must not start a network refresh")
        }
    }

    func testHiddenDashboardLoadsSectionsWhenRepositoriesAreConfigured() async throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(
            observedRepositories: [ObservedRepository(owner: "openai", name: "codex")]
        )

        let sections = [
            RepositorySection(
                repository: ObservedRepository(owner: "openai", name: "codex"),
                pullRequests: [
                    pullRequest(number: 1)
                ]
            )
        ]
        let model = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: MockDashboardDataSource(sections: sections),
            sleeper: RecordingSleeper(),
            authenticationState: .authenticated(username: "octocat")
        )

        await waitForLoadedState(on: model)

        XCTAssertEqual(model.state, .loaded(sections))
        XCTAssertEqual(model.authenticationState, .authenticated(username: "octocat"))
    }

    func testEmptyRepositoryListStillLoadsGlobalCategoryWhenAuthenticated() async throws {
        let sections = [RepositorySection(repository: ObservedRepository(owner: "openai", name: "codex"), pullRequests: [pullRequest(number: 1)])]
        let model = MenuBarDashboardModel(
            settingsStore: SettingsStore(storageURL: makeIsolatedStorageURL()),
            dataSource: MockDashboardDataSource(sections: sections),
            sleeper: RecordingSleeper(),
            authenticationState: .authenticated(username: "octocat")
        )

        await waitForLoadedState(on: model)
        XCTAssertEqual(model.state, .loaded(sections))
    }

    func testPollingUsesConfiguredIntervalAndRestartsWhenSettingsChange() async throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(
            observedRepositories: [ObservedRepository(owner: "openai", name: "codex")],
            pollingIntervalSeconds: 60
        )

        let sleeper = RecordingSleeper()
        let model = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: MockDashboardDataSource(sections: []),
            sleeper: sleeper,
            authenticationState: .authenticated(username: "octocat")
        )

        await waitForDurations(count: 1, sleeper: sleeper)

        store.settings.pollingIntervalSeconds = 120
        await waitForDurations(count: 2, sleeper: sleeper)

        let durations = await sleeper.recordedDurations
        XCTAssertEqual(durations.map { $0.components.seconds }, [60, 120])
        XCTAssertFalse(model.isMenuVisible)
    }

    func testShowingMenuKeepsInFlightRefreshRunning() async throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(
            observedRepositories: [ObservedRepository(owner: "openai", name: "codex")]
        )

        let expectedSections = [
            RepositorySection(
                repository: ObservedRepository(owner: "openai", name: "codex"),
                pullRequests: [pullRequest(number: 1)]
            )
        ]
        let dataSource = DelayedDashboardDataSource(sections: expectedSections)
        let model = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: dataSource,
            sleeper: RecordingSleeper(),
            authenticationState: .authenticated(username: "octocat")
        )

        await dataSource.waitUntilLoadStarts()

        model.setMenuVisible(true)
        await dataSource.finishLoading()
        await waitForLoadedState(on: model)

        XCTAssertTrue(model.isMenuVisible)
        XCTAssertEqual(model.state, .loaded(expectedSections))
    }

    func testShowingMenuDoesNotTriggerAdditionalRefresh() async throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(
            observedRepositories: [ObservedRepository(owner: "openai", name: "codex")]
        )

        let dataSource = CountingDashboardDataSource(sections: [])
        let model = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: dataSource,
            sleeper: RecordingSleeper(),
            authenticationState: .authenticated(username: "octocat")
        )

        await dataSource.waitForLoadCount(1)
        model.setMenuVisible(true)
        await Task.yield()

        let loadCount = await dataSource.currentLoadCount()
        XCTAssertEqual(loadCount, 1)
    }

    func testVisibleDashboardContinuesPolling() async throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(
            observedRepositories: [ObservedRepository(owner: "openai", name: "codex")]
        )

        let dataSource = CountingDashboardDataSource(sections: [])
        let sleeper = ResumableSleeper()
        let model = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: dataSource,
            sleeper: sleeper,
            authenticationState: .authenticated(username: "octocat")
        )

        await dataSource.waitForLoadCount(1)
        model.setMenuVisible(true)
        await sleeper.finishNextSleep()
        await dataSource.waitForLoadCount(2)

        XCTAssertTrue(model.isMenuVisible)
    }

    func testVisibleDashboardRestartsPollingWhenSettingsChange() async throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(
            observedRepositories: [ObservedRepository(owner: "openai", name: "codex")],
            pollingIntervalSeconds: 60
        )

        let sleeper = RecordingSleeper()
        let model = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: CountingDashboardDataSource(sections: []),
            sleeper: sleeper,
            authenticationState: .authenticated(username: "octocat")
        )

        await waitForDurations(count: 1, sleeper: sleeper)
        model.setMenuVisible(true)
        store.settings.pollingIntervalSeconds = 120
        await waitForDurations(count: 2, sleeper: sleeper)

        let durations = await sleeper.recordedDurations
        XCTAssertEqual(durations.map { $0.components.seconds }, [60, 120])
        XCTAssertTrue(model.isMenuVisible)
    }

    func testCategoryRefreshesWhileRepositoryFocusFiltersLocally() async throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(
            observedRepositories: [
                ObservedRepository(owner: "openai", name: "codex"),
                ObservedRepository(owner: "swiftlang", name: "swift")
            ]
        )

        let dataSource = RecordingFilterDashboardDataSource(sections: [])
        let model = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: dataSource,
            sleeper: RecordingSleeper(),
            authenticationState: .authenticated(username: "octocat")
        )

        await dataSource.waitForLoadCount(1)

        model.setPullRequestScope(.reviewRequested)
        await dataSource.waitForLoadCount(2)

        model.toggleRepositoryCollapsed(repositoryID: "swiftlang/swift")
        XCTAssertEqual(model.collapsedRepositoryIDs, ["swiftlang/swift"])

        model.setFocusedRepositoryID(" swiftlang/swift ")
        let filters = await dataSource.recordedFilters()
        XCTAssertEqual(filters.map(\.pullRequestScope), [.mine, .reviewRequested])
        XCTAssertEqual(filters.map(\.focusedRepositoryID), [nil, nil])
        XCTAssertEqual(model.focusedRepositoryID, "swiftlang/swift")
        XCTAssertTrue(model.collapsedRepositoryIDs.isEmpty)
    }

    func testChangingDashboardFiltersIgnoresUnknownFocusedRepository() async throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(
            observedRepositories: [
                ObservedRepository(owner: "openai", name: "codex")
            ]
        )

        let dataSource = RecordingFilterDashboardDataSource(sections: [])
        let model = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: dataSource,
            sleeper: RecordingSleeper(),
            authenticationState: .authenticated(username: "octocat")
        )

        await dataSource.waitForLoadCount(1)

        model.setFocusedRepositoryID("swiftlang/swift")
        await Task.yield()

        let filters = await dataSource.recordedFilters()
        XCTAssertEqual(filters.count, 1)
        XCTAssertNil(model.focusedRepositoryID)
    }

    func testOnlyOnePullRequestDetailBubbleCanBeExpandedAtATime() {
        let model = MenuBarDashboardModel(
            settingsStore: SettingsStore(storageURL: makeIsolatedStorageURL()),
            dataSource: MockDashboardDataSource(sections: []),
            sleeper: RecordingSleeper(),
            authenticationState: .signedOut
        )

        model.toggleChecksExpansion(for: "openai/codex#1")
        XCTAssertEqual(model.expandedChecksPullRequestIDs, ["openai/codex#1"])
        XCTAssertTrue(model.expandedCommentPullRequestIDs.isEmpty)

        model.toggleCommentsExpansion(for: "openai/codex#2")
        XCTAssertTrue(model.expandedChecksPullRequestIDs.isEmpty)
        XCTAssertEqual(model.expandedCommentPullRequestIDs, ["openai/codex#2"])

        model.toggleChecksExpansion(for: "swiftlang/swift#3")
        XCTAssertEqual(model.expandedChecksPullRequestIDs, ["swiftlang/swift#3"])
        XCTAssertTrue(model.expandedCommentPullRequestIDs.isEmpty)

        model.toggleChecksExpansion(for: "swiftlang/swift#3")
        XCTAssertTrue(model.expandedChecksPullRequestIDs.isEmpty)
    }

    func testRepositoryCollapseStateTogglesByRepositoryID() {
        let model = MenuBarDashboardModel(
            settingsStore: SettingsStore(storageURL: makeIsolatedStorageURL()),
            dataSource: MockDashboardDataSource(sections: []),
            sleeper: RecordingSleeper(),
            authenticationState: .signedOut
        )

        model.toggleRepositoryCollapsed(repositoryID: " OpenAI/Codex ")
        XCTAssertEqual(model.collapsedRepositoryIDs, ["openai/codex"])

        model.toggleRepositoryCollapsed(repositoryID: "openai/codex")
        XCTAssertTrue(model.collapsedRepositoryIDs.isEmpty)
    }

    func testServiceRecoveryAndCancellationKeepTheLatestAppliedSnapshot() throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings.dashboardPullRequestScope = .mine
        let driver = DashboardUpdateFixture()
        let model = MenuBarDashboardModel(
            settingsStore: store, refreshScheduler: driver, authenticationState: .authenticated(username: "first")
        )
        let repository = ObservedRepository(owner: "openai", name: "codex")
        let first = [RepositorySection(repository: repository, pullRequests: [pullRequest(number: 1)])]
        let latest = [RepositorySection(repository: repository, pullRequests: [pullRequest(number: 2)])]

        driver.onUpdate?(.serviceConnection(.connecting))
        XCTAssertEqual(model.serviceConnection, .connecting)
        XCTAssertEqual(model.contentState, .idle)
        XCTAssertNil(model.lastRefreshedAt)
        driver.onUpdate?(.failed("The connection could not prepare the dashboard."))
        XCTAssertEqual(model.contentState, .commandFailure("The connection could not prepare the dashboard."))
        XCTAssertNil(model.serviceConnection)

        driver.onUpdate?(.serviceConnection(.connecting))
        driver.onUpdate?(.serviceConnection(nil))
        driver.onUpdate?(.loading)
        driver.onUpdate?(.loaded(.init(sections: first), scope: .mine))
        driver.onUpdate?(.loading)
        driver.onUpdate?(.loaded(.init(sections: latest), scope: .mine))
        let refreshed = try XCTUnwrap(model.lastRefreshedAt)

        driver.onUpdate?(.cancelled)
        driver.onUpdate?(.serviceConnection(.reconnecting))
        XCTAssertEqual(model.serviceConnection, .reconnecting)
        XCTAssertEqual(model.contentState, .loaded(latest))
        XCTAssertEqual(model.lastRefreshedAt, refreshed)
        driver.onUpdate?(.failed("The listing could not be updated."))
        XCTAssertNil(model.serviceConnection)
        XCTAssertEqual(model.contentState, .loaded(latest))
        XCTAssertEqual(model.lastRefreshedAt, refreshed)

        model.setAuthenticationState(.authenticated(username: "second"))
        XCTAssertEqual(model.contentState, .idle)
        XCTAssertNil(model.serviceConnection)
        XCTAssertNil(model.lastRefreshedAt)
        model.setAuthenticationState(.signedOut)
        XCTAssertEqual(model.contentState, .signedOut)
    }

    func testRefreshKeepsLoadedContentVisibleWhileLoading() async throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(
            observedRepositories: [ObservedRepository(owner: "openai", name: "codex")]
        )

        let initialSections = [
            RepositorySection(
                repository: ObservedRepository(owner: "openai", name: "codex"),
                pullRequests: [pullRequest(number: 1)]
            )
        ]
        let dataSource = SequencedDashboardDataSource(
            firstSections: initialSections,
            subsequentSections: []
        )
        let model = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: dataSource,
            sleeper: RecordingSleeper(),
            authenticationState: .authenticated(username: "octocat")
        )

        await waitForLoadedState(on: model)
        model.refresh()
        await dataSource.waitForLoadCount(2)

        XCTAssertTrue(model.isRefreshing)
        XCTAssertEqual(model.contentState, .loaded(initialSections))
    }

    func testRefreshFailurePreservesLoadedContentAndDisablesFilters() async throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(
            observedRepositories: [ObservedRepository(owner: "openai", name: "codex")]
        )

        let initialSections = [
            RepositorySection(
                repository: ObservedRepository(owner: "openai", name: "codex"),
                pullRequests: [pullRequest(number: 1)]
            )
        ]
        let dataSource = FailingAfterFirstLoadDashboardDataSource(
            firstSections: initialSections,
            errorMessage: "API rate limit exceeded for user ID 472467."
        )
        let model = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: dataSource,
            sleeper: RecordingSleeper(),
            authenticationState: .authenticated(username: "octocat")
        )

        await waitForLoadedState(on: model)

        model.refresh()
        await dataSource.waitForLoadCount(2)
        await waitForRefreshWarning(on: model)

        XCTAssertEqual(model.state, .loaded(initialSections))
        XCTAssertEqual(model.contentState, .loaded(initialSections))
        XCTAssertEqual(model.refreshWarningMessage, "API rate limit exceeded for user ID 472467.")
        XCTAssertTrue(model.areDashboardFiltersDisabled)
    }

    func testHiddenPollingSkipsRefreshWhenPreviousRefreshIsStillRunning() async throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(
            observedRepositories: [ObservedRepository(owner: "openai", name: "codex")]
        )

        let dataSource = DelayedDashboardDataSource(sections: [])
        let sleeper = ResumableSleeper()
        let model = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: dataSource,
            sleeper: sleeper,
            authenticationState: .authenticated(username: "octocat")
        )

        await dataSource.waitUntilLoadStarts()
        await sleeper.finishNextSleep()
        await Task.yield()

        let loadCount = await dataSource.currentLoadCount()
        XCTAssertEqual(loadCount, 1)
        XCTAssertTrue(model.isRefreshing)

        await dataSource.finishLoading()
    }

    func testAuthenticationStateAndCommandFailureTransitions() async throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(
            observedRepositories: [ObservedRepository(owner: "openai", name: "codex")]
        )

        let notConfiguredModel = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: MockDashboardDataSource(sections: []),
            sleeper: RecordingSleeper(),
            authenticationState: .notConfigured
        )
        XCTAssertEqual(notConfiguredModel.state, .notConfigured)

        let signedOutModel = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: MockDashboardDataSource(sections: []),
            sleeper: RecordingSleeper(),
            authenticationState: .signedOut
        )
        XCTAssertEqual(signedOutModel.state, .signedOut)

        let authorizingModel = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: MockDashboardDataSource(sections: []),
            sleeper: RecordingSleeper(),
            authenticationState: .authorizing(userCode: "WDJB-MJHT", verificationURI: URL(string: "https://github.com/login/device")!)
        )
        XCTAssertEqual(authorizingModel.state, .authorizing)

        let authFailureModel = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: MockDashboardDataSource(sections: []),
            sleeper: RecordingSleeper(),
            authenticationState: .authFailure(message: "bad callback")
        )
        XCTAssertEqual(authFailureModel.state, .authFailure("bad callback"))

        let failingModel = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: FailingDashboardDataSource(),
            sleeper: RecordingSleeper(),
            authenticationState: .authenticated(username: "octocat")
        )
        await waitForCommandFailure(on: failingModel)

        if case .commandFailure(let message) = failingModel.state {
            XCTAssertTrue(message.contains("synthetic failure"))
            XCTAssertEqual(failingModel.refreshWarningMessage, "synthetic failure")
            XCTAssertFalse(failingModel.areDashboardFiltersDisabled, "A failed global category must allow another category to be selected")
        } else {
            XCTFail("Expected command failure state")
        }
    }

    func testEquivalentManualAndTimerRefreshesShareTheInFlightRead() async throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        let item = pullRequest(number: 7)
        let sections = [RepositorySection(repository: item.repository, pullRequests: [item])]
        let source = DelayedDashboardDataSource(sections: sections)
        let sleeper = ResumableSleeper()
        let model = MenuBarDashboardModel(
            settingsStore: store, dataSource: source, sleeper: sleeper,
            authenticationState: .authenticated(username: "octocat")
        )
        await source.waitUntilLoadStarts()

        model.refresh()
        model.setMenuVisible(true)
        await sleeper.finishNextSleep()
        await sleeper.waitForNextSleep()
        model.refresh()
        let inFlightCount = await source.currentLoadCount()
        XCTAssertEqual(inFlightCount, 1)

        await source.finishLoading()
        await waitForLoadedState(on: model)
        XCTAssertEqual(model.state, .loaded(sections))
        model.setAuthenticationState(.signedOut)
        await sleeper.finishNextSleep()
    }

    func testRemovingAndRestoringTheObservedScopeDiscardsAnInFlightListing() async throws {
        let repository = ObservedRepository(owner: "openai", name: "codex")
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(observedRepositories: [repository], dashboardPullRequestScope: .all)
        let source = ScopedDashboardDataSource()
        let model = MenuBarDashboardModel(
            settingsStore: store, dataSource: source, sleeper: RecordingSleeper(),
            authenticationState: .authenticated(username: "octocat")
        )
        try await source.waitForReads(1)

        store.settings.observedRepositories = []
        store.settings.observedRepositories = [repository]
        try await source.waitForReads(2)
        let fresh = RepositorySection(repository: repository, pullRequests: [pullRequest(number: 8)])
        await source.finishRead(1, sections: [fresh])
        await waitForLoadedState(on: model)
        let retired = RepositorySection(repository: repository, pullRequests: [pullRequest(number: 7)])
        await source.finishRead(0, sections: [retired])

        XCTAssertEqual(model.contentState, .loaded([fresh]))
    }

    func testCategoryChangesInOneTurnKeepTheLatestListingInLoadingState() async throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        let source = ScopedDashboardDataSource()
        let model = MenuBarDashboardModel(
            settingsStore: store, dataSource: source, sleeper: RecordingSleeper(),
            authenticationState: .authenticated(username: "octocat")
        )
        try await source.waitForReads(1)

        model.setPullRequestScope(.reviewRequested)
        model.setPullRequestScope(.all)
        try await source.waitForReads(2)
        XCTAssertTrue(model.isRefreshing)
        let item = pullRequest(number: 7)
        let sections = [RepositorySection(repository: item.repository, pullRequests: [item])]
        await source.finishRead(1, sections: sections)
        await waitForLoadedState(on: model)
        await source.finishRead(0, sections: [])

        XCTAssertEqual(model.contentState, .loaded(sections))
    }

    func testRetryWorkflowJobRefreshesLoadedContentOnSuccess() async throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(
            observedRepositories: [ObservedRepository(owner: "openai", name: "codex")]
        )

        let sections = [
            RepositorySection(
                repository: ObservedRepository(owner: "openai", name: "codex"),
                pullRequests: [pullRequestWithFailedJob(number: 7)]
            )
        ]
        let dataSource = RetryableDashboardDataSource(sections: sections)
        let model = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: dataSource,
            sleeper: RecordingSleeper(),
            authenticationState: .authenticated(username: "octocat")
        )

        await waitForLoadedState(on: model)
        model.retryWorkflowJob(
            repository: ObservedRepository(owner: "openai", name: "codex"),
            jobID: 700
        )

        XCTAssertTrue(model.isRetryingJob(700))
        await dataSource.waitForRerunCount(1)
        await waitForLoadCount(2, dataSource: dataSource)

        XCTAssertFalse(model.isRetryingJob(700))
        XCTAssertNil(model.retryErrorMessage(for: 700))

        let rerunRequests = await dataSource.recordedRerunRequests()
        XCTAssertEqual(rerunRequests.count, 1)
        XCTAssertEqual(rerunRequests[0].repository, ObservedRepository(owner: "openai", name: "codex"))
        XCTAssertEqual(rerunRequests[0].jobID, 700)
    }

    func testRetryWorkflowJobStoresInlineErrorWithoutReplacingLoadedState() async throws {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(
            observedRepositories: [ObservedRepository(owner: "openai", name: "codex")]
        )

        let sections = [
            RepositorySection(
                repository: ObservedRepository(owner: "openai", name: "codex"),
                pullRequests: [pullRequestWithFailedJob(number: 9)]
            )
        ]
        let dataSource = RetryableDashboardDataSource(
            sections: sections,
            rerunError: ActionsJobRetryError.rerunFailed(
                repository: ObservedRepository(owner: "openai", name: "codex"),
                jobID: 900,
                message: "GitHub denied the retry request."
            )
        )
        let model = MenuBarDashboardModel(
            settingsStore: store,
            dataSource: dataSource,
            sleeper: RecordingSleeper(),
            authenticationState: .authenticated(username: "octocat")
        )

        await waitForLoadedState(on: model)
        model.retryWorkflowJob(
            repository: ObservedRepository(owner: "openai", name: "codex"),
            jobID: 900
        )

        await waitForRetryError(jobID: 900, on: model)

        XCTAssertFalse(model.isRetryingJob(900))
        XCTAssertEqual(model.retryErrorMessage(for: 900), "Failed to retry Actions job for openai/codex: GitHub denied the retry request.")
        XCTAssertEqual(model.state, .loaded(sections))
    }

    private func waitForLoadedState(on model: MenuBarDashboardModel) async {
        for _ in 0..<50 {
            if case .loaded = model.state {
                return
            }
            await Task.yield()
        }

        XCTFail("Timed out waiting for loaded state")
    }

    private func waitForCommandFailure(on model: MenuBarDashboardModel) async {
        let deadline = ContinuousClock.now.advanced(by: .seconds(2))
        while ContinuousClock.now < deadline {
            if case .commandFailure = model.state {
                return
            }
            try? await Task.sleep(for: .milliseconds(5))
        }

        XCTFail("Timed out waiting for command failure state")
    }

    private func waitForDurations(count: Int, sleeper: RecordingSleeper) async {
        for _ in 0..<50 {
            if await sleeper.recordedDurations.count >= count {
                return
            }
            await Task.yield()
        }

        XCTFail("Timed out waiting for recorded sleep durations")
    }

    private func waitForLoadCount(
        _ count: Int,
        dataSource: RetryableDashboardDataSource
    ) async {
        for _ in 0..<50 {
            if await dataSource.currentLoadCount() >= count {
                return
            }
            await Task.yield()
        }

        XCTFail("Timed out waiting for expected load count")
    }

    private func waitForRetryError(
        jobID: Int,
        on model: MenuBarDashboardModel
    ) async {
        for _ in 0..<50 {
            if model.retryErrorMessage(for: jobID) != nil {
                return
            }
            await Task.yield()
        }

        XCTFail("Timed out waiting for retry error")
    }

    private func waitForRefreshWarning(on model: MenuBarDashboardModel) async {
        for _ in 0..<50 {
            if model.refreshWarningMessage != nil {
                return
            }
            await Task.yield()
        }

        XCTFail("Timed out waiting for refresh warning")
    }

    private func makeIsolatedStorageURL() -> URL {
        let rootURL = FileManager.default.temporaryDirectory
            .appendingPathComponent("GHOrchestrator.MenuBarDashboardModelTests.\(UUID().uuidString)", isDirectory: true)
        let storageURL = rootURL
            .appendingPathComponent("Application Support", isDirectory: true)
            .appendingPathComponent("GHOrchestrator", isDirectory: true)
            .appendingPathComponent("settings.json", isDirectory: false)

        addTeardownBlock {
            try? FileManager.default.removeItem(at: rootURL)
        }

        return storageURL
    }
}

private func pullRequest(number: Int, repository: ObservedRepository = ObservedRepository(owner: "openai", name: "codex")) -> PullRequestItem {
    PullRequestItem(
        repository: repository,
        number: number,
        title: "PR #\(number)",
        url: URL(string: "https://github.com/\(repository.fullName)/pull/\(number)")!,
        isDraft: false,
        updatedAt: Date(timeIntervalSince1970: 1_700_000_000 + Double(number)),
        reviewStatus: .approved,
        unresolvedReviewThreadCount: 0,
        checkRollupState: .passing
    )
}

private func pullRequestWithFailedJob(number: Int) -> PullRequestItem {
    PullRequestItem(
        repository: ObservedRepository(owner: "openai", name: "codex"),
        number: number,
        title: "PR #\(number)",
        url: URL(string: "https://github.com/openai/codex/pull/\(number)")!,
        isDraft: false,
        updatedAt: Date(timeIntervalSince1970: 1_700_000_000 + Double(number)),
        reviewStatus: .approved,
        unresolvedReviewThreadCount: 0,
        checkRollupState: .failing,
        workflowRuns: [
            WorkflowRunItem(
                id: number * 10,
                name: "CI",
                status: "completed",
                conclusion: "failure",
                detailsURL: URL(string: "https://github.com/openai/codex/actions/runs/\(number * 10)")!,
                jobs: [
                    ActionJobItem(
                        id: number * 100,
                        name: "Build",
                        status: "completed",
                        conclusion: "failure",
                        detailsURL: URL(string: "https://github.com/openai/codex/actions/runs/\(number * 10)/job/\(number * 100)")!,
                        steps: [
                            ActionStepItem(
                                number: 1,
                                name: "Checkout",
                                status: "completed",
                                conclusion: "success",
                                detailsURL: URL(string: "https://github.com/openai/codex/actions/runs/\(number * 10)/job/\(number * 100)#step:1:1")!
                            ),
                            ActionStepItem(
                                number: 2,
                                name: "Test",
                                status: "completed",
                                conclusion: "failure",
                                detailsURL: URL(string: "https://github.com/openai/codex/actions/runs/\(number * 10)/job/\(number * 100)#step:2:1")!
                            )
                        ]
                    )
                ]
            )
        ]
    )
}

@MainActor
final class DashboardUpdateFixture: DashboardRefreshDriving {
    let dataSource: any DashboardDataSource = MockDashboardDataSource(sections: [])
    var onUpdate: (@MainActor (DashboardRefreshScheduler.Update) -> Void)?

    nonisolated func authenticationWillChange() {}
    nonisolated func settingsDidChange(from old: AppSettings, to new: AppSettings) {}
    func applySettings(_ settings: AppSettings) {}
    func setAuthenticationState(_ state: GitHubAuthenticationState, settings: AppSettings, onChange: () -> Void) {
        onChange()
    }
    func refresh(settings: AppSettings, afterMutation: Bool) {}
}

struct MockDashboardDataSource: DashboardDataSource {
    let sections: [RepositorySection]

    func loadDashboard(
        for _: AppSettings,
        filter _: DashboardFilter
    ) async throws -> DashboardRefreshResult {
        DashboardRefreshResult(sections: sections)
    }

    func rerunWorkflowJob(
        repository _: ObservedRepository,
        jobID _: Int
    ) async throws {}
}

private actor CountingDashboardDataSource: DashboardDataSource {
    let sections: [RepositorySection]
    private(set) var loadCount = 0

    init(sections: [RepositorySection]) {
        self.sections = sections
    }

    func loadDashboard(
        for _: AppSettings,
        filter _: DashboardFilter
    ) async throws -> DashboardRefreshResult {
        loadCount += 1
        return DashboardRefreshResult(sections: sections)
    }

    func rerunWorkflowJob(
        repository _: ObservedRepository,
        jobID _: Int
    ) async throws {}

    func waitForLoadCount(_ expectedCount: Int) async {
        while loadCount < expectedCount {
            await Task.yield()
        }
    }

    func currentLoadCount() -> Int {
        loadCount
    }
}

private actor RecordingFilterDashboardDataSource: DashboardDataSource {
    let sections: [RepositorySection]
    private(set) var filters: [DashboardFilter] = []

    init(sections: [RepositorySection]) {
        self.sections = sections
    }

    func loadDashboard(
        for _: AppSettings,
        filter: DashboardFilter
    ) async throws -> DashboardRefreshResult {
        filters.append(filter)
        return DashboardRefreshResult(sections: sections)
    }

    func rerunWorkflowJob(
        repository _: ObservedRepository,
        jobID _: Int
    ) async throws {}

    func waitForLoadCount(_ expectedCount: Int) async {
        while filters.count < expectedCount {
            await Task.yield()
        }
    }

    func recordedFilters() -> [DashboardFilter] {
        filters
    }
}

private actor SequencedDashboardDataSource: DashboardDataSource {
    let firstSections: [RepositorySection]
    let subsequentSections: [RepositorySection]
    private(set) var loadCount = 0

    init(firstSections: [RepositorySection], subsequentSections: [RepositorySection]) {
        self.firstSections = firstSections
        self.subsequentSections = subsequentSections
    }

    func loadDashboard(
        for _: AppSettings,
        filter _: DashboardFilter
    ) async throws -> DashboardRefreshResult {
        loadCount += 1

        if loadCount == 1 {
            return DashboardRefreshResult(sections: firstSections)
        }

        try await Task.sleep(for: .seconds(10))
        return DashboardRefreshResult(sections: subsequentSections)
    }

    func rerunWorkflowJob(
        repository _: ObservedRepository,
        jobID _: Int
    ) async throws {}

    func waitForLoadCount(_ expectedCount: Int) async {
        while loadCount < expectedCount {
            await Task.yield()
        }
    }
}

private actor FailingAfterFirstLoadDashboardDataSource: DashboardDataSource {
    struct SyntheticError: LocalizedError {
        let message: String

        var errorDescription: String? { message }
    }

    let firstSections: [RepositorySection]
    let errorMessage: String
    private(set) var loadCount = 0

    init(firstSections: [RepositorySection], errorMessage: String) {
        self.firstSections = firstSections
        self.errorMessage = errorMessage
    }

    func loadDashboard(
        for _: AppSettings,
        filter _: DashboardFilter
    ) async throws -> DashboardRefreshResult {
        loadCount += 1

        if loadCount == 1 {
            return DashboardRefreshResult(sections: firstSections)
        }

        throw SyntheticError(message: errorMessage)
    }

    func rerunWorkflowJob(
        repository _: ObservedRepository,
        jobID _: Int
    ) async throws {}

    func waitForLoadCount(_ expectedCount: Int) async {
        while loadCount < expectedCount {
            await Task.yield()
        }
    }
}

private struct FailingDashboardDataSource: DashboardDataSource {
    func loadDashboard(
        for _: AppSettings,
        filter _: DashboardFilter
    ) async throws -> DashboardRefreshResult {
        struct SyntheticError: LocalizedError {
            var errorDescription: String? { "synthetic failure" }
        }

        throw SyntheticError()
    }

    func rerunWorkflowJob(
        repository _: ObservedRepository,
        jobID _: Int
    ) async throws {}
}

private actor RecordingSleeper: DashboardSleepProviding {
    private(set) var recordedDurations: [Duration] = []

    func sleep(for duration: Duration) async throws {
        recordedDurations.append(duration)
        throw CancellationError()
    }
}

private actor ResumableSleeper: DashboardSleepProviding {
    private var continuations: [CheckedContinuation<Void, any Error>] = []

    func sleep(for _: Duration) async throws {
        try await withCheckedThrowingContinuation { continuation in
            continuations.append(continuation)
        }
    }

    func finishNextSleep() async {
        await waitForNextSleep()
        continuations.removeFirst().resume()
    }

    func waitForNextSleep() async {
        while continuations.isEmpty {
            await Task.yield()
        }
    }
}

private actor ScopedDashboardDataSource: DashboardDataSource {
    private var reads: [CheckedContinuation<DashboardRefreshResult, Never>?] = []

    func loadDashboard(for _: AppSettings, filter _: DashboardFilter) async throws -> DashboardRefreshResult {
        await withCheckedContinuation { reads.append($0) }
    }

    func finishRead(_ index: Int, sections: [RepositorySection]) {
        reads[index]?.resume(returning: DashboardRefreshResult(sections: sections))
        reads[index] = nil
    }

    func waitForReads(_ count: Int) async throws {
        let deadline = ContinuousClock.now + .seconds(5)
        while reads.count < count {
            guard ContinuousClock.now < deadline else { throw URLError(.timedOut) }
            try await Task.sleep(for: .milliseconds(5))
        }
    }
}

private actor DelayedDashboardDataSource: DashboardDataSource {
    let sections: [RepositorySection]
    private(set) var didStartLoading = false
    private(set) var loadCount = 0
    private var continuation: CheckedContinuation<Void, Never>?

    init(sections: [RepositorySection]) {
        self.sections = sections
    }

    func loadDashboard(
        for _: AppSettings,
        filter _: DashboardFilter
    ) async throws -> DashboardRefreshResult {
        loadCount += 1
        didStartLoading = true
        await withCheckedContinuation { continuation in
            self.continuation = continuation
        }
        return DashboardRefreshResult(sections: sections)
    }

    func rerunWorkflowJob(
        repository _: ObservedRepository,
        jobID _: Int
    ) async throws {}

    func waitUntilLoadStarts() async {
        while !didStartLoading {
            await Task.yield()
        }
    }

    func finishLoading() {
        continuation?.resume()
        continuation = nil
    }

    func currentLoadCount() -> Int {
        loadCount
    }
}

private actor RetryableDashboardDataSource: DashboardDataSource {
    struct RerunRequest: Equatable {
        let repository: ObservedRepository
        let jobID: Int
    }

    let sections: [RepositorySection]
    let rerunError: (any Error & Sendable)?

    private(set) var loadCount = 0
    private(set) var rerunRequests: [RerunRequest] = []

    init(
        sections: [RepositorySection],
        rerunError: (any Error & Sendable)? = nil
    ) {
        self.sections = sections
        self.rerunError = rerunError
    }

    func loadDashboard(
        for _: AppSettings,
        filter _: DashboardFilter
    ) async throws -> DashboardRefreshResult {
        loadCount += 1
        return DashboardRefreshResult(sections: sections)
    }

    func rerunWorkflowJob(
        repository: ObservedRepository,
        jobID: Int
    ) async throws {
        rerunRequests.append(RerunRequest(repository: repository, jobID: jobID))

        if let rerunError {
            throw rerunError
        }
    }

    func waitForRerunCount(_ expectedCount: Int) async {
        while rerunRequests.count < expectedCount {
            await Task.yield()
        }
    }

    func recordedRerunRequests() -> [RerunRequest] {
        rerunRequests
    }

    func currentLoadCount() -> Int {
        loadCount
    }
}
