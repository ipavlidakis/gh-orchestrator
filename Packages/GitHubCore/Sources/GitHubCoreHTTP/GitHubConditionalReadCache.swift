import GitHubCoreModels
import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

package struct GitHubConditionalReadCache<Key: Hashable> {
    let policy: GitHubReadPolicy
    private var entries: [Key: Entry] = [:]
    private var order: [Key] = []
    private var bytes = 0

    package init(policy: GitHubReadPolicy) {
        self.policy = policy
    }

    package mutating func entry(for key: Key, now: Date) -> Entry? {
        guard let entry = entries[key] else { return nil }
        guard now < entry.validatedAt.addingTimeInterval(policy.cacheLifetime) else {
            remove(key)
            return nil
        }
        markRecentlyUsed(key)
        return entry
    }

    package mutating func store(
        _ data: Data,
        response: HTTPURLResponse,
        for key: Key,
        revalidating previous: Entry?,
        now: Date
    ) {
        remove(key)
        guard policy.maximumCachedResponses > 0, policy.cacheLifetime > 0,
              !data.isEmpty, data.count <= policy.maximumCachedBytes,
              header("Cache-Control", response)?.lowercased().contains("no-store") != true,
              header("Vary", response) != "*" else { return }

        let etag = header("ETag", response) ?? previous?.etag
        let lastModified = header("Last-Modified", response) ?? previous?.lastModified
        guard etag != nil || lastModified != nil else { return }

        while let oldest = order.first,
              entries.count >= policy.maximumCachedResponses || bytes > policy.maximumCachedBytes - data.count {
            remove(oldest)
        }
        entries[key] = Entry(data: data, etag: etag, lastModified: lastModified, validatedAt: now)
        bytes += data.count
        order.append(key)
    }

    package mutating func remove(_ key: Key) {
        guard let removed = entries.removeValue(forKey: key) else { return }
        bytes -= removed.data.count
        order.removeAll { $0 == key }
    }

    package mutating func remove(where matches: (Key) -> Bool) {
        for key in order.filter(matches) { remove(key) }
    }

    private mutating func markRecentlyUsed(_ key: Key) {
        order.removeAll { $0 == key }
        order.append(key)
    }

    private func header(_ field: String, _ response: HTTPURLResponse) -> String? {
        guard let value = response.value(forHTTPHeaderField: field)?.trimmingCharacters(in: .whitespacesAndNewlines),
              !value.isEmpty else { return nil }
        return value
    }

    package struct Entry {
        package let data: Data
        let etag: String?
        let lastModified: String?
        let validatedAt: Date

        package func applyValidator(to request: inout URLRequest) {
            if let etag {
                request.setValue(etag, forHTTPHeaderField: "If-None-Match")
            } else if let lastModified {
                request.setValue(lastModified, forHTTPHeaderField: "If-Modified-Since")
            }
        }
    }
}
