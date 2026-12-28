/// A repository label.
public struct PRLabel: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public let name: String
    /// Six hexadecimal RGB digits.
    public let color: String
    public let description: String?
}
