import GitHubCoreModels

struct PRCommentEditDraft {
    let target: PRCommentTarget
    let threadID: String?
    let path: String?
    var original: PRCommentVersion
    var body: String
    var uncertainBody: String?
    var error: String?
    var needsCurrentComment = false

    var resources: Set<PRReadResource> {
        if let threadID { [.threads, .replies(threadID: threadID), .listing] }
        else { [.activity, .listing] }
    }
}
