import Foundation
import struct GHOrchestratorCore.ObservedRepository
import struct GHOrchestratorCore.ActionsWorkflowItem
import struct GHOrchestratorCore.ActionsInsightsDashboard
import enum GHOrchestratorCore.ActionsInsightsPeriod

enum BackendXPCSettingsRead: Codable, Equatable, Sendable {
    case repositories
    /// Checks that the account can read one repository.
    case repository(ObservedRepository)
    case workflows(ObservedRepository)
    case jobNames(ObservedRepository, workflow: ActionsWorkflowItem)
    case insights(ObservedRepository, workflow: ActionsWorkflowItem, jobName: String?, period: ActionsInsightsPeriod, now: Date)

    func accepts(_ value: BackendXPCSettingsReadResult) -> Bool {
        switch (self, value) {
        case (.repositories, .repositories), (.repository, .repository), (.workflows, .workflows), (.jobNames, .jobNames), (.insights, .insights): true
        default: false
        }
    }

    var feature: BackendXPCSettingsFailure.Feature {
        switch self {
        case .repositories: .repositories
        case .repository: .repository
        case .workflows: .workflows
        case .jobNames: .jobNames
        case .insights: .insights
        }
    }
}

enum BackendXPCSettingsReadResult: Codable, Equatable, Sendable {
    case repositories([ObservedRepository])
    /// The checked repository with GitHub's spelling.
    case repository(ObservedRepository)
    case workflows([ActionsWorkflowItem])
    case jobNames([String])
    case insights(ActionsInsightsDashboard)
}

struct BackendXPCSettingsFailure: LocalizedError, Codable, Equatable, Sendable {
    enum Feature: String, Codable, Sendable {
        case repositories, repository, workflows, jobNames, insights

        var title: String {
            switch self {
            case .repositories: "repositories"
            case .repository: "the repository"
            case .workflows: "Actions workflows"
            case .jobNames: "Actions job names"
            case .insights: "Actions insights"
            }
        }
    }

    enum Reason: Codable, Equatable, Sendable {
        case invalidRepository
        case invalidResponse
        case requestStatus(Int)
        case denied(Denial)
        case unavailable
    }

    /// An organization policy that GitHub named in a 403.
    enum Denial: String, Codable, Sendable {
        case oauthAppRestricted, samlRequired, ipNotAllowed
    }

    let feature: Feature
    let reason: Reason

    var errorDescription: String? {
        switch reason {
        case .invalidRepository: "Select a valid GitHub repository to load \(feature.title)."
        case .invalidResponse: "GitHub returned an invalid response while loading \(feature.title)."
        case .requestStatus(401): "GitHub could not load \(feature.title). Sign in again."
        case .requestStatus(403), .denied: "GitHub denied access to \(feature.title). Check your account permissions."
        case .requestStatus(let status): "GitHub could not load \(feature.title) (HTTP \(status))."
        case .unavailable: "GitHub could not load \(feature.title). Try again."
        }
    }
}
