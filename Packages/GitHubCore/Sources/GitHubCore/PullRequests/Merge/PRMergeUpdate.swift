/// The state and auto-merge settings GitHub returned after a merge action.
public struct PRMergeUpdate: Decodable, Sendable {
    public let id: String
    public let state: String
    public let autoMergeRequest: PRAutoMergeRequest?
    private enum CodingKeys: String, CodingKey { case id, state, autoMergeRequest }

    init(id: String, state: String, autoMergeRequest: PRAutoMergeRequest?) {
        self.id = id
        self.state = state
        self.autoMergeRequest = autoMergeRequest
    }
    /// Decodes the confirmed merge state, requiring GitHub to include the auto-merge field.
    ///
    /// A null auto-merge field indicates that no automatic merge is scheduled.
    public init(from decoder: any Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        id = try values.decode(String.self, forKey: .id)
        state = try values.decode(String.self, forKey: .state)
        autoMergeRequest = try values.decode(PRAutoMergeRequest?.self, forKey: .autoMergeRequest)
    }
}
