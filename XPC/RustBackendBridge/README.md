# Signed Rust backend fixture

The fixture uses the ordinary bundled helper and v2 Mach negotiation. The test
must negotiate the `rustFixture` capability before requesting the private offer.
The offer binds the Swift or Rust choice to that physical peer. Only the first
current accepted installation can select the helper's runtime. Rust selection
accepts one synthetic credential and a fixed loopback origin. The runtime
implements the signed fixture's conditional `GET /user`. The same opt-in
build also offers a separate `accountCheckFixture` capability to a signed-out
peer. It permits only one `GET /user` with the supplied synthetic token and
denies private authenticated installation on that peer. Leave the generation variable unset
for ordinary builds. Release generation clears it automatically.

The separate `rustDashboardFixture` capability admits the observed, authored
and review-requested listing commands and resolves an issued v2 dashboard
reference locally. The signed fixture runs one bounded staged refresh at a
time. It uses the sealed synthetic session and one loopback port per helper
incarnation. Request terms and page size are per-fixture inputs. The helper
uses the session's account/configuration generation for issued references.

## Internal bridge

`BackendBridge.h` defines the process-local ABI. Swift serializes the calls on
the service state actor and owns the handle lifetime. Commands borrow bounded
buffers. Rust retains only owned values and returns bounded events copied into
Swift storage. Each accepted operation reserves one terminal result. The host
keeps the active subscriber, attempt and timer identities separate. Its private
credential owner holds the invalidation gate through URLSession task registration
and start. Transport callbacks carry value IDs to the state actor.

The Rust adapter uses the existing coordinator for coalescing, conditional
validation, throttling, retry and lease retirement. The fixture classifies REST
rate counters, reset epochs and integer Retry-After. The app and helper sign and
negotiate through existing code. Keychain material and authorization headers stay
on the Swift side. Swift supplies bounded status, headers and body. Redirects and
ambient URLSession credentials and caches are disabled.

Internal bridge version 2 binds the selected authenticated fixture to the
first successful install. Dashboard START sends the Rust-authored GraphQL
body after `/graphql`. A refresh keeps one pinned read scope through all
pages and commits only after bounded snapshot encoding. Detachment cancels
work and preserves the same account's committed catalog. Rejection, account
retirement or a different installed account fences the references.

The exclusive `rustSettingsFixture` capability admits the standard v2
repository discovery and Settings reads through install mode 2 and bridge
command 13. It uses the same coordinator, transport effects, cancellation and
terminal framing as the other signed fixtures. The helper uses the sealed
synthetic token and translates only the Settings REST and GraphQL targets at
the installed loopback origin. The ABI permits four logical Settings readers
and at most 32 concurrent attempts.

Settings buffers start with byte version 1 and a one-byte projection tag.
Read inputs select discovery, one repository check, workflow catalog, sampled
job names, Insights, or the nil and non-nil compatibility cursor paths. Repository input adds a
length-prefixed UTF-8 repository name. Job names and Insights add a signed
64-bit workflow ID. Insights adds the optional job selection and the two
calendar-resolved query bounds. Text lengths are 16-bit. Timestamps use signed
64-bit epoch seconds and unsigned 32-bit nanoseconds. All integers and float
bit patterns are big endian. Reply collections use 32-bit counts. Buffers
are bounded at 4 KiB for input and 1 MiB for replies.

Each read names one of three response bounds. The bridge selects the start
event, and the host and Rust apply the same bound to that attempt:

| Start event | Bound | Reads |
| --- | --- | --- |
| 1 | 256 KiB | Dashboard listings, single objects, confirmations and other notification reads |
| 11 | 4 MiB | Settings catalogs, dashboard details, notification job pages, and the viewer's Files catalog, Checks and Conversation pages |
| 12 | 8 MiB | Viewer patch pages |

GitHub sends the complete repository, run or job object for each of up to 100
rows. A run object is about 14 KB, so a full run page is about 1.4 MB. The
largest patch page measured on this repository is about 0.8 MB. 8 MiB leaves
ten times that, and stays below the frontend's 16 MiB limit for one diff. The
core decoders use the same constants. A larger response ends the attempt with the size-limit error, and a
retry starts a new attempt. Writes, their confirmations, job logs and the
account check keep their own bounds. Most replies fit the host's 1 MiB result
buffer. For a larger patch page, `gh_bridge_next` returns SMALL and the host
retries with the required size, up to 8 MiB.

A repository check reads one
object from `/repos/{owner}/{name}` and keeps the ordinary bound. When GitHub
attributes a Settings 403 to an OAuth app restriction, SAML single sign-on or
an IP allow list, terminal code 24 carries that reason instead of the status.

In Settings mode, Swift supplies its serial callback only for the lifetime of
`gh_bridge_apply_with_settings`. The callback copies strings into owned values,
applies Foundation date and URL conversions and localized collation, and
resolves day boundaries with the same calendar used for the query period. The
Rust driver checks the coordinator's current scope before decode and terminal
publication. Swift checks the original connection and generation before
returning the corresponding typed v2 result.

Dashboard buffers use big-endian integers and UUIDs in network byte order.
Text is prefixed by a 16-bit UTF-8 byte count. Optional fields start with a
one-byte presence flag. Inputs begin with the current configuration UUID and
64-bit epoch. List adds one-byte category, page size and repository count,
then the repository strings. Resolve adds the reference's incarnation,
account, configuration, epoch, category, ID, address and head. An address
contains two strings and a signed 64-bit number. A listing reply starts with
16-bit row and warning counts, followed by typed rows and warnings in the
order consumed by `RustBackendDashboardCodec`. Dates and URLs cross as text
for Foundation conversion. The bridge caps command input at 4 KiB, at most
16 repositories of up to 200 bytes each, and a response or snapshot at 256 KiB.

HTTP-200 GraphQL limits recognize the Swift classifier's type, extension
and message markers, with secondary markers taking priority. The coordinator
retains the GraphQL bucket and deadline. For 403 and 429, the adapter uses the
bounded error envelope's messages and applies the Swift classifier's message
and permission precedence. The dashboard fixture verifies a permission 403
against exhausted quota with a future reset. HTTP-date Retry-After remains
outside the fixture.

The exclusive `rustViewerFilesFixture` capability admits the configured
dashboard checkpoint and the existing viewer v2 Files and patch reads. Binding
requires the original dashboard subscriber, the complete issued reference and
its current physical peer and generation. ABI v2 tag 14 reuses the dashboard
install mode. Bind uses the existing reference envelope. Catalog and patch
commands carry the current configuration and epoch, followed by the optional
catalog cursor or the patch page number and expected PR node, base and head.
Clear cancels the bound logical read and discards any staged REST page.

Rust admits all three requests through the shared read coordinator. It holds a
REST page until a separate GraphQL revision reply matches the catalog revision
and then returns the validated representation. This fixture allows only the configured synthetic loopback
GraphQL and repository Files paths. Swift converts the validated result to
the existing wire DTOs and seals each continuation chunk on the original peer.
Unbind, cancellation, generation changes and peer replacement discard the
fixture's continuation state.

The exclusive `rustDashboardActionsFixture` capability enables dashboard
listing and v2 Actions details using install mode 3. ABI v2 tag 15 takes the
dashboard resolve payload followed by the positive 64-bit target ID. Codes
0 and 1 select a run or job. Code 2 selects a job and appends the expected
64-bit run ID. The Rust dashboard catalog resolves the complete occurrence
before the shared coordinator sends the bounded loopback reads. The
existing platform callback supplies date and URL conversions for the
accepted operation token.

A successful terminal starts with the permission and retry-limit flags,
followed by run ID, attempt, status, optional conclusion and optional URL.
A job-presence flag precedes the optional job's ID, optional attempt,
status, optional conclusion and optional URL. Optional fields start with a
presence flag. Integer and UTF-8 fields follow the dashboard framing.
Generation, physical lease and cancellation fence completion. Viewer
origins and log opens require their own signed fixtures.

The exclusive `rustViewerActionsFixture` uses install mode 4 and tag 14
bind and clear to attach one viewer to its verified dashboard checkpoint and
physical peer. Tag 14 code 4 takes configuration and epoch, then an optional
cursor. Its reply prefixes the Checks JSON validated by Rust with a presence
flag and the optional 16-byte occurrence ID. A changed continuation head
retires the occurrence and reports terminal code 21.

Tag 15 in mode 4 takes the current configuration and epoch, followed by
the viewer occurrence's incarnation, account, configuration, epoch, ID,
address, head and optional base. The existing target IDs follow that
reference. Mode 4 implies pull request scope for the exact encoded address.
Rust resolves the complete occurrence through the bound viewer's Checks
authority before admission and each continuation. Both modes return the
same Actions details payload.

## Verify

Use the task's artifact environment and Rust 1.91.1 with both Darwin targets.
Run the bridge's Cargo tests with a separate target directory. Build the universal
archive using `script/build_rust_backend_bridge.sh` and provide its absolute
output directory as `TUIST_RUST_BACKEND_FIXTURE_DIR` when generating the project.
The ordinary app and test host have no Rust link dependency.

Build for testing with Developer ID signing in Release, `ENABLE_TESTABILITY=YES`,
`EXCLUDED_SOURCE_FILE_NAMES="SettingsRenderingTests.swift DesignParityRenderingTests.swift"`
and `LD_RUNPATH_SEARCH_PATHS='$(inherited) @executable_path/../Frameworks'`, as in
the hosted dashboard fixture. Run `script/verify_rust_backend_bridge.sh` with the
generated xctestrun, its DerivedData path and the signing identity. The script
runs the hosted user, raw dashboard, configured dashboard, Settings, and viewer Files
fixtures and four independently resigned denial specimens against each fixture
capability. It
creates an isolated home, owns the loopback server and retains HTTP and Xcode
evidence. The hosted test checks the positive Rust audit, deliberately trips the
Swift guard once, and replaces only the verified helper in that test bundle.
The dashboard test checks the two pinned #28 request and response digest
pairs, local reference occurrence checks, zero eager detail and empty-scope
HTTP, partial warnings, lease loss, bounded admission and GraphQL eligibility.
Both bulk runs verify the four-point quota delta. An authored listing verifies
that a permission 403 leaves the same request immediately eligible.
The configured fixture uses the existing app connection, including its status
bootstrap, configure, refresh and subscription feed. It tests the review-requested
listing, last-good snapshots, equivalent reconnect and cancellation on a scope
change. Configure starts one Rust refresh, and later explicit refreshes use the
same owner. Periodic dashboard and notification scheduling belong to #102.
The viewer Files fixture replays the six-request Swift baseline and verifies
the later patch's old-line marker across 64 KiB v2 chunks. It rejects stale
revisions, wrong offsets and continuations after cancellation or peer
replacement without extra HTTP.
### Bounded Actions log fixture

`rustActionsLogPreviewFixture` is an opt-in companion to exactly one exclusive
Actions fixture and the v2 Actions capability. Its install flag (256) is valid
with modes 3 and 4 and is fixed for the runtime. Only a successful details
terminal from an eligible completed job returns a log ticket. The service
keeps that ticket behind the v2 opaque selection and binds it to the originating
peer, configuration, and occurrence. Both ticket stores are bounded.

Tag 16 opens a ticket with the current configuration and epoch, or clears
tickets and cancels the active log. Event tag 4 carries either the API target
(limit zero) or a storage URL (limit 65,536). Only the signed fixture adapter
maps fixed synthetic targets to the installed loopback endpoint. Both actual
task starts pass the physical lease gate. Tag 17 completes the effect with a
status and bounded bytes, and the original selection is revalidated before the
next effect or terminal preview. Terminal log failures use code 22. Success
carries a truncation byte and transient UTF-8 preview of at most 400 lines.
ABI layout and version are unchanged.
