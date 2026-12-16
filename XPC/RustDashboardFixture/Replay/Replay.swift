import Darwin
import Foundation
@_spi(DashboardInterop) @testable import GitHubCore
import GitHubCoreModels
import os
import Testing

@main
enum DashboardReplay {
    private typealias Projection = RustDashboardFixture.Projection
    private typealias SearchResult = PullRequestSearchResponseDTO.SearchResultDTO

    private struct Envelope: Decodable {
        let data: PullRequestSearchResponseDTO.SearchDataDTO
    }

    private struct PageResult: Equatable {
        private struct Row: Equatable {
            let index: Int
            let retainHead: Bool
            let review: ReviewStatus
            let mergeable: MergeableState
            let checks: CheckRollupState
        }

        private let rows: [Row]
        private let continuePaging: Bool

        init(_ value: Projection) {
            rows = value.rows.map {
                Row(index: $0.index, retainHead: $0.retainHead, review: $0.review, mergeable: $0.mergeable, checks: $0.checks)
            }
            continuePaging = value.continuePaging
        }
    }

    private struct Phases {
        var state: UInt64 = 0
        var pack: UInt64 = 0
        var call: UInt64 = 0
        var convert: UInt64 = 0
    }

    static func main() async throws {
        if ProcessInfo.processInfo.environment["DASHBOARD_PARITY_REPORT"] == "1" {
            await Testing.__swiftPMEntryPoint() as Never
        }

        let arguments = CommandLine.arguments.dropFirst()
        let mode = arguments.first
        let repetitions = (mode == "decode" ? arguments.dropFirst().first : mode).flatMap(Int.init) ?? 12
        precondition(repetitions > 0)
        let (fixture, bodies) = try DashboardParityFixture.load()
        let scenario = fixture.scenarios.first { $0.id == "observed-100-cold-warm" }!
        let payloads = scenario.steps[0].replies.map { bodies[$0.body]! }
        let pages = try payloads.map(decode)
        precondition(payloads.map(\.count) == [24_929, 24_934])
        precondition(pages.map { $0.rows.count } == [50, 50])
        precondition(pages.map(\.hasNextPage) == [true, false])
        if mode == "decode" {
            try reportDecode(payloads, repetitions: repetitions)
            return
        }

        let expected = try swiftProjection(pages, identity: NSObject()).map(PageResult.init)
        let actual = try rustProjection(pages)
        precondition(actual.map { $0.rows.count } == [50, 50])
        precondition(expected == actual.map(PageResult.init))
        var phases = Phases()
        let instrumented = try timedRustProjection(pages, phases: &phases).map(PageResult.init)
        precondition(expected == instrumented)
        if mode == "heap" {
            try reportLiveHeap(pages)
            return
        }
        print("fixture_rows=100 pages=2 bytes=49863 exact_selection_parity=true")
        for (index, page) in pages.enumerated() {
            let packed = try RustDashboardFixture.PackedPage(page)
            print("page=\(index + 1) \(packed.storageDescription)")
        }

        let identity = NSObject()
        let swift = { try digest(swiftProjection(pages, identity: identity)) }
        let rust = { try digest(rustProjection(pages)) }
        let timedRust = { try digest(timedRustProjection(pages, phases: &phases)) }
        let commonDecode = { try payloads.map(decode).reduce(0) { $0 + $1.rows.count } }

        for _ in 0..<100 {
            _ = try swift()
            _ = try rust()
            _ = try timedRust()
        }
        for _ in 0..<8 { _ = try commonDecode() }

        print("sample,stage,iterations,wall_ns,user_ns,system_ns,checksum")
        for sample in 0..<repetitions {
            phases = Phases()
            if sample.isMultiple(of: 2) {
                try measure(sample, "swift_projection", 500, swift)
                try measure(sample, "rust_projection", 500, rust)
            } else {
                try measure(sample, "rust_projection", 500, rust)
                try measure(sample, "swift_projection", 500, swift)
            }
            try measure(sample, "rust_split_total", 500, timedRust)
            for (stage, duration) in [
                ("rust_state", phases.state), ("swift_pack", phases.pack),
                ("rust_call", phases.call), ("swift_convert", phases.convert)
            ] {
                print("\(sample),\(stage),500,\(duration),,,")
            }
            try measure(sample, "common_decode", 16, commonDecode)
            measure(sample, "consume_only", 500) { digest(actual) }
            let clockFloor = (0..<500).reduce(UInt64(0)) { sum, _ in
                let start = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
                return sum + (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - start)
            }
            print("\(sample),clock_pair,500,\(clockFloor),,,")
        }
    }

    // Decode the same success body and DTOs as GitHubCore. The replay has no GraphQL errors.
    @inline(never)
    private static func decode(_ data: Data) throws -> DashboardSearchPage {
        try assemble(decodeSearch(data))
    }

    private static func decodeSearch(_ data: Data) throws -> SearchResult {
        try GitHubJSONDecoder().decode(Envelope.self, from: data).data.search
    }

    @inline(never)
    private static func assemble(_ page: SearchResult) -> DashboardSearchPage {
        let rows = page.nodes.map { node in
            DashboardSearchPage.Row(
                node: node, repository: node?.repository.flatMap { GitHubRepository(rawValue: $0.nameWithOwner) },
                isForbidden: false, isHeadWithheld: false, areChecksWithheld: false
            )
        }
        return DashboardSearchPage(
            rows: rows, issueCount: page.issueCount, hasNextPage: page.pageInfo.hasNextPage,
            endCursor: page.pageInfo.endCursor, hasOutOfBoundsDenial: false
        )
    }

    private static func reportDecode(_ payloads: [Data], repetitions: Int) throws {
        let decoded = try payloads.map(decodeSearch)
        // Collect exactly the date strings requested by the DTOs, including nested dates.
        let dateStrings = OSAllocatedUnfairLock(initialState: [String]())
        let collector = JSONDecoder()
        collector.dateDecodingStrategy = .custom { decoder in
            let value = try decoder.singleValueContainer().decode(String.self)
            dateStrings.withLock { $0.append(value) }
            return Date(timeIntervalSinceReferenceDate: 0)
        }
        for payload in payloads { _ = try collector.decode(Envelope.self, from: payload) }
        let strings = dateStrings.withLock { $0 }
        precondition(!strings.isEmpty)
        let datePayload = try JSONEncoder().encode(strings)

        // Retain the same typed decoding and string reads while bypassing ISO-8601 parsing.
        func jsonControlDecoder() -> JSONDecoder {
            let decoder = JSONDecoder()
            decoder.dateDecodingStrategy = .custom { decoder in
                _ = try decoder.singleValueContainer().decode(String.self)
                return Date(timeIntervalSinceReferenceDate: 0)
            }
            return decoder
        }

        let commonDecode = { try payloads.map(decode).reduce(0) { $0 + $1.rows.count } }
        let typedDecode = { try payloads.map(decodeSearch).reduce(0) { $0 + $1.nodes.count } }
        let jsonControl = {
            try payloads.map { try jsonControlDecoder().decode(Envelope.self, from: $0).data.search }
                .reduce(0) { $0 + $1.nodes.count }
        }
        let datesOnly = { try GitHubJSONDecoder().decode([Date].self, from: datePayload).count }
        let datesControl = { try jsonControlDecoder().decode([Date].self, from: datePayload).count }
        let assembly = { decoded.map(assemble).reduce(0) { $0 + $1.rows.count } }
        let rowCounts = try [commonDecode(), typedDecode(), jsonControl()]
        let dateCounts = try [datesOnly(), datesControl()]
        precondition(rowCounts == [100, 100, 100])
        precondition(dateCounts == [strings.count, strings.count])
        precondition(assembly() == 100)

        let stages: [(String, () throws -> Int)] = [
            ("common_decode", commonDecode), ("typed_decode", typedDecode), ("typed_json_control", jsonControl),
            ("date_array", datesOnly), ("date_array_json_control", datesControl), ("page_assembly", assembly)
        ]
        for _ in 0..<8 { for (_, operation) in stages { _ = try operation() } }
        let fractionalCount = strings.count { $0.contains(".") }
        print("fixture_rows=100 pages=2 bytes=49863 date_values=\(strings.count) fractional_values=\(fractionalCount)")
        print("sample,stage,iterations,wall_ns,user_ns,system_ns,checksum")
        for sample in 0..<repetitions {
            let order = sample.isMultiple(of: 2) ? stages : Array(stages.reversed())
            for (stage, operation) in order { try measure(sample, stage, 16, operation) }
        }
    }

    // Use the ordinary Swift row mapper and deduplication, then emit the same selection shape.
    @inline(never)
    private static func swiftProjection(_ pages: [DashboardSearchPage], identity: NSObject) throws -> [Projection] {
        var seen = Set<String>()
        var cursors = Set<String>()
        return try pages.map { page in
            let rows = try page.rows.enumerated().compactMap { index, row -> DashboardSearchPage.Selection? in
                guard let address = row.address, let node = row.node else { preconditionFailure("Pinned row missing") }
                let revision = DashboardPullRequestRevision(
                    address: address, headOID: node.headRefOid, readCoordinator: ObjectIdentifier(identity), generation: 0
                )
                guard let item = try node.snapshot(in: address.repository, dashboardRevision: revision),
                      seen.insert(item.id).inserted else { return nil }
                return .init(index: index, retainHead: revision.headOID != nil, review: item.reviewStatus,
                             mergeable: item.mergeable, checks: item.checkRollupState)
            }
            if page.hasNextPage {
                precondition(page.endCursor.map { !$0.isEmpty && cursors.insert($0).inserted } == true)
            }
            return (rows, page.hasNextPage)
        }
    }

    @inline(never)
    private static func rustProjection(_ pages: [DashboardSearchPage]) throws -> [Projection] {
        let state = gh_rust_dashboard_listing_create()!
        defer { gh_rust_dashboard_listing_destroy(state) }
        return try pages.map { try RustDashboardFixture.project($0, state: state) }
    }

    @inline(never)
    private static func timedRustProjection(_ pages: [DashboardSearchPage], phases: inout Phases) throws -> [Projection] {
        let start = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
        let state = gh_rust_dashboard_listing_create()!
        phases.state += clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - start
        defer {
            let start = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
            gh_rust_dashboard_listing_destroy(state)
            phases.state += clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - start
        }
        return try pages.map { page in
            let start = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
            var packed = try RustDashboardFixture.PackedPage(page)
            let packedAt = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
            let status = packed.call(state, page: page)
            let calledAt = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
            let output = try RustDashboardFixture.convert(packed.selections, status: status, issueCount: page.issueCount)
            let convertedAt = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
            phases.pack += packedAt - start
            phases.call += calledAt - packedAt
            phases.convert += convertedAt - calledAt
            return output
        }
    }

    @inline(never)
    private static func digest(_ result: [Projection]) -> Int {
        var score = 0
        for page in result {
            score += page.continuePaging ? 1 : 0
            for row in page.rows {
                score += row.index + (row.retainHead ? 1 : 0)
                score += row.review.rawValue.utf8.count + row.mergeable.rawValue.utf8.count + row.checks.rawValue.utf8.count
            }
        }
        return score
    }

    private static func measure(_ sample: Int, _ stage: String, _ iterations: Int, _ operation: () throws -> Int) rethrows {
        func ns(_ value: timeval) -> Int { Int(value.tv_sec) * 1_000_000_000 + Int(value.tv_usec) * 1_000 }
        var before = rusage()
        var after = rusage()
        precondition(getrusage(RUSAGE_SELF, &before) == 0)
        var checksum = 0
        // Time each batch including the same consumption and cleanup on both projection arms.
        let start = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
        for _ in 0..<iterations { checksum &+= try operation() }
        let elapsed = clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - start
        precondition(getrusage(RUSAGE_SELF, &after) == 0)
        precondition(checksum > 0)
        print("\(sample),\(stage),\(iterations),\(elapsed),\(ns(after.ru_utime) - ns(before.ru_utime)),\(ns(after.ru_stime) - ns(before.ru_stime)),\(checksum)")
    }

    // Sample allocator occupancy outside the timing runs. These are net live changes.
    private static func reportLiveHeap(_ pages: [DashboardSearchPage]) throws {
        func heap() -> malloc_statistics_t {
            var stats = malloc_statistics_t()
            malloc_zone_statistics(nil, &stats)
            return stats
        }
        func report(_ label: String, from before: malloc_statistics_t, to after: malloc_statistics_t) {
            print("\(label),\(Int(after.blocks_in_use) - Int(before.blocks_in_use)),\(after.size_in_use - before.size_in_use)")
        }

        print("sample,page,stage,live_blocks_delta,live_bytes_delta")
        for sample in 0..<8 {
            let beforeState = heap()
            let state = gh_rust_dashboard_listing_create()!
            defer { gh_rust_dashboard_listing_destroy(state) }
            let afterState = heap()
            report("\(sample),0,state_create", from: beforeState, to: afterState)
            for (index, page) in pages.enumerated() {
                let before = heap()
                var packed = try RustDashboardFixture.PackedPage(page)
                let afterPack = heap()
                let status = packed.call(state, page: page)
                let afterCall = heap()
                let output = try RustDashboardFixture.convert(packed.selections, status: status, issueCount: page.issueCount)
                let afterConvert = heap()
                precondition(withExtendedLifetime(packed) { digest([output]) } > 0)
                let prefix = "\(sample),\(index + 1)"
                report("\(prefix),swift_pack", from: before, to: afterPack)
                report("\(prefix),rust_call", from: afterPack, to: afterCall)
                report("\(prefix),swift_convert", from: afterCall, to: afterConvert)
            }
        }
    }
}
