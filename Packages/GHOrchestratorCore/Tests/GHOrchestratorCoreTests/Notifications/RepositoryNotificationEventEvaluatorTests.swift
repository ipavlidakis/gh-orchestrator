import XCTest
@testable import GHOrchestratorCore

final class RepositoryNotificationEventEvaluatorTests: XCTestCase {
    private let evaluator = RepositoryNotificationEventEvaluator()
    private let repository = ObservedRepository(owner: "openai", name: "codex")

    func testFirstBaselineEmitsNoEvents() {
        let current = [
            pullRequest(reviewStatus: .approved)
        ]

        let evaluation = evaluate(
            previousBaseline: nil,
            pullRequests: current,
            settings: settings()
        )

        XCTAssertTrue(evaluation.events.isEmpty)
        XCTAssertNotNil(evaluation.baseline.repositories[repository.id]?[.approval]?.pullRequests[1])
    }

    func testNewlyObservedPullRequestEmitsCreatedEventAfterBaseline() {
        let baseline = seed([
            pullRequest(number: 1)
        ])

        let evaluation = evaluate(
            previousBaseline: baseline,
            pullRequests: [
                pullRequest(number: 1),
                pullRequest(number: 2, title: "Add PR created notifications", authorLogin: "new-author")
            ],
            settings: settings(enabledTriggers: [.pullRequestCreated])
        )

        XCTAssertEqual(evaluation.events.map(\.trigger), [.pullRequestCreated])
        XCTAssertEqual(evaluation.events[0].pullRequestNumber, 2)
        XCTAssertEqual(evaluation.events[0].pullRequestTitle, "Add PR created notifications")
        XCTAssertEqual(evaluation.events[0].authorLogin, "new-author")
        XCTAssertEqual(evaluation.events[0].targetURL.absoluteString, "https://github.com/openai/codex/pull/2")
    }

    func testNewlyObservedPullRequestDoesNotEmitCreatedEventWhenTriggerDisabled() {
        let baseline = seed([
            pullRequest(number: 1)
        ])

        let evaluation = evaluate(
            previousBaseline: baseline,
            pullRequests: [
                pullRequest(number: 1),
                pullRequest(number: 2)
            ],
            settings: settings(enabledTriggers: [.approval])
        )

        XCTAssertTrue(evaluation.events.isEmpty)
    }

    func testApprovalAndChangesRequestedTransitionsEmitOnce() {
        let baseline = seed([
            pullRequest(reviewStatus: .reviewRequired)
        ])

        let approvedEvaluation = evaluate(
            previousBaseline: baseline,
            pullRequests: [pullRequest(reviewStatus: .approved)],
            settings: settings()
        )

        XCTAssertEqual(approvedEvaluation.events.map(\.trigger), [.approval])

        let unchangedApprovedEvaluation = evaluate(
            previousBaseline: approvedEvaluation.baseline,
            pullRequests: [pullRequest(reviewStatus: .approved)],
            settings: settings()
        )

        XCTAssertTrue(unchangedApprovedEvaluation.events.isEmpty)

        let changesRequestedEvaluation = evaluate(
            previousBaseline: approvedEvaluation.baseline,
            pullRequests: [pullRequest(reviewStatus: .changesRequested)],
            settings: settings()
        )

        XCTAssertEqual(changesRequestedEvaluation.events.map(\.trigger), [.changesRequested])
    }

    func testNewUnresolvedReviewCommentEmitsOnce() {
        let baseline = seed([
            pullRequest(comments: [
                comment(id: 1)
            ])
        ])

        let firstEvaluation = evaluate(
            previousBaseline: baseline,
            pullRequests: [
                pullRequest(comments: [
                    comment(id: 1),
                    comment(id: 2, authorLogin: "reviewer")
                ])
            ],
            settings: settings()
        )

        XCTAssertEqual(firstEvaluation.events.map(\.trigger), [.newUnresolvedReviewComment])
        XCTAssertEqual(firstEvaluation.events[0].commentAuthorLogin, "reviewer")
        XCTAssertEqual(firstEvaluation.events[0].targetURL.absoluteString, "https://github.com/openai/codex/pull/1#discussion-2")

        let secondEvaluation = evaluate(
            previousBaseline: firstEvaluation.baseline,
            pullRequests: [
                pullRequest(comments: [
                    comment(id: 1),
                    comment(id: 2)
                ])
            ],
            settings: settings()
        )

        XCTAssertTrue(secondEvaluation.events.isEmpty)
    }

    func testNewlyObservedPullRequestsOnlyEmitCreatedEventForExistingMatchingStates() {
        let baseline = seed([])

        let evaluation = evaluate(
            previousBaseline: baseline,
            pullRequests: [
                pullRequest(
                    reviewStatus: .approved,
                    comments: [
                        comment(id: 3)
                    ],
                    workflowRuns: [
                        workflowRun(
                            id: 30,
                            name: "CI",
                            status: "completed",
                            conclusion: "success",
                            jobs: [
                                workflowJob(id: 300, name: "Build", status: "completed", conclusion: "success")
                            ]
                        )
                    ]
                )
            ],
            settings: settings()
        )

        XCTAssertEqual(evaluation.events.map(\.trigger), [.pullRequestCreated])
    }

    func testCompletedWorkflowRunHonorsNameFilters() {
        let baseline = seed([
            pullRequest(workflowRuns: [
                workflowRun(id: 10, name: "CI", status: "in_progress")
            ])
        ], for: settings(workflowNameFilters: ["ci"]))

        let matchingEvaluation = evaluate(
            previousBaseline: baseline,
            pullRequests: [
                pullRequest(workflowRuns: [
                    workflowRun(id: 10, name: "CI", status: "completed", conclusion: "success")
                ])
            ],
            settings: settings(workflowNameFilters: ["ci"])
        )

        XCTAssertEqual(matchingEvaluation.events.map(\.trigger), [.workflowRunCompleted])
        XCTAssertEqual(matchingEvaluation.events[0].workflowName, "CI")
        XCTAssertEqual(matchingEvaluation.events[0].workflowConclusion, "success")

        let suppressedEvaluation = evaluate(
            previousBaseline: baseline,
            pullRequests: [
                pullRequest(workflowRuns: [
                    workflowRun(id: 10, name: "CI", status: "completed", conclusion: "success")
                ])
            ],
            settings: settings(workflowNameFilters: ["Release"])
        )

        XCTAssertTrue(suppressedEvaluation.events.isEmpty)
    }

    func testCompletedWorkflowJobHonorsJobNameFilters() {
        let baseline = seed([
            pullRequest(workflowRuns: [
                workflowRun(
                    id: 10,
                    name: "CI",
                    status: "in_progress",
                    jobs: [
                        workflowJob(id: 101, name: "Build", status: "in_progress"),
                        workflowJob(id: 102, name: "Test", status: "in_progress")
                    ]
                )
            ])
        ], for: settings(enabledTriggers: [.workflowJobCompleted], workflowJobNameFiltersByWorkflowName: ["CI": ["Test"]]))

        let evaluation = evaluate(
            previousBaseline: baseline,
            pullRequests: [
                pullRequest(workflowRuns: [
                    workflowRun(
                        id: 10,
                        name: "CI",
                        status: "in_progress",
                        jobs: [
                            workflowJob(id: 101, name: "Build", status: "completed", conclusion: "success"),
                            workflowJob(id: 102, name: "Test", status: "completed", conclusion: "failure")
                        ]
                    )
                ])
            ],
            settings: settings(
                enabledTriggers: [.workflowJobCompleted],
                workflowJobNameFiltersByWorkflowName: [
                    "CI": ["Test"]
                ]
            )
        )

        XCTAssertEqual(evaluation.events.map(\.workflowJobName), ["Test"])
        XCTAssertEqual(evaluation.events.map(\.workflowJobConclusion), ["failure"])
    }

    func testCompletedWorkflowJobHonorsNameFiltersAndEmitsOnce() {
        let baseline = seed([
            pullRequest(workflowRuns: [
                workflowRun(
                    id: 10,
                    name: "CI",
                    status: "in_progress",
                    jobs: [
                        workflowJob(id: 101, name: "Build", status: "in_progress"),
                        workflowJob(id: 102, name: "Test", status: "queued")
                    ]
                )
            ])
        ], for: settings(enabledTriggers: [.workflowJobCompleted], workflowNameFilters: ["ci"]))

        let matchingEvaluation = evaluate(
            previousBaseline: baseline,
            pullRequests: [
                pullRequest(workflowRuns: [
                    workflowRun(
                        id: 10,
                        name: "CI",
                        status: "in_progress",
                        jobs: [
                            workflowJob(id: 101, name: "Build", status: "completed", conclusion: "success"),
                            workflowJob(id: 102, name: "Test", status: "in_progress")
                        ]
                    )
                ])
            ],
            settings: settings(
                enabledTriggers: [.workflowJobCompleted],
                workflowNameFilters: ["ci"]
            )
        )

        XCTAssertEqual(matchingEvaluation.events.map(\.trigger), [.workflowJobCompleted])
        XCTAssertEqual(matchingEvaluation.events[0].workflowName, "CI")
        XCTAssertEqual(matchingEvaluation.events[0].workflowJobID, 101)
        XCTAssertEqual(matchingEvaluation.events[0].workflowJobName, "Build")
        XCTAssertEqual(matchingEvaluation.events[0].workflowJobConclusion, "success")
        XCTAssertEqual(
            matchingEvaluation.events[0].targetURL.absoluteString,
            "https://github.com/openai/codex/actions/runs/10/job/101"
        )

        let unchangedEvaluation = evaluate(
            previousBaseline: matchingEvaluation.baseline,
            pullRequests: [
                pullRequest(workflowRuns: [
                    workflowRun(
                        id: 10,
                        name: "CI",
                        status: "in_progress",
                        jobs: [
                            workflowJob(id: 101, name: "Build", status: "completed", conclusion: "success")
                        ]
                    )
                ])
            ],
            settings: settings(enabledTriggers: [.workflowJobCompleted], workflowNameFilters: ["ci"])
        )

        XCTAssertTrue(unchangedEvaluation.events.isEmpty)

        let suppressedEvaluation = evaluate(
            previousBaseline: baseline,
            pullRequests: [
                pullRequest(workflowRuns: [
                    workflowRun(
                        id: 10,
                        name: "CI",
                        status: "in_progress",
                        jobs: [
                            workflowJob(id: 101, name: "Build", status: "completed", conclusion: "success")
                        ]
                    )
                ])
            ],
            settings: settings(
                enabledTriggers: [.workflowJobCompleted],
                workflowNameFilters: ["Release"]
            )
        )

        XCTAssertTrue(suppressedEvaluation.events.isEmpty)
    }

    func testDisabledRepositoryAndDisabledTriggerSuppressEvents() {
        let baseline = seed([
            pullRequest(reviewStatus: .reviewRequired)
        ])

        let disabledRepositoryEvaluation = evaluate(
            previousBaseline: baseline,
            pullRequests: [pullRequest(reviewStatus: .approved)],
            settings: settings(enabled: false)
        )

        XCTAssertTrue(disabledRepositoryEvaluation.events.isEmpty)

        let disabledTriggerEvaluation = evaluate(
            previousBaseline: baseline,
            pullRequests: [pullRequest(reviewStatus: .approved)],
            settings: settings(enabledTriggers: [.changesRequested])
        )

        XCTAssertTrue(disabledTriggerEvaluation.events.isEmpty)
    }

    func testHealthyRepositoriesAndSignalsAdvanceDuringPartialCoverage() {
        let other = ObservedRepository(owner: "other", name: "project")
        let scopes = settings() + [.init(repository: other, enabled: true)]
        let triggers = Set(RepositoryNotificationTrigger.allCases)
        func poll(
            _ baseline: RepositoryNotificationBaseline?,
            first: RepositoryNotificationPullRequest, firstCoverage: Set<RepositoryNotificationTrigger>,
            second: [RepositoryNotificationPullRequest], secondCoverage: Set<RepositoryNotificationTrigger>
        ) -> (baseline: RepositoryNotificationBaseline, events: [RepositoryNotificationEvent]) {
            evaluator.evaluate(previousBaseline: baseline, snapshots: [
                .init(repository: repository, pullRequests: [first], completeTriggers: firstCoverage),
                .init(repository: other, pullRequests: second, completeTriggers: secondCoverage),
            ], settings: scopes)
        }
        let initial = poll(
            nil, first: pullRequest(reviewStatus: .reviewRequired), firstCoverage: triggers,
            second: [pullRequest(reviewStatus: .reviewRequired)], secondCoverage: triggers
        )
        let partial = poll(
            initial.baseline, first: pullRequest(reviewStatus: .approved, comments: [comment(id: 1)]),
            firstCoverage: [.approval, .changesRequested], second: [], secondCoverage: []
        )
        XCTAssertEqual(partial.events.map(\.trigger), [.approval])
        XCTAssertEqual(partial.events.map(\.repository), [repository])

        let recovered = poll(
            partial.baseline, first: pullRequest(reviewStatus: .approved, comments: [comment(id: 1)]),
            firstCoverage: triggers, second: [pullRequest(reviewStatus: .approved)], secondCoverage: triggers
        )
        XCTAssertEqual(recovered.events.map(\.trigger), [.newUnresolvedReviewComment, .approval])
        XCTAssertEqual(recovered.events.map(\.repository), [repository, other])

        let confirmedEmpty = poll(
            recovered.baseline, first: pullRequest(reviewStatus: .approved, comments: [comment(id: 1)]),
            firstCoverage: triggers, second: [], secondCoverage: triggers
        )
        let newPR = poll(
            confirmedEmpty.baseline, first: pullRequest(reviewStatus: .approved, comments: [comment(id: 1)]),
            firstCoverage: triggers, second: [pullRequest(number: 2, reviewStatus: .approved)], secondCoverage: triggers
        )
        XCTAssertEqual(newPR.events.map(\.trigger), [.pullRequestCreated])
    }

    func testReenabledTriggerSeedsQuietlyWhileExistingTriggerContinues() {
        let baseline = seed([pullRequest(reviewStatus: .reviewRequired)])
        let disabled = evaluate(
            previousBaseline: baseline, pullRequests: [pullRequest(reviewStatus: .approved)],
            settings: settings(enabledTriggers: [.newUnresolvedReviewComment])
        )
        XCTAssertTrue(disabled.events.isEmpty)
        let enabledAgain = evaluate(
            previousBaseline: disabled.baseline,
            pullRequests: [pullRequest(reviewStatus: .approved, comments: [comment(id: 1)])], settings: settings()
        )
        XCTAssertEqual(enabledAgain.events.map(\.trigger), [.newUnresolvedReviewComment])
        let changed = evaluate(
            previousBaseline: enabledAgain.baseline,
            pullRequests: [pullRequest(reviewStatus: .changesRequested, comments: [comment(id: 1)])], settings: settings()
        )
        XCTAssertEqual(changed.events.map(\.trigger), [.changesRequested])
    }

    func testCompletionUsesAttemptEvenWhenRerunStartsAndEndsBetweenPolls() {
        let completed = workflowRun(
            id: 10, name: "CI", status: "completed", conclusion: "success",
            jobs: [workflowJob(id: 101, name: "Build", status: "completed", conclusion: "success")]
        )
        let baseline = seed([pullRequest(workflowRuns: [completed], workflowAttempts: [10: 1])])
        let rerun = pullRequest(workflowRuns: [completed], workflowAttempts: [10: 2])
        let evaluation = evaluate(previousBaseline: baseline, pullRequests: [rerun], settings: settings())
        XCTAssertEqual(evaluation.events.map(\.trigger), [.workflowRunCompleted, .workflowJobCompleted])
        XCTAssertEqual(evaluation.events.compactMap(\.workflowRunAttempt), [2, 2])

        let quiet = evaluate(previousBaseline: evaluation.baseline, pullRequests: [rerun], settings: settings())
        XCTAssertTrue(quiet.events.isEmpty)
    }

    private func settings(
        enabled: Bool = true,
        enabledTriggers: Set<RepositoryNotificationTrigger> = RepositoryNotificationSettings.defaultEnabledTriggers,
        workflowNameFilters: [String] = [],
        workflowJobNameFiltersByWorkflowName: [String: [String]] = [:]
    ) -> [RepositoryNotificationSettings] {
        [RepositoryNotificationSettings(
            repository: repository, enabled: enabled, enabledTriggers: enabledTriggers,
            workflowNameFilters: workflowNameFilters, workflowJobNameFiltersByWorkflowName: workflowJobNameFiltersByWorkflowName
        )]
    }

    private func pullRequest(
        number: Int = 1,
        title: String = "Add notifications",
        authorLogin: String = "octocat",
        reviewStatus: ReviewStatus = .none,
        comments: [UnresolvedReviewCommentItem] = [],
        workflowRuns: [WorkflowRunItem] = [],
        workflowAttempts: [Int: Int] = [:]
    ) -> RepositoryNotificationPullRequest {
        RepositoryNotificationPullRequest(
            number: number, title: title, url: URL(string: "https://github.com/openai/codex/pull/\(number)")!,
            authorLogin: authorLogin, reviewStatus: reviewStatus, comments: comments, workflowRuns: workflowRuns,
            workflowAttempts: workflowAttempts
        )
    }

    private func evaluate(
        previousBaseline: RepositoryNotificationBaseline?,
        pullRequests: [RepositoryNotificationPullRequest],
        settings: [RepositoryNotificationSettings]
    ) -> (baseline: RepositoryNotificationBaseline, events: [RepositoryNotificationEvent]) {
        evaluator.evaluate(previousBaseline: previousBaseline, snapshots: [
            .init(repository: repository, pullRequests: pullRequests, completeTriggers: Set(RepositoryNotificationTrigger.allCases))
        ], settings: settings)
    }

    private func seed(
        _ pullRequests: [RepositoryNotificationPullRequest],
        for settings: [RepositoryNotificationSettings]? = nil
    ) -> RepositoryNotificationBaseline {
        evaluate(previousBaseline: nil, pullRequests: pullRequests, settings: settings ?? self.settings()).baseline
    }

    private func comment(
        id: Int,
        authorLogin: String = "reviewer"
    ) -> UnresolvedReviewCommentItem {
        UnresolvedReviewCommentItem(
            url: URL(string: "https://github.com/openai/codex/pull/1#discussion-\(id)")!,
            authorLogin: authorLogin,
            bodyText: "Please update this.",
            filePath: "Sources/File.swift"
        )
    }

    private func workflowRun(
        id: Int,
        name: String,
        status: String,
        conclusion: String? = nil,
        jobs: [ActionJobItem] = []
    ) -> WorkflowRunItem {
        WorkflowRunItem(
            id: id,
            name: name,
            status: status,
            conclusion: conclusion,
            detailsURL: URL(string: "https://github.com/openai/codex/actions/runs/\(id)")!,
            jobs: jobs
        )
    }

    private func workflowJob(
        id: Int,
        name: String,
        status: String,
        conclusion: String? = nil
    ) -> ActionJobItem {
        ActionJobItem(
            id: id,
            name: name,
            status: status,
            conclusion: conclusion,
            detailsURL: URL(string: "https://github.com/openai/codex/actions/runs/10/job/\(id)")!
        )
    }
}
