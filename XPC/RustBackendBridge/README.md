# Signed Rust backend fixture

The fixture uses the ordinary bundled helper and v2 Mach negotiation. The test
must negotiate the `rustFixture` capability before requesting the private offer.
The offer binds the Swift or Rust choice to that physical peer. Only the first
current accepted installation can select the helper's runtime. Rust selection
accepts one synthetic credential and a fixed loopback origin. The runtime
implements only the signed fixture's `GET /user`. Leave the generation variable
unset for ordinary builds. Release generation clears it automatically.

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
runs one hosted test and four independently resigned denial specimens. It
creates an isolated home, owns the loopback server and retains HTTP and Xcode
evidence. The hosted test checks the positive Rust audit, deliberately trips the
Swift guard once, and replaces only the verified helper in that test bundle.
