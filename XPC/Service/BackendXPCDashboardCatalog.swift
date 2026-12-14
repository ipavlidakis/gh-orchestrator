import Foundation
import GitHubCore

/// Keeps the service-issued revision paired with the original authenticated GitHubCore stamp.
actor BackendXPCDashboardCatalog {
    private struct Entry {
        let wire: BackendXPCReference
        let domain: DashboardRevisionReference
    }

    private let incarnation: UUID
    private var generation: BackendXPCGeneration?
    private var entries: [BackendXPCDashboardCategory: [BackendXPCAddress: Entry]] = [:]

    init(incarnation: UUID) {
        self.incarnation = incarnation
    }

    func snapshot(
        _ listing: DashboardListing, category: BackendXPCDashboardCategory, generation expected: BackendXPCGeneration
    ) throws -> BackendXPCDashboardSnapshot {
        try Task.checkCancellation()
        if let generation, generation != expected {
            guard generation.epoch < expected.epoch else { throw BackendXPCFailure.staleGeneration }
            entries.removeAll()
        }
        generation = expected
        let previous = entries[category, default: [:]]
        var current: [BackendXPCAddress: Entry] = [:]
        let rows = listing.rows.map { row in
            let address = BackendXPCAddress(viewerAddress: row.revision.address)
            let reference = row.revision.headOID.map { head in
                let id = previous[address].flatMap { $0.wire.head == head ? $0.wire.id : nil } ?? UUID()
                let wire = BackendXPCReference(
                    incarnation: incarnation, generation: expected, scope: .dashboard(category),
                    id: id, address: address, head: head, base: nil
                )
                current[address] = Entry(wire: wire, domain: row.revision)
                return wire
            }
            return BackendXPCDashboardRow(row: row, address: address, reference: reference)
        }
        entries[category] = current
        let warnings = listing.accessWarnings.map(BackendXPCDashboardWarning.init)
        if !warnings.isEmpty { return .partial(rows, warnings: warnings) }
        return rows.isEmpty ? .empty : .ready(rows)
    }

    func resolve(_ reference: BackendXPCReference, generation: BackendXPCGeneration) throws -> DashboardRevisionReference {
        try Task.checkCancellation()
        guard reference.incarnation == incarnation, reference.generation == generation, generation == self.generation else {
            throw BackendXPCFailure.expiredReference
        }
        guard case .dashboard(let category) = reference.scope,
              let entry = entries[category]?[reference.address], entry.wire == reference else {
            throw BackendXPCFailure.staleReference
        }
        return entry.domain
    }

    func retireAccount(_ account: UUID) {
        if generation?.account == account { entries.removeAll() }
    }

    func retireConfiguration(_ generation: BackendXPCGeneration) {
        if self.generation == generation { entries.removeAll() }
    }
}

private extension BackendXPCDashboardRow {
    init(row: DashboardListing.Row, address: BackendXPCAddress, reference: BackendXPCReference?) {
        let review: Review = switch row.reviewStatus {
        case .none: .none
        case .reviewRequired: .required
        case .approved: .approved
        case .changesRequested: .changesRequested
        }
        let mergeability: Mergeability = switch row.mergeable {
        case .conflicting: .conflicting
        case .mergeable: .mergeable
        case .unknown: .unknown
        }
        let checks: Checks = switch row.checkRollupState {
        case .none: .missing
        case .unavailable: .withheld
        case .pending: .pending
        case .passing: .successful
        case .failing: .failed
        }
        self.init(
            address: address, title: row.title, author: row.authorLogin, url: row.url, isDraft: row.isDraft,
            createdAt: row.createdAt, updatedAt: row.updatedAt, review: review, mergeability: mergeability, checks: checks,
            reference: reference
        )
    }
}

private extension BackendXPCDashboardWarning {
    init(_ warning: DashboardAccessWarning) {
        switch warning.scope {
        case .searchRow(let page, let index):
            self.init(page: page, index: index, address: nil, field: nil, message: warning.message)
        case .field(let page, let index, let address, let field):
            self.init(
                page: page, index: index, address: address.map(BackendXPCAddress.init(viewerAddress:)),
                field: field == .headOID ? .head : .checks, message: warning.message
            )
        }
    }
}
