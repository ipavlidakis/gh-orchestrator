struct ActionsInsightsJobResult: Sendable {
    let jobs: [Job]
    let isCapped: Bool

    struct Job: Sendable {
        let name: String
        let record: ActionsInsightsRecord?
    }
}
