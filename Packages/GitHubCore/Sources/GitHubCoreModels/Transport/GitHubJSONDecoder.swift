import Foundation

package struct GitHubJSONDecoder: Sendable {
    package init() {}

    package func decode<Response: Decodable>(_ type: Response.Type, from payload: Data) throws -> Response {
        let decoder = JSONDecoder()
        let dateParser = DateParser()
        decoder.dateDecodingStrategy = .custom { decoder in
            let container = try decoder.singleValueContainer()
            let value = try container.decode(String.self)
            guard let date = dateParser.date(from: value) else {
                throw DecodingError.dataCorruptedError(in: container, debugDescription: "Invalid ISO-8601 date: \(value)")
            }
            return date
        }

        do {
            return try decoder.decode(type, from: payload)
        } catch {
            throw GitHubAPIClientError.invalidResponse(message: error.localizedDescription)
        }
    }

    // The strategy is @Sendable. The lock protects lazy initialization and all
    // formatter access, while each response gets its own pair and lock.
    private final class DateParser: @unchecked Sendable {
        private let lock = NSLock()
        private lazy var fractional = makeFormatter(options: [.withInternetDateTime, .withFractionalSeconds])
        private lazy var wholeSeconds = makeFormatter(options: [.withInternetDateTime])

        func date(from value: String) -> Date? {
            lock.withLock {
                fractional.date(from: value) ?? wholeSeconds.date(from: value)
            }
        }

        private func makeFormatter(options: ISO8601DateFormatter.Options) -> ISO8601DateFormatter {
            let formatter = ISO8601DateFormatter()
            formatter.formatOptions = options
            return formatter
        }
    }
}
