import GitHubCoreModels

struct PRLifecycleConfirmation {
    let action: PRLifecycleAction
    let expected: PRLifecycleStatus
    var isUnconfirmed = false
    var error: String?
}
