#if RUST_BACKEND_BRIDGE_TESTS
import Testing

/// The helper reads this bound from the bridge header, which the test target does not import.
let GH_BRIDGE_MAX_SETTINGS_INPUT = 4096

struct RustBackendSettingsHTTPTests {
    @Test func admitsOneRepositoryOnlyByItsExactPath() {
        func admits(_ target: String, post: Bool = false) -> Bool {
            RustBackendSettingsHTTP.url(target: target, post: post, port: 8080) != nil
        }
        #expect(RustBackendSettingsHTTP.url(target: "/repos/Orbit/app.kit_2-x", post: false, port: 8080)?.absoluteString
            == "http://127.0.0.1:8080/repos/Orbit/app.kit_2-x")
        #expect(admits("/repos/Orbit/App/actions/workflows"))
        #expect(!admits("/repos/Orbit/App", post: true))
        for target in [
            "/repos", "/repos/Orbit", "/repos/Orbit/", "/repos//App", "/repos/Orbit/App/", "/repos/Orbit/App?page=2", "/repos/Orbit/App?",
            "/repos/Orbit/..", "/repos/./App", "/repos/Orbit/%2E%2E", "/repos/Orbit/A pp", "/repos/Orbit/App#x", "/repos/Orbit/\u{e9}",
            "/repos/Orbit/App/pulls", "/repos/Orbit/App/actions", "/repos/Orbit/App/contents/README.md", "/users/Orbit/App", "repos/Orbit/App",
            "/repos/Orbit/" + String(repeating: "a", count: 4096)
        ] {
            #expect(!admits(target), "\(target)")
        }
    }
}
#endif
