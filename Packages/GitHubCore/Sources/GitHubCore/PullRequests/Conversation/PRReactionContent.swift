/// The reactions GitHub supports on pull request comments and reviews.
public enum PRReactionContent: String, Codable, CaseIterable, Sendable {
    case thumbsUp = "THUMBS_UP", thumbsDown = "THUMBS_DOWN", laugh = "LAUGH", hooray = "HOORAY"
    case confused = "CONFUSED", heart = "HEART", rocket = "ROCKET", eyes = "EYES"
}
