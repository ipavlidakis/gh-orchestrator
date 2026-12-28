import { CodeView, parsePatchFiles } from '@pierre/diffs';
import { WorkerPoolManager } from '@pierre/diffs/worker';
import { bundledLanguages } from './shiki-local.js';

const post = message => window.webkit.messageHandlers.prDiff.postMessage(message);
const logError = console.error.bind(console);
console.error = (...errors) => {
  logError(...errors);
  post({ kind: 'error', message: errors.map(error => error?.message ?? String(error)).join(' ') });
};
const root = document.getElementById('diffs');
const workerURL = URL.createObjectURL(new Blob([__DIFF_WORKER_SOURCE__], { type: 'text/javascript' }));
const pool = new WorkerPoolManager({
  workerFactory: () => new Worker(workerURL), poolSize: 1, totalASTLRUCacheSize: 8,
  onWorkerError: event => { event.preventDefault(); post({ kind: 'error', message: 'Diff highlighting failed. Press Command-R to retry.' }); },
}, {
  preferredHighlighter: 'shiki-js', theme: { light: 'pierre-light', dark: 'pierre-dark' },
  lineDiffType: 'word', maxLineDiffLength: 1_000, tokenizeMaxLineLength: 1_000,
});
const files = new Map(), patches = new Map(), items = new Map(), failedPatches = new Set();
// Pierre compares a prepared file by identity. An equal new object for the same
// header makes it throw, so each path keeps one object for the life of the page.
const headerFiles = new Map();
const threadsByPath = new Map(), threadHeights = new Map();
let threadVersion = 0, pendingThread;
let threadResizeAnchor, threadResizeFrame, interactionRevision = 0;
let options = { style: 'unified', wraps: false, dark: false }, selectedPath, navigationRevision, hoveredLine, chromeFrame, lastChrome, itemVersion = 0;
const HEADER_HEIGHT = 44;
const extensions = { js: 'javascript', mjs: 'javascript', cjs: 'javascript', ts: 'typescript', kt: 'kotlin', kts: 'kotlin', md: 'markdown', sh: 'shellscript', yml: 'yaml' };

function viewOptions() {
  return {
    diffStyle: options.style, overflow: options.wraps ? 'wrap' : 'scroll',
    themeType: options.dark ? 'dark' : 'light', preferredHighlighter: 'shiki-js',
    theme: { light: 'pierre-light', dark: 'pierre-dark' },
    stickyHeaders: options.stickyHeaders === true, disableErrorHandling: true,
    layout: { paddingTop: 8, paddingBottom: 12, gap: 12 },
    itemMetrics: { diffHeaderHeight: 44, lineHeight: 20, paddingTop: 0, paddingBottom: 0 },
    unsafeCSS: ':host{background:transparent}[data-diffs-header]{background:transparent;border:0;padding:0;height:44px;min-height:44px}:host([data-native-empty-file]) [data-line],:host([data-native-empty-file]) [data-column-number]{display:none}:host([data-native-empty-file]) [data-code]{padding:0;overflow:hidden}',
    renderCustomHeader(_file, context) {
      context.element?.toggleAttribute('data-native-empty-file', context.type === 'file');
      const header = document.createElement('div');
      header.dataset.nativeHeader = context.item.id;
      header.style.cssText = 'height:44px;width:100%;pointer-events:none';
      header.setAttribute('aria-hidden', 'true');
      return header;
    },
    renderAnnotation(annotation) {
      const body = document.createElement('div');
      if (annotation.metadata.threadID) {
        body.dataset.nativeThread = annotation.metadata.threadID;
        body.dataset.path = annotation.metadata.path;
        body.dataset.fileLevel = String(annotation.lineNumber === 0);
        body.style.cssText = `height:${threadHeights.get(annotation.metadata.threadID) ?? 180}px;width:100%;pointer-events:none`;
      } else {
        body.dataset.nativeEmptyBody = annotation.metadata.path;
        body.style.cssText = 'height:36px;width:100%;pointer-events:none';
      }
      body.setAttribute('aria-hidden', 'true');
      return body;
    },
    onPostRender: scheduleChrome,
    onLineEnter(props, context) { hoveredLine = { ...props, path: context.item.id }; scheduleChrome(); },
    enableLineSelection: true, hunkSeparators: 'line-info',
    onSelectedLinesChange(selection) {
      if (!selection) { post({ kind: 'clear-selection' }); return; }
      post({ kind: 'selection', path: selection.id, ...selection.range });
    },
  };
}
// Empty header slots reserve geometry; SwiftUI supplies all visible controls.
function scheduleChrome() {
  if (chromeFrame) return;
  chromeFrame = requestAnimationFrame(() => { chromeFrame = undefined; syncChrome(); });
}
function syncChrome() {
  const bounds = root.getBoundingClientRect();
  const headers = Array.from(root.querySelectorAll('[data-native-header]')).flatMap(header => {
    const rect = header.getBoundingClientRect();
    const body = header.closest('diffs-container')?.querySelector('[data-native-empty-body]')?.getBoundingClientRect();
    const bottom = body && body.height > 0 ? Math.max(rect.bottom, body.bottom) : rect.bottom;
    if (bottom <= bounds.top || rect.top >= bounds.bottom) return [];
    // Pierre keeps the header at the top until the end of its file pushes it off.
    const item = header.closest('diffs-container')?.getBoundingClientRect();
    const pinned = options.stickyHeaders === true && !!item && item.top < bounds.top - 0.5;
    return [{ path: header.dataset.nativeHeader, x: rect.left, y: rect.top, width: rect.width, height: bottom - rect.top, pinned }];
  });
  const visiblePath = view.getRenderedItems().find(entry => {
    const rect = entry.element.getBoundingClientRect();
    return rect.bottom > bounds.top + 1 && rect.top < bounds.bottom;
  })?.id;
  let comment = null;
  if (hoveredLine?.lineElement.isConnected) {
    const line = hoveredLine.lineElement.getBoundingClientRect(), number = hoveredLine.numberElement.getBoundingClientRect();
    const pinned = headers.find(header => header.pinned && header.path === hoveredLine.path);
    if (line.top >= (pinned ? pinned.y + HEADER_HEIGHT : bounds.top) && line.bottom <= bounds.bottom) comment = {
      path: hoveredLine.path, line: hoveredLine.lineNumber, side: hoveredLine.annotationSide === 'deletions' ? 'LEFT' : 'RIGHT',
      x: number.right - 12, y: line.top + (line.height - 24) / 2, width: 24, height: 24,
    };
  }
  const threads = Array.from(root.querySelectorAll('[data-native-thread]')).flatMap(element => {
    const rect = element.getBoundingClientRect();
    return rect.height > 0 && rect.bottom > bounds.top && rect.top < bounds.bottom
      ? [{ id: element.dataset.nativeThread, path: element.dataset.path, fileLevel: element.dataset.fileLevel === 'true', x: rect.left, y: rect.top, width: rect.width, height: rect.height }] : [];
  });
  const message = { kind: 'chrome', headers, threads, comment, visiblePath }, key = JSON.stringify(message);
  if (key !== lastChrome) { lastChrome = key; post(message); }
}
const view = new CodeView(viewOptions(), pool);
view.setup(root);
pool.initialize().then(() => view.render(true)).catch(error => post({ kind: 'error', message: error.message || 'Diff highlighting could not start. Press Command-R to retry.' }));

function itemFor(file, patch) {
  const oldPath = file.changeType === 'ADDED' ? '/dev/null' : 'a/file';
  const newPath = file.changeType === 'DELETED' ? '/dev/null' : 'b/file';
  const parsed = parsePatchFiles(`diff --git a/file b/file\n--- ${oldPath}\n+++ ${newPath}\n${patch.patch}\n`, patch.sha + ':' + file.path, true);
  if (parsed.length !== 1 || parsed[0].files.length !== 1) throw new Error('Unexpected patch structure');
  const diff = parsed[0].files[0]; diff.name = file.path; diff.prevName = patch.previous_filename;
  const ext = file.path.split('.').pop().toLowerCase(), lang = extensions[ext] ?? ext;
  diff.lang = Object.hasOwn(bundledLanguages, lang) ? lang : 'text';
  return { type: 'diff', id: file.path, fileDiff: diff, version: ++itemVersion };
}

window.prDiff = {
  setThreads(threads) {
    threadsByPath.clear(); threadVersion++;
    const active = new Set(threads.map(thread => thread.id));
    for (const id of threadHeights.keys()) if (id !== 'viewer-permalink' && !active.has(id)) threadHeights.delete(id);
    for (const thread of threads) {
      const group = threadsByPath.get(thread.path) ?? [];
      group.push(thread); threadsByPath.set(thread.path, group);
    }
  },
  setThreadHeight(id, height) {
    if (!Number.isFinite(height) || height <= 0 || height > 100_000 || threadHeights.get(id) === height) return;
    const bounds = root.getBoundingClientRect();
    if (!threadResizeAnchor) {
      const element = Array.from(root.querySelectorAll('[data-native-thread]')).find(element => {
        const rect = element.getBoundingClientRect();
        return rect.bottom > bounds.top && rect.top < bounds.bottom;
      });
      if (element) threadResizeAnchor = { id: element.dataset.nativeThread, top: element.getBoundingClientRect().top, interaction: interactionRevision };
    }
    threadHeights.set(id, height);
    for (const element of root.querySelectorAll('[data-native-thread]')) if (element.dataset.nativeThread === id) element.style.height = `${height}px`;
    if (!threadResizeFrame) threadResizeFrame = requestAnimationFrame(() => {
      threadResizeFrame = requestAnimationFrame(() => {
        const anchor = threadResizeAnchor;
        threadResizeAnchor = undefined; threadResizeFrame = undefined;
        const element = anchor && Array.from(root.querySelectorAll('[data-native-thread]')).find(element => element.dataset.nativeThread === anchor.id);
        if (element && anchor.interaction === interactionRevision) {
          root.scrollTop += element.getBoundingClientRect().top - anchor.top;
          view.render(true);
        }
        syncChrome();
      });
    });
    scheduleChrome();
  },
  clearHover() { hoveredLine = undefined; scheduleChrome(); },
  setFiles(nextFiles, nextPatches, reset = true) {
    if (reset) { files.clear(); patches.clear(); items.clear(); failedPatches.clear(); }
    for (const file of nextFiles) files.set(file.path, file);
    for (const patch of nextPatches) {
      if (patches.get(patch.filename)?.patch !== patch.patch) { items.delete(patch.filename); failedPatches.delete(patch.filename); }
      patches.set(patch.filename, patch);
    }
  },
  configure(paths, state, nextOptions) {
    const changedOptions = options.style !== nextOptions.style || options.wraps !== nextOptions.wraps || options.dark !== nextOptions.dark || options.stickyHeaders !== nextOptions.stickyHeaders;
    options = nextOptions;
    const nextSelectedPath = paths.includes(state.selectedPath) ? state.selectedPath : undefined;
    const changedSelection = selectedPath !== nextSelectedPath || navigationRevision !== state.navigationRevision;
    navigationRevision = state.navigationRevision;
    selectedPath = nextSelectedPath;
    if (changedSelection) pendingThread = state.threadID ? { id: state.threadID, path: state.selectedPath } : undefined;
    hoveredLine = undefined;
    if (changedOptions) view.setOptions(viewOptions());
    document.documentElement.dataset.theme = options.dark ? 'dark' : 'light';
    const collapsed = new Set(state.collapsed);
    view.setItems(paths.filter(path => files.has(path)).map(path => {
      let entry = items.get(path);
      const patch = patches.get(path);
      // An already-loaded patch can replace the placeholder when its file expands.
      if (entry?.item.type !== 'diff' && !collapsed.has(path) && patch?.patch && !failedPatches.has(path)) {
        try {
          entry = { item: itemFor(files.get(path), patch) };
          items.set(path, entry);
        } catch (error) {
          failedPatches.add(path);
          post({ kind: 'file-error', path, message: error.message || 'This patch could not be rendered. Open it on GitHub.' });
        }
      }
      if (entry?.item.type === 'diff') {
        if (entry.item.collapsed !== collapsed.has(path)) entry.item = { ...entry.item, collapsed: collapsed.has(path), version: ++itemVersion };
        if (entry.threadVersion !== threadVersion) {
          const annotations = (threadsByPath.get(path) ?? []).flatMap(thread => {
            const side = thread.side, prefix = side === 'deletions' ? 'deletion' : 'addition';
            const inPatch = entry.item.fileDiff.hunks.some(hunk => thread.line >= hunk[prefix + 'Start'] && thread.line < hunk[prefix + 'Start'] + hunk[prefix + 'Count']);
            if (!inPatch && thread.lineOnly) return [];
            return [{ side, lineNumber: inPatch ? thread.line : 0, metadata: { threadID: thread.id, path } }];
          });
          entry.item = { ...entry.item, annotations, version: ++itemVersion }; entry.threadVersion = threadVersion;
        }
        return entry.item;
      }
      const headerOnly = collapsed.has(path) || !patches.has(path) || failedPatches.has(path);
      if (!entry) {
        if (!headerFiles.has(path)) headerFiles.set(path, { name: path, contents: '' });
        entry = { item: { type: 'file', id: path, file: headerFiles.get(path) } };
        items.set(path, entry);
      }
      if (entry.item.collapsed !== headerOnly || entry.threadVersion !== threadVersion) {
        entry.item = { ...entry.item, collapsed: headerOnly,
          annotations: headerOnly ? [] : [{ lineNumber: 0, metadata: { path } }, ...(threadsByPath.get(path) ?? []).filter(thread => !thread.lineOnly).map(thread => ({ lineNumber: 0, metadata: { threadID: thread.id, path } }))], version: ++itemVersion };
        entry.threadVersion = threadVersion;
      }
      return entry.item;
    }));
    view.render(true);
    if (pendingThread) {
      const entry = items.get(pendingThread.path)?.item;
      const annotation = entry?.annotations?.find(annotation => annotation.metadata.threadID === pendingThread.id);
      if (annotation && !entry.collapsed) {
        view.scrollTo(annotation.lineNumber > 0
          ? { type: 'line', id: entry.id, lineNumber: annotation.lineNumber, side: annotation.side, align: 'start', behavior: 'instant' }
          : { type: 'item', id: entry.id, align: 'start', behavior: 'instant' });
        view.render(true);
        const slot = Array.from(root.querySelectorAll('[data-native-thread]')).find(element => element.dataset.nativeThread === pendingThread.id);
        if (slot) { root.scrollTop += slot.getBoundingClientRect().top - root.getBoundingClientRect().top - 12 - (options.stickyHeaders === true ? HEADER_HEIGHT : 0); view.render(true); pendingThread = undefined; }
      }
    } else if (changedSelection && state.focus && selectedPath) {
      const header = Array.from(root.querySelectorAll('[data-native-header]')).find(element => element.dataset.nativeHeader === selectedPath)?.getBoundingClientRect();
      const item = view.getRenderedItems().find(entry => entry.id === selectedPath)?.element.getBoundingClientRect();
      const bounds = root.getBoundingClientRect();
      if (!header || header.top < bounds.top || (options.stickyHeaders === true && item && item.top < bounds.top) || header.bottom > bounds.bottom) {
        view.scrollTo({ type: 'item', id: selectedPath, align: 'start', behavior: 'instant' });
        view.render(true);
      }
    }
    syncChrome();
  },
};
root.addEventListener('scroll', () => { hoveredLine = undefined; scheduleChrome(); }, { passive: true });
for (const event of ['wheel', 'pointerdown', 'keydown', 'touchstart']) root.addEventListener(event, () => { interactionRevision++; }, { passive: true });
new ResizeObserver(scheduleChrome).observe(root);
window.addEventListener('pagehide', () => { view.cleanUp(); pool.terminate(); URL.revokeObjectURL(workerURL); });
window.addEventListener('error', event => {
  const location = event.filename && event.lineno ? ` (${event.filename}:${event.lineno}:${event.colno})` : '';
  post({ kind: 'error', message: (event.error?.message || event.message || 'Diff rendering failed. Press Command-R to retry.') + location });
});
window.addEventListener('unhandledrejection', event => post({ kind: 'error', message: event.reason?.message || 'Diff rendering failed. Press Command-R to retry.' }));

