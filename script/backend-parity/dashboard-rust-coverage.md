# Rust dashboard evidence for #28

The [versioned corpus](../../Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity/scenarios.json) defines the steps. The [Swift reference](../../Packages/GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity/README.md) runs all 27. The Rust [raw replay](replay_dashboard_listing.py) checks exact typed listing results, ordered requests and response byte counts for 16 listing steps. It pins the two bulk body digest pairs with [independent wire expectations](dashboard-wire.json). Admission, abort, and logical account replacement require a transport or scoped runtime in addition to the raw adapter.

| #28 scenario | Rust listing evidence and remaining scope |
| --- | --- |
| observed-100-cold-warm | Both steps have raw replay and signed loopback. The signed fixture checks each 50-row request and response digest, 49,863 bytes, four GraphQL points, copied rows and zero eager detail. |
| global-authored | Raw replay and signed success on the same request as the permission recovery. |
| global-review-and-lazy-revisions | Raw listing replay. The configured signed fixture exercises the listing and local occurrence resolution. The external check, comment, changed-head and changed-session lazy steps belong to #101. |
| observed-dedup-and-partial-denial | Raw listing replay and signed two-page deduplication, ordering and copied warnings. The missing-head detail step belongs to #101. The signed listing already withholds its revision. |
| observed-empty | Raw and signed zero-HTTP listing. |
| global-empty | Raw replay verifies one global request and the empty snapshot. |
| repeated-cursor | Raw replay verifies bounded two-page failure. |
| missing-cursor | Raw replay verifies one-page failure. |
| at-search-cap | Raw replay verifies the accepted boundary. |
| over-search-cap | Raw replay verifies the typed rejection. |
| unscoped-null-row | Raw replay verifies malformed-row rejection. |
| inconsistent-row-denial | Raw replay verifies rejection of inconsistent partial access. |
| http-permission | Signed authored request returns one typed denial with exhausted headers and a future reset. The same request succeeds immediately after recovery. |
| graphql-permission | Raw replay keeps the unscoped GraphQL permission error separate from row/field warnings. |
| primary-throttle | Signed HTTP-200 primary limit, typed GraphQL deadline, zero HTTP before eligibility and resumed listing. |
| secondary-throttle | Bridge transport evidence checks the 429 secondary bucket and zero HTTP during deferral. Shared read policy tests cover secondary limits across read kinds and reconnect. |
| cancel-in-flight | Bridge transport evidence checks explicit listing cancellation and late response rejection. Signed fixture also holds a listing across physical loss and fences publication across reconfiguration. |
| account-switch-in-flight | Raw replay verifies replacement reload. Bridge transport evidence exercises replacement while a page is held and rejects the old response. Signed account retirement denies old revisions, while the configured fixture checks scope replacement on the existing account. |

Signed evidence is for a compile-gated hosted app peer with synthetic credentials and loopback HTTP. The configured path uses the app's existing XPCBackendConnection, including its v2 status bootstrap, configure, refresh and dashboard feed. Production selection and periodic dashboard/notification scheduling are separate integration gates. HTTP-date Retry-After is a shared transport gap. The quota observations are synthetic.

The matrix accounts for all 22 #28 listing steps and five downstream lazy-detail steps. The measured listing work meets #98's signed acceptance gate. #101 owns the five detail steps. #102 owns scheduled lifecycle outside the #28 listing corpus. #105 owns full selectable composition. Its shared HTTP acceptance includes HTTP-date Retry-After, implemented by the full-runtime HTTP adapter owner under [Shared request policy and metrics](../../PLAN-rust-backend.md#operation-and-ownership-acceptance-matrix).
