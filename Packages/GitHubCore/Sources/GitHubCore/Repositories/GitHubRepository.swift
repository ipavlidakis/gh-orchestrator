import Foundation

/// A GitHub repository address with validated owner and name components.
public struct GitHubRepository: Codable, Equatable, Hashable, Identifiable, Sendable {
    /// The account or organization that owns the repository.
    public let owner: String
    /// The repository name without its owner.
    public let name: String

    /// The case-insensitive repository identifier.
    public var id: String { normalizedLookupKey }
    /// The owner and repository name joined with a slash.
    public var fullName: String { "\(owner)/\(name)" }
    /// The lowercase full name used for lookups and deduplication.
    public var normalizedLookupKey: String { fullName.lowercased() }

    /// Creates a repository address when both components are valid.
    public init?(owner: String, name: String) {
        let owner = owner.trimmingCharacters(in: .whitespacesAndNewlines)
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let components = [owner, name]
        guard components.allSatisfy({ component in
            !component.isEmpty && component != "." && component != ".." &&
                component.unicodeScalars.allSatisfy(Self.repositoryCharacters.contains)
        }) else { return nil }
        self.owner = owner
        self.name = name
    }

    /// Parses a repository address in owner/name form.
    public init?(rawValue: String) {
        let components = rawValue.split(separator: "/", omittingEmptySubsequences: false)
        guard components.count == 2 else { return nil }
        self.init(owner: String(components[0]), name: String(components[1]))
    }

    /// Decodes and checks both repository address components.
    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let owner = try container.decode(String.self, forKey: .owner)
        let name = try container.decode(String.self, forKey: .name)
        guard let repository = Self(owner: owner, name: name) else {
            throw DecodingError.dataCorrupted(.init(
                codingPath: decoder.codingPath,
                debugDescription: "Expected a valid GitHub repository owner and name."
            ))
        }
        self = repository
    }

    private static let repositoryCharacters = CharacterSet(
        charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_."
    )
}
