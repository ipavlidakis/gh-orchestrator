import GitHubCoreModels
import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

struct GitHubRateLimitClassifier {
    func classify(
        _ response: HTTPURLResponse,
        data: Data,
        graphQL: Bool,
        now: Date
    ) -> GitHubRateLimitError? {
        let status = response.statusCode
        let graphQLSuccess = graphQL && status == 200
        guard graphQLSuccess || status == 403 || status == 429 else { return nil }

        let errors = graphQLSuccess ? (try? JSONDecoder().decode(GraphQLErrors.self, from: data))?.errors ?? [] : []
        if graphQLSuccess && errors.isEmpty { return nil }

        let message = graphQLSuccess
            ? errors.compactMap(\.message).joined(separator: " ")
            : GitHubAPIErrorMessageFormatter().normalize(data: data)
        let text = message.lowercased()
        let exhausted = header("x-ratelimit-remaining", in: response) == "0"
        let retryAfter = header("Retry-After", in: response).flatMap { retryDate($0, now: now) }
        let kind: GitHubRateLimitError.Kind
        if text.contains("secondary rate limit") || text.contains("abuse detection") ||
            errors.contains(where: { $0.codes.contains("SECONDARY_RATE_LIMITED") }) {
            kind = .secondary
        } else if errors.contains(where: { !$0.codes.isDisjoint(with: ["RATE_LIMITED", "RATE_LIMIT_EXCEEDED"]) }) ||
            text.contains("api rate limit exceeded") || text.contains("rate limit exceeded") {
            kind = .primary
        } else if graphQLSuccess {
            return nil
        } else if status == 429 {
            kind = exhausted ? .primary : .secondary
        } else if text.contains("permission") || text.contains("resource not accessible") ||
                    text.contains("forbidden") || text.contains("allow list") || text.contains("allowlist") {
            return nil
        } else if exhausted {
            kind = .primary
        } else if retryAfter != nil {
            kind = .secondary
        } else {
            return nil
        }

        let reset = (exhausted || kind == .primary)
            ? header("x-ratelimit-reset", in: response).flatMap(Int.init).map { Date(timeIntervalSince1970: TimeInterval($0)) }
            : nil
        let retryAt = [retryAfter, reset].compactMap { $0 }.max() ?? now.addingTimeInterval(60)
        return GitHubRateLimitError(
            kind: kind, statusCode: status, resource: header("x-ratelimit-resource", in: response),
            retryAt: max(now, retryAt), message: message.isEmpty ? "GitHub temporarily rate limited this request." : message
        )
    }

    private func header(_ field: String, in response: HTTPURLResponse) -> String? {
        response.value(forHTTPHeaderField: field)?.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private func retryDate(_ value: String, now: Date) -> Date? {
        if let seconds = Int(value), seconds >= 0 {
            return now.addingTimeInterval(TimeInterval(seconds))
        }
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = TimeZone(secondsFromGMT: 0)
        formatter.dateFormat = "EEE, dd MMM yyyy HH:mm:ss zzz"
        return formatter.date(from: value)
    }

    private struct GraphQLErrors: Decodable {
        let errors: [Item]?

        struct Item: Decodable {
            let message: String?
            let type: String?
            let extensions: Extensions?

            var codes: Set<String> {
                Set([type, extensions?.type, extensions?.code].compactMap { $0?.uppercased() })
            }

            struct Extensions: Decodable {
                let type: String?
                let code: String?
            }
        }
    }
}
