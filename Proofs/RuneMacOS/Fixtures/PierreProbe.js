// The same marker runs in both fixture arms after the bundled Pierre renderer has laid out.
window.proofFirstUsefulDiff = () => {
    const marker = 'new fixture one';
    const root = document.getElementById('diffs');
    let frames = 0;
    const check = () => {
        const container = root.querySelector('diffs-container');
        for (const line of container?.shadowRoot?.querySelectorAll('[data-line="1"]') ?? []) {
            if (!line.textContent.includes(marker)) continue;
            const bounds = root.getBoundingClientRect();
            const rect = line.getBoundingClientRect();
            const left = Math.max(bounds.left, rect.left);
            const right = Math.min(bounds.right, rect.right);
            const top = Math.max(bounds.top, rect.top);
            const bottom = Math.min(bounds.bottom, rect.bottom);
            if (right <= left || bottom <= top) continue;
            if (document.elementFromPoint((left + right) / 2, (top + bottom) / 2) === container) {
                window.webkit.messageHandlers.proofDocument.postMessage({kind: 'useful-diff'});
                return;
            }
        }
        if (++frames < 180) requestAnimationFrame(check);
        else window.webkit.messageHandlers.proofDocument.postMessage({kind: 'diff-timeout'});
    };
    requestAnimationFrame(check);
};
