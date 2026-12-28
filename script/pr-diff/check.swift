// Runs the bundled diff page in an offscreen web view. Each step repeats the
// calls of ViewerDocument.flushFiles. Usage: swift script/pr-diff/check.swift [PRDiff.js]
import AppKit
import WebKit

final class Page: NSObject, WKNavigationDelegate, WKScriptMessageHandler {
    var loaded = false
    var errors: [String] = []
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { loaded = true }
    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let body = message.body as? [String: Any], (body["kind"] as? String)?.contains("error") == true else { return }
        errors.append(body["message"] as? String ?? "unknown")
    }
}

func wait(_ seconds: Double = 5, until done: () -> Bool) {
    let end = Date(timeIntervalSinceNow: seconds)
    while !done(), Date() < end { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)) }
}

let resources = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appending(path: "../../App/Resources")
let bundle = CommandLine.arguments.dropFirst().first.map { URL(fileURLWithPath: $0) } ?? resources.appending(path: "PRDiff.js")
let html = try String(contentsOf: resources.appending(path: "PRDiff.html"), encoding: .utf8)
    .replacingOccurrences(of: "__NONCE__", with: "check")
    .replacingOccurrences(of: "__SCRIPT__", with: String(contentsOf: bundle, encoding: .utf8))
let setup = """
    window.F = ['a/x.sh', 'a/y.sh', 'z.md'].map(path => ({ path, changeType: 'MODIFIED' }));
    window.A = F.map(file => file.path);
    window.P = A.map(filename => ({ filename, sha: 's' + filename, patch: '@@ -1 +1,2 @@\\n a\\n+b' }));
    window.T = [{ id: 't', path: A[0], line: 1, side: 'additions' }];
    window.send = (files, patches, reset, collapsed, { release = false, threads = [] } = {}) => {
      const state = { collapsed, navigationRevision: 1, selectedPath: A[0], focus: false, threadID: null };
      const options = { style: 'unified', wraps: false, dark: false, stickyHeaders: true };
      if (release) prDiff.configure([], state, options);
      prDiff.setFiles(files, patches, reset);
      prDiff.setThreads(threads);
      prDiff.setThreadHeight('viewer-permalink', 1);
      prDiff.configure(A, state, options);
    };
    """
// `release` is true where the host reports a change between a header and a diff.
let scenarios: [(String, [String])] = [
    ("patches arrive while every file is viewed", ["send(F, [], true, A)", "send([], P, false, A)"]),
    ("a viewed file opens after that", ["send(F, [], true, A)", "send([], P, false, A)", "send([], [], false, A.slice(1), { release: true })"]),
    ("some files are viewed", ["send(F, [], true, A.slice(1))", "send([], P, false, A.slice(1), { release: true })"]),
    ("a file becomes viewed before its patch arrives", ["send(F, [], true, [])", "send([], [], false, A)", "send([], P, false, A)"]),
    ("a refresh while every file is viewed", ["send(F, P, true, A)", "send(F, P, true, A)", "send(F, P, true, A)"]),
    ("a refresh while some files are viewed", ["send(F, P, true, A.slice(1))", "send(F, P, true, A.slice(1))"]),
    ("a refresh while files are open", ["send(F, P, true, [])", "send(F, P, true, [])"]),
    ("a refresh after an open file became viewed", ["send(F, P, true, [])", "send([], [], false, A)", "send(F, P, true, A, { release: true })"]),
    ("a file without a text patch", ["send(F, [], true, A)", "send([], [{ filename: A[0], sha: 's' }], false, A)", "send([], [], false, [])"]),
    ("a thread on a viewed file", ["send(F, [], true, A)", "send([], [], false, A, { threads: T })", "send([], P, false, A, { threads: T })"]),
]

var failures = 0
for (name, steps) in scenarios {
    let page = Page()
    let configuration = WKWebViewConfiguration()
    configuration.websiteDataStore = .nonPersistent()
    configuration.userContentController.add(page, name: "prDiff")
    let web = WKWebView(frame: NSRect(x: 0, y: 0, width: 900, height: 700), configuration: configuration)
    web.navigationDelegate = page
    web.loadHTMLString(html, baseURL: nil)
    wait { page.loaded }
    var error = page.loaded ? nil : "The page did not load."
    for step in [setup] + steps where error == nil {
        var finished = false
        web.callAsyncJavaScript(step, arguments: [:], in: nil, in: .page) { result in
            if case .failure(let failure) = result {
                error = (failure as NSError).userInfo["WKJavaScriptExceptionMessage"] as? String ?? failure.localizedDescription
            }
            finished = true
        }
        wait { finished }
        if !finished { error = "No answer from the page." }
        wait(0.15) { false }
    }
    error = error ?? page.errors.first
    if error != nil { failures += 1 }
    print("\(error == nil ? "ok  " : "FAIL") \(name)\(error.map { ": " + $0 } ?? "")")
}
exit(failures == 0 ? 0 : 1)
