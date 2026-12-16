import GitHubCoreModels
import Foundation

struct GitHubAPIErrorMessageFormatter {
    func normalize(data: Data) -> String {
        if let envelope = decodeEnvelope(from: data) {
            let messages = [
                envelope.message,
                envelope.errorDescription,
                envelope.errors?.compactMap(\.message).joined(separator: " ")
            ]
                .compactMap { value in
                    value?.trimmingCharacters(in: .whitespacesAndNewlines)
                }
                .filter { !$0.isEmpty }

            if !messages.isEmpty {
                return deduplicated(messages).joined(separator: " ")
            }
        }

        return String(decoding: data, as: UTF8.self)
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private func deduplicated(_ messages: [String]) -> [String] {
        var seen = Set<String>()
        var orderedMessages: [String] = []

        for message in messages {
            let key = message
                .trimmingCharacters(in: .whitespacesAndNewlines)
                .lowercased()

            guard !key.isEmpty, seen.insert(key).inserted else {
                continue
            }

            orderedMessages.append(message)
        }

        return orderedMessages
    }

    private func decodeEnvelope(from data: Data) -> GitHubAPIErrorEnvelope? {
        try? JSONDecoder().decode(GitHubAPIErrorEnvelope.self, from: data)
    }

    private struct GitHubAPIErrorEnvelope: Decodable {
        let message: String?
        let errorDescription: String?
        let errors: [GitHubAPIErrorItem]?

        enum CodingKeys: String, CodingKey {
            case message
            case errorDescription = "error_description"
            case errors
        }

        struct GitHubAPIErrorItem: Decodable {
            let message: String?
        }
    }
}
