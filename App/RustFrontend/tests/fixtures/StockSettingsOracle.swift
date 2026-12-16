import Foundation
import GHOrchestratorCore

// Build against Packages/GHOrchestratorCore from tag 0.7.0. stdin/stdout are
// stock UTF-8 settings JSON. The stock product and real profile stay unopened.
let input = FileHandle.standardInput.readDataToEndOfFile()
let settings = try JSONDecoder().decode(AppSettings.self, from: input)

if CommandLine.arguments.dropFirst() == ["verify-edited"] {
    precondition(settings.observedRepositories.map(\.fullName) == ["Example/App", "Example/Tools"])
    precondition(settings.dashboardPullRequestScope == .reviewRequested)
    precondition(settings.dashboardFocusedRepositoryID == "example/discovered")
    precondition(settings.pullRequestSortOrder == .createdNewestFirst)
    precondition(settings.repositorySortOrder == .nameDescending)
    precondition(settings.pullRequestOpenDestination == .inApp)
    precondition(settings.pollingIntervalSeconds == 900)
    precondition(!settings.hideDockIcon && settings.startAtLogin && !settings.automaticallyCheckForUpdates)
    precondition(settings.graphQLSearchResultLimit == 1)
    precondition(settings.graphQLReviewThreadLimit == 100)
    precondition(settings.graphQLReviewThreadCommentLimit == 20)
    precondition(settings.graphQLCheckContextLimit == 37)
    precondition(settings.actionsInsightsSelection.repositoryID == "example/app")
    precondition(settings.actionsInsightsSelection.workflowID == 42)
    precondition(settings.actionsInsightsSelection.workflowName == "CI")
    precondition(settings.actionsInsightsSelection.includesAllJobs)
    precondition(settings.actionsInsightsSelection.period == .last90Days)
    precondition(settings.actionsInsightsSelectionsByRepositoryID["example/app"] == settings.actionsInsightsSelection)
    let tools = settings.actionsInsightsSelectionsByRepositoryID["example/tools"]
    precondition(tools?.workflowID == 18 && tools?.jobName == "Package" && tools?.period == .last7Days)
    precondition(settings.repositoryNotificationSettings.count == 1)
    let rule = settings.repositoryNotificationSettings[0]
    precondition(rule.repositoryID == "example/app" && rule.enabled)
    precondition(rule.enabledTriggers == Set(RepositoryNotificationTrigger.allCases))
    precondition(rule.workflowNameFilters == ["ci", "release"])
    precondition(rule.workflowJobNameFiltersByWorkflowName == ["ci": ["build", "unit tests"]])
}

// Normalize only the serialized Set order to compare stock output across
// processes. All settings values come from the stock encoder.
var json = try JSONSerialization.jsonObject(with: JSONEncoder().encode(settings)) as! [String: Any]
if var rules = json["repositoryNotificationSettings"] as? [[String: Any]] {
    for index in rules.indices {
        rules[index]["enabledTriggers"] = (rules[index]["enabledTriggers"] as? [String])?.sorted()
    }
    json["repositoryNotificationSettings"] = rules
}
FileHandle.standardOutput.write(try JSONSerialization.data(withJSONObject: json, options: [.sortedKeys]))
