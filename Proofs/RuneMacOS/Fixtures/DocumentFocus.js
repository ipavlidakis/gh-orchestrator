(() => {
    const stops = () => {
        const diff = document.getElementById('diffs');
        return diff ? [diff] : Array.from(document.querySelectorAll('[data-proof-tab-stop]'));
    };
    window.proofFocusEntry = (backward, sequential) => {
        const nodes = stops();
        if (sequential || !nodes.includes(document.activeElement)) {
            (backward ? nodes.at(-1) : nodes[0])?.focus({preventScroll: true});
        }
    };
    window.proofTabNeedsNativeExit = backward => {
        const nodes = stops();
        const active = nodes.indexOf(document.activeElement);
        const next = active < 0 ? (backward ? nodes.length - 1 : 0) : active + (backward ? -1 : 1);
        if (next < 0 || next >= nodes.length) {
            if (active >= 0) nodes[active].blur();
            return true;
        }
        nodes[next].focus({preventScroll: true});
        return false;
    };
    document.addEventListener('focusin', event => {
        if (stops().includes(event.target)) {
            window.webkit.messageHandlers.proofDocument.postMessage({kind: 'focus-entered', target: event.target.id});
        }
    });
})();
