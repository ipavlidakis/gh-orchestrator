#if RUST_BACKEND_BRIDGE
import Foundation
import GHOrchestratorCore

enum RustBackendSettingsCodec {
    enum Reply {
        case settings(BackendXPCSettingsFailure.Feature)
        case compatibilityRepositories
    }

    static func encode(
        _ operation: BackendXPCRead, calendar: Calendar
    ) throws -> (bytes: Data, reply: Reply) {
        var bytes = Data([1])
        switch operation {
        case .repositories(let cursor):
            bytes.append(cursor == nil ? 4 : 5)
            return (bytes, .compatibilityRepositories)
        case .settings(let settings):
            switch settings {
            case .repositories:
                bytes.append(0)
            case .repository(let repository):
                bytes.append(6)
                try append(repository.fullName, to: &bytes)
            case .workflows(let repository):
                bytes.append(1)
                try append(repository.fullName, to: &bytes)
            case .jobNames(let repository, let workflow):
                bytes.append(2)
                try append(repository.fullName, to: &bytes)
                append(Int64(workflow.id), to: &bytes)
            case .insights(let repository, let workflow, let jobName, let period, let now):
                guard now.timeIntervalSince1970.isFinite else { throw BackendXPCFailure.invalidMessage }
                bytes.append(3)
                try append(repository.fullName, to: &bytes)
                append(Int64(workflow.id), to: &bytes)
                bytes.append(jobName == nil ? 0 : 1)
                if let jobName { try append(jobName, to: &bytes) }
                let interval = period.dateInterval(containing: now, calendar: calendar)
                for date in [interval.start, interval.end] {
                    guard let (seconds, nanos) = timeParts(date) else { throw BackendXPCFailure.invalidMessage }
                    append(seconds, to: &bytes)
                    append(nanos, to: &bytes)
                }
            }
            guard bytes.count <= GH_BRIDGE_MAX_SETTINGS_INPUT else { throw BackendXPCFailure.capacityExceeded }
            return (bytes, .settings(settings.feature))
        default:
            throw BackendXPCFailure.unavailable
        }
    }

    static func decode(_ reply: Reply, bytes: Data) throws -> BackendXPCReadResult {
        guard bytes.count <= GH_BRIDGE_MAX_SETTINGS_RESULT else { throw BackendXPCFailure.responseTooLarge }
        var input = Input(bytes)
        guard try input.byte() == 1 else { throw BackendXPCFailure.invalidMessage }
        let kind = try input.byte()
        let count = Int(try input.integer(UInt32.self))
        let result: BackendXPCReadResult
        switch (reply, kind) {
        case (.compatibilityRepositories, 0), (.settings(.repositories), 0):
            let rows = try input.rows(count, minimum: 2) { row in
                guard let repository = ObservedRepository(rawValue: try row.text()) else {
                    throw BackendXPCFailure.invalidMessage
                }
                return repository
            }
            switch reply {
            case .settings: result = .settings(.repositories(rows))
            case .compatibilityRepositories:
                let root = URL(string: "https://github.com")!
                result = .repositories(.init(items: rows.map {
                    .init(owner: $0.owner, name: $0.name, url: root.appending(path: $0.fullName))
                }, next: nil))
            }
        case (.settings(.repository), 4):
            guard count == 1, let repository = ObservedRepository(rawValue: try input.text()) else {
                throw BackendXPCFailure.invalidMessage
            }
            result = .settings(.repository(repository))
        case (.settings(.workflows), 1):
            result = .settings(.workflows(try input.rows(count, minimum: 16) { row in
                let id = try row.integer(Int64.self)
                let name = try row.text()
                let path = try row.text()
                let state = try row.text()
                let htmlURL = try row.optionalURL()
                let badgeURL = try row.optionalURL()
                return .init(id: Int(id), name: name, path: path, state: state, htmlURL: htmlURL, badgeURL: badgeURL)
            }))
        case (.settings(.jobNames), 2):
            result = .settings(.jobNames(try input.rows(count, minimum: 2) { try $0.text() }))
        case (.settings(.insights), 3):
            let start = try input.date()
            let end = try input.date()
            guard start <= end else { throw BackendXPCFailure.invalidMessage }
            let runCap = try input.flag()
            let jobCap = try input.flag()
            let summary = try input.metrics()
            let points: [ActionsInsightsDataPoint] = try input.rows(count, minimum: 21) { row in
                let date = try row.date()
                let metrics = try row.metrics()
                return .init(date: date, successCount: metrics.successCount, failureCount: metrics.failureCount,
                             averageDurationSeconds: metrics.averageDurationSeconds)
            }
            result = .settings(.insights(.init(dateInterval: .init(start: start, end: end), summary: summary,
                                              dataPoints: points, isWorkflowRunResultCapped: runCap, isJobResultCapped: jobCap)))
        default:
            throw BackendXPCFailure.invalidMessage
        }
        guard input.remaining == 0 else { throw BackendXPCFailure.invalidMessage }
        return result
    }

    static func timeParts(_ date: Date) -> (Int64, UInt32)? {
        let time = date.timeIntervalSince1970
        let whole = floor(time)
        guard let seconds = Int64(exactly: whole), let nanos = UInt32(exactly: ((time - whole) * 1e9).rounded()) else {
            return nil
        }
        if nanos < 1_000_000_000 { return (seconds, nanos) }
        let (next, overflow) = seconds.addingReportingOverflow(1)
        return overflow ? nil : (next, 0)
    }

    private static func append<T: FixedWidthInteger>(_ value: T, to bytes: inout Data) {
        withUnsafeBytes(of: value.bigEndian) { bytes.append(contentsOf: $0) }
    }

    private static func append(_ value: String, to bytes: inout Data) throws {
        guard let count = UInt16(exactly: value.utf8.count), bytes.count + 2 + Int(count) <= GH_BRIDGE_MAX_SETTINGS_INPUT
        else { throw BackendXPCFailure.capacityExceeded }
        append(count, to: &bytes)
        bytes.append(contentsOf: value.utf8)
    }

    struct Input {
        private let bytes: Data
        private var position = 0

        init(_ bytes: Data) { self.bytes = bytes }

        var remaining: Int { bytes.count - position }

        mutating func take(_ count: Int) throws -> Data.SubSequence {
            guard count <= remaining else { throw BackendXPCFailure.invalidMessage }
            let start = bytes.startIndex + position
            position += count
            return bytes[start..<(start + count)]
        }

        mutating func integer<T: FixedWidthInteger>(_ type: T.Type) throws -> T {
            try take(MemoryLayout<T>.size).withUnsafeBytes { T(bigEndian: $0.loadUnaligned(as: type)) }
        }

        mutating func byte() throws -> UInt8 { try integer(UInt8.self) }

        mutating func flag() throws -> Bool {
            switch try byte() {
            case 0: false
            case 1: true
            default: throw BackendXPCFailure.invalidMessage
            }
        }

        mutating func text() throws -> String {
            let count = Int(try integer(UInt16.self))
            guard let text = String(data: try take(count), encoding: .utf8) else {
                throw BackendXPCFailure.invalidMessage
            }
            return text
        }

        mutating func optionalURL() throws -> URL? {
            guard try flag() else { return nil }
            guard let url = URL(string: try text()) else { throw BackendXPCFailure.invalidMessage }
            return url
        }

        mutating func date() throws -> Date {
            let seconds = try integer(Int64.self)
            let nanos = try integer(UInt32.self)
            guard nanos < 1_000_000_000 else { throw BackendXPCFailure.invalidMessage }
            return Date(timeIntervalSince1970: Double(seconds) + Double(nanos) / 1e9)
        }

        mutating func rows<Row>(_ count: Int, minimum: Int, decode: (inout Input) throws -> Row) throws -> [Row] {
            guard count <= remaining / minimum else { throw BackendXPCFailure.invalidMessage }
            return try (0..<count).map { _ in try decode(&self) }
        }

        mutating func metrics() throws -> ActionsInsightsSummary {
            let successes = Int(try integer(UInt32.self))
            let failures = Int(try integer(UInt32.self))
            let duration = try flag() ? Double(bitPattern: integer(UInt64.self)) : nil
            if let duration, !duration.isFinite || duration < 0 { throw BackendXPCFailure.invalidMessage }
            return .init(totalCount: successes + failures, successCount: successes, failureCount: failures,
                         averageDurationSeconds: duration)
        }
    }
}

/// Lives on the serialized fixture host. A callback borrows the context and
/// bytes for one apply call. The formatter and pinned calendars stay in Swift.
final class RustBackendSettingsPlatform {
    var calendars: [UInt64: Calendar] = [:]
    var detailFields: Set<UInt64> = []
    var viewerWriteFields: Set<UInt64> = []
    var schedulerFields = false
    var dashboardDetailFields: Set<UInt64> = []
    private let fractional = ISO8601DateFormatter()
    private let wholeSeconds = ISO8601DateFormatter()

    init() {
        fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        wholeSeconds.formatOptions = [.withInternetDateTime]
    }

    static func convert(
        _ context: UnsafeMutableRawPointer?, _ token: UInt64, _ tag: UInt32,
        _ first: GHBridgeBytes, _ second: GHBridgeBytes, _ output: UnsafeMutablePointer<UInt8>?,
        _ capacity: UInt32, _ result: UnsafeMutablePointer<GHSettingsPlatformResult>?
    ) -> UInt32 {
        guard let context, let result, capacity <= GH_BRIDGE_MAX_BODY else { return 2 }
        let host = Unmanaged<RustBackendSettingsPlatform>.fromOpaque(context).takeUnretainedValue()
        let calendar = host.calendars[token]
        let isDetailField = host.detailFields.contains(token) && [GH_SETTINGS_DATE, GH_SETTINGS_URL].contains(Int(tag))
        let isDashboardParts = tag == GH_DASHBOARD_URL_PARTS && host.dashboardDetailFields.contains(token)
        let isSchedulerField = token == 0 && host.schedulerFields
            && [GH_SETTINGS_DATE, GH_SETTINGS_URL, GH_SCHEDULER_CANONICAL_NAME].contains(Int(tag))
        let isViewerIdentity = tag == GH_SCHEDULER_CANONICAL_NAME && host.viewerWriteFields.contains(token)
        guard calendar != nil || isDetailField || isDashboardParts || isSchedulerField || isViewerIdentity,
              let first = copy(first), let second = copy(second) else { return 2 }
        if tag == GH_SETTINGS_DAY_START {
            var input = RustBackendSettingsCodec.Input(first)
            guard let calendar, first.count == 12, second.isEmpty, let date = try? input.date() else { return 2 }
            return timestamp(calendar.startOfDay(for: date), result: result)
        }
        guard let text = String(data: first, encoding: .utf8) else { return 2 }
        switch Int(tag) {
        case GH_SETTINGS_DATE:
            guard let date = host.fractional.date(from: text) ?? host.wholeSeconds.date(from: text) else { return 1 }
            return timestamp(date, result: result)
        case GH_SETTINGS_URL:
            guard let url = URL(string: text) else { return 1 }
            return write(url.absoluteString, to: output, capacity: capacity, result: result)
        case GH_DASHBOARD_URL_PARTS where isDashboardParts:
            guard let parts = RustBackendDashboardDetailsCodec.urlParts(text) else { return 1 }
            return write(parts, to: output, capacity: capacity, result: result)
        case GH_SCHEDULER_CANONICAL_NAME:
            return write(text.precomposedStringWithCanonicalMapping, to: output, capacity: capacity, result: result)
        case GH_SETTINGS_NAME_KEY:
            return write(text.lowercased().precomposedStringWithCanonicalMapping, to: output, capacity: capacity, result: result)
        case GH_SETTINGS_REPOSITORY_ORDER, GH_SETTINGS_DISPLAY_ORDER, GH_SETTINGS_JOB_EQUALITY:
            guard let other = String(data: second, encoding: .utf8) else { return 2 }
            let order: ComparisonResult = switch Int(tag) {
            case GH_SETTINGS_REPOSITORY_ORDER: text.localizedStandardCompare(other)
            case GH_SETTINGS_DISPLAY_ORDER: text.localizedCaseInsensitiveCompare(other)
            default: text.caseInsensitiveCompare(other)
            }
            result.pointee.value = Int64(order.rawValue)
            return 0
        default:
            return 2
        }
    }

    private static func copy(_ bytes: GHBridgeBytes) -> Data? {
        guard bytes.count <= GH_BRIDGE_MAX_BODY else { return nil }
        if bytes.count == 0 { return Data() }
        guard let pointer = bytes.bytes else { return nil }
        return Data(bytes: pointer, count: Int(bytes.count))
    }

    private static func timestamp(_ date: Date, result: UnsafeMutablePointer<GHSettingsPlatformResult>) -> UInt32 {
        guard let (seconds, nanos) = RustBackendSettingsCodec.timeParts(date) else { return 2 }
        result.pointee.value = seconds
        result.pointee.nanos = nanos
        return 0
    }

    private static func write(
        _ text: String, to output: UnsafeMutablePointer<UInt8>?, capacity: UInt32,
        result: UnsafeMutablePointer<GHSettingsPlatformResult>
    ) -> UInt32 {
        let bytes = Data(text.utf8)
        guard bytes.count <= capacity, let output else { return 2 }
        bytes.copyBytes(to: output, count: bytes.count)
        result.pointee.count = UInt32(bytes.count)
        return 0
    }
}
#endif
