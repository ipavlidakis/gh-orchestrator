#if BACKEND_NATIVE_PROBE
import AppKit

/// One fixture-only measurement, attached to the diff model before the Files tab opens.
@MainActor
final class BackendFirstPatchProbe {
    let id = UUID().uuidString
    let scenario: String
    private(set) var visiblePath: String?

    init(scenario: String) { self.scenario = scenario }

    func record(_ event: String, fields: [String: any Sendable] = [:]) {
        BackendNativeProbeEvents.emit(event, scenario: scenario, fields: fields)
    }

    func receivedLine(_ body: [String: Any], model: PRDiffModel, web: NSView) {
        guard visiblePath == nil, body["probeID"] as? String == id,
              let path = body["path"] as? String, path == model.selectedPath,
              model.selectedPatch?.patch != nil, !model.collapsed.contains(path),
              web.window?.isVisible == true, !web.isHiddenOrHasHiddenAncestor, !web.visibleRect.isEmpty,
              body["line"] as? Int == 1, let text = body["text"] as? String, ["old", "new"].contains(text),
              let update = body["update"] as? Int, let configureMs = body["configureMs"] as? Double,
              let configureToLineMs = body["configureToLineMs"] as? Double else { return }
        visiblePath = path
        record("useful", fields: [
            "path": path, "line": 1, "text": text, "update": update,
            "configureMs": configureMs, "configureToLineMs": configureToLineMs
        ])
    }

    static let rendererScript = """
    // Measure the first bridge call that supplies the selected patch.
    (() => {
        document.addEventListener('DOMContentLoaded', () => {
            if (window.prDiff) window.webkit.messageHandlers.prDiff.postMessage({ kind: 'firstPatchDocumentReady' });
        }, { once: true });
        let measuredPath;
        window.measureFirstPatch = (probeID, update, path, configure) => {
            if (measuredPath === path) { configure(); return; }
            measuredPath = path;
            const start = performance.now();
            configure();
            const configured = performance.now();
            const root = document.getElementById('diffs');
            const check = () => {
                if (performance.now() - configured > 1000) return;
                const container = Array.from(root.querySelectorAll('diffs-container')).find(element =>
                    element.querySelector('[data-native-header]')?.dataset.nativeHeader === path);
                const bounds = root.getBoundingClientRect();
                for (const line of container?.shadowRoot?.querySelectorAll('[data-line="1"]') ?? []) {
                    const text = line.textContent.trim();
                    if (text !== 'old' && text !== 'new') continue;
                    const code = document.createRange();
                    code.selectNodeContents(line);
                    const rect = code.getBoundingClientRect();
                    const left = Math.max(0, bounds.left, rect.left);
                    const right = Math.min(innerWidth, bounds.right, rect.right);
                    const top = Math.max(0, bounds.top, rect.top);
                    const bottom = Math.min(innerHeight, bounds.bottom, rect.bottom);
                    if (right <= left || bottom <= top || !line.checkVisibility({
                        checkOpacity: true, checkVisibilityCSS: true
                    })) continue;
                    if (document.elementFromPoint((left + right) / 2, (top + bottom) / 2) !== container) continue;
                    window.webkit.messageHandlers.prDiff.postMessage({
                        kind: 'firstPatchLine', probeID, update, path, line: 1, text,
                        configureMs: configured - start, configureToLineMs: performance.now() - configured
                    });
                    return;
                }
                requestAnimationFrame(check);
            };
            requestAnimationFrame(check);
        };
    })();
    """
}
#endif
