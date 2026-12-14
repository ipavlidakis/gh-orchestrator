/// Retains only the cache for the most recently observed credentials.
actor CredentialCache<Value: Sendable> {
    private var generation: UInt64 = 0
    private var cache: Value?

    func value(for generation: UInt64, create: @Sendable () -> Value) -> Value {
        if self.generation == generation, let cache { return cache }
        let cache = create()
        if generation >= self.generation {
            self.generation = generation
            self.cache = cache
        }
        return cache
    }

    func discard(before generation: UInt64) {
        guard generation > self.generation else { return }
        self.generation = generation
        cache = nil
    }
}
