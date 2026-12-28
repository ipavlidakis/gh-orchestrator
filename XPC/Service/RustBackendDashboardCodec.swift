#if RUST_BACKEND_BRIDGE
import Foundation

/// The fixture bridge's binary framing. The signed wire uses the existing v2
/// dashboard snapshot, reference and error types.
enum RustBackendDashboardCodec {
    enum Reply {
        case listing(BackendXPCGeneration, BackendXPCDashboardCategory)
        case resolved
    }

    static func encode(
        _ operation: BackendXPCRustDashboardOperation, generation: BackendXPCGeneration
    ) throws -> (tag: Int, bytes: Data, reply: Reply) {
        var buffer = Data()
        append(generation.configuration, to: &buffer)
        append(generation.epoch, to: &buffer)
        let tag: Int
        let reply: Reply
        switch operation {
        case .list(let account, let request):
            guard account == generation.account else { throw BackendXPCFailure.staleGeneration }
            guard (1...100).contains(request.pageSize), request.repositories.count <= 16,
                  request.category == .observed || request.repositories.isEmpty
            else { throw BackendXPCFailure.capacityExceeded }
            buffer.append(contentsOf: [category(request.category), UInt8(request.pageSize), UInt8(request.repositories.count)])
            for name in request.repositories {
                guard name.utf8.count <= 200 else { throw BackendXPCFailure.capacityExceeded }
                try append(name, to: &buffer)
            }
            tag = GH_BRIDGE_DASHBOARD_LIST
            reply = .listing(generation, request.category)
        case .resolve(let reference):
            guard case .dashboard(let scope) = reference.scope, reference.base == nil else {
                throw BackendXPCFailure.staleReference
            }
            append(reference.incarnation, to: &buffer)
            append(reference.generation.account, to: &buffer)
            append(reference.generation.configuration, to: &buffer)
            append(reference.generation.epoch, to: &buffer)
            buffer.append(category(scope))
            append(reference.id, to: &buffer)
            try append(reference.address.owner, to: &buffer)
            try append(reference.address.repository, to: &buffer)
            append(Int64(reference.address.number), to: &buffer)
            try append(reference.head, to: &buffer)
            tag = GH_BRIDGE_DASHBOARD_RESOLVE
            reply = .resolved
        case .audit:
            throw BackendXPCFailure.invalidMessage
        }
        guard buffer.count <= GH_BRIDGE_MAX_DASHBOARD_INPUT else { throw BackendXPCFailure.capacityExceeded }
        return (tag, buffer, reply)
    }

    static func decode(_ reply: Reply, bytes: Data, incarnation: UUID) throws -> BackendXPCRustDashboardResult {
        switch reply {
        case .resolved:
            guard bytes.isEmpty else { throw BackendXPCFailure.invalidMessage }
            return .resolved
        case .listing(let generation, let category):
            var input = Input(bytes: bytes)
            let rows = Int(try input.integer(UInt16.self))
            let warnings = Int(try input.integer(UInt16.self))
            guard rows <= 1_000 else { throw BackendXPCFailure.invalidMessage }
            let dates = ISO8601DateFormatter()
            let fractional = ISO8601DateFormatter()
            fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
            var parsedDates: [String: Date] = [:]
            parsedDates.reserveCapacity(rows)
            func date(_ string: String) throws -> Date {
                if let parsed = parsedDates[string] { return parsed }
                let canonicalSeconds = string.utf8.count == 20 && string.utf8.last == 90
                let value = if canonicalSeconds { dates.date(from: string) ?? fractional.date(from: string) }
                    else { fractional.date(from: string) ?? dates.date(from: string) }
                guard let value else {
                    throw BackendXPCFailure.invalidMessage
                }
                parsedDates[string] = value
                return value
            }
            let copiedRows = try (0..<rows).map { _ in
                let address = try input.address()
                let title = try input.string()
                let author = try input.optionalString()
                guard let url = URL(string: try input.string()) else { throw BackendXPCFailure.invalidMessage }
                let draft = try input.flag()
                let created = try input.optionalString().map(date)
                let updated = try date(input.string())
                let review = try input.choice([BackendXPCDashboardRow.Review.none, .required, .approved, .changesRequested])
                let mergeability = try input.choice([BackendXPCDashboardRow.Mergeability.unknown, .mergeable, .conflicting])
                let checks = try input.choice([BackendXPCDashboardRow.Checks.missing, .withheld, .pending, .successful, .failed])
                let tally = try input.flag() ? BackendXPCDashboardRow.CheckTally(
                    passed: input.count(), total: input.count()
                ) : nil
                let comments = try input.count()
                let labels = try (0..<input.integer(UInt8.self)).map { _ in
                    BackendXPCDashboardRow.Label(name: try input.string(), color: try input.integer(UInt32.self))
                }
                let reference = try input.flag() ? BackendXPCReference(
                    incarnation: incarnation, generation: generation, scope: .dashboard(category),
                    id: input.uuid(), address: address, head: input.string(), base: nil
                ) : nil
                return BackendXPCDashboardRow(
                    address: address, title: title, author: author, url: url, isDraft: draft,
                    createdAt: created, updatedAt: updated, review: review, mergeability: mergeability,
                    checks: checks, tally: tally, comments: comments, labels: labels, reference: reference
                )
            }
            let copiedWarnings = try (0..<warnings).map { _ in
                let page = Int(try input.integer(UInt16.self))
                let index = Int(try input.integer(Int64.self))
                let field = try input.choice([nil, BackendXPCDashboardWarning.Field.head, .checks])
                let address = try input.flag() ? input.address() : nil
                return BackendXPCDashboardWarning(page: page, index: index, address: address, field: field, message: try input.string())
            }
            guard input.isAtEnd else { throw BackendXPCFailure.invalidMessage }
            if !copiedWarnings.isEmpty { return .listing(.partial(copiedRows, warnings: copiedWarnings)) }
            return .listing(copiedRows.isEmpty ? .empty : .ready(copiedRows))
        }
    }

    static func category(_ value: BackendXPCDashboardCategory) -> UInt8 {
        switch value {
        case .authored: 0
        case .reviewRequested: 1
        case .observed: 2
        }
    }

    static func append<T: FixedWidthInteger>(_ value: T, to bytes: inout Data) {
        withUnsafeBytes(of: value.bigEndian) { bytes.append(contentsOf: $0) }
    }

    static func append(_ value: UUID, to bytes: inout Data) {
        withUnsafeBytes(of: value.uuid) { bytes.append(contentsOf: $0) }
    }

    static func append(_ value: String, to bytes: inout Data, limit: Int = GH_BRIDGE_MAX_DASHBOARD_INPUT) throws {
        guard let count = UInt16(exactly: value.utf8.count), bytes.count + 2 + Int(count) <= limit
        else { throw BackendXPCFailure.capacityExceeded }
        append(count, to: &bytes)
        bytes.append(contentsOf: value.utf8)
    }

    private struct Input {
        let bytes: Data
        private var position = 0

        init(bytes: Data) { self.bytes = bytes }

        var isAtEnd: Bool { position == bytes.count }

        private mutating func take(_ count: Int) throws -> Data.SubSequence {
            guard count <= bytes.count - position else { throw BackendXPCFailure.invalidMessage }
            let start = bytes.startIndex + position
            position += count
            return bytes[start..<(start + count)]
        }

        mutating func integer<T: FixedWidthInteger>(_ type: T.Type) throws -> T {
            try take(MemoryLayout<T>.size).withUnsafeBytes { T(bigEndian: $0.loadUnaligned(as: type)) }
        }

        mutating func uuid() throws -> UUID {
            try take(16).withUnsafeBytes { UUID(uuid: $0.loadUnaligned(as: uuid_t.self)) }
        }

        mutating func choice<T>(_ values: [T]) throws -> T {
            let index = Int(try integer(UInt8.self))
            guard values.indices.contains(index) else { throw BackendXPCFailure.invalidMessage }
            return values[index]
        }

        mutating func count() throws -> Int {
            let value = Int(try integer(Int64.self))
            guard value >= 0 else { throw BackendXPCFailure.invalidMessage }
            return value
        }

        mutating func flag() throws -> Bool { try choice([false, true]) }

        mutating func string() throws -> String {
            let count = Int(try integer(UInt16.self))
            guard let value = String(data: try take(count), encoding: .utf8) else { throw BackendXPCFailure.invalidMessage }
            return value
        }

        mutating func optionalString() throws -> String? { try flag() ? string() : nil }

        mutating func address() throws -> BackendXPCAddress {
            let owner = try string()
            let repository = try string()
            let number = Int(try integer(Int64.self))
            guard number > 0 else { throw BackendXPCFailure.invalidMessage }
            return .init(owner: owner, repository: repository, number: number)
        }
    }
}
#endif
