/// A file change from the REST API, including its text patch when available.
public struct PRDiffPatch: Decodable, Encodable, Sendable {
    /// The number of files requested per REST page of patches.
    public static let pageSize = 100
    public let filename: String
    public let previousFilename: String?
    public let sha: String
    public let patch: String?
    /// A displayable explanation when GitHub did not supply a text patch.
    public let unavailable: String?
    private enum CodingKeys: String, CodingKey { case filename, previousFilename = "previous_filename", sha, patch, unavailable }

    /// Decodes the REST patch and supplies an explanation when its text is missing.
    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        filename = try c.decode(String.self, forKey: .filename)
        previousFilename = try c.decodeIfPresent(String.self, forKey: .previousFilename)
        sha = try c.decode(String.self, forKey: .sha)
        patch = try c.decodeIfPresent(String.self, forKey: .patch)
        unavailable = patch == nil ? "GitHub did not supply a text patch for this file." : nil
    }
}
