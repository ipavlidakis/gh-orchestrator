// Mockup helpers: theme from the URL hash (#dark) and inline stroke icons.
// The app renders SF Symbols through the native icon port. These paths only stand in for them here.
if (location.hash.includes('dark')) document.documentElement.classList.add('dark');
const ICONS = {
  filter: '<path d="M2.5 4.5h11M4.5 8h7M6.5 11.5h3"/>',
  sort: '<path d="M5 13V3M2.8 5.2 5 3l2.2 2.2M11 3v10M8.8 10.8 11 13l2.2-2.2"/>',
  more: '<circle cx="8" cy="8" r="6"/><path d="M5.3 8h.01M8 8h.01M10.7 8h.01" stroke-width="2"/>',
  right: '<path d="m6 3.5 4.5 4.5L6 12.5"/>',
  down: '<path d="M3.5 6 8 10.5 12.5 6"/>',
  up: '<path d="M3.5 10 8 5.5 12.5 10"/>',
  updown: '<path d="M5 6.2 8 3.4l3 2.8M5 9.8l3 2.8 3-2.8"/>',
  check: '<path d="m3.2 8.4 3.1 3.1 6.5-7"/>',
  okcircle: '<circle cx="8" cy="8" r="6"/><path d="m5.4 8.2 1.9 1.9 3.4-3.8"/>',
  xcircle: '<circle cx="8" cy="8" r="6"/><path d="m5.9 5.9 4.2 4.2M10.1 5.9l-4.2 4.2"/>',
  clock: '<circle cx="8" cy="8" r="6"/><path d="M8 4.8V8l2.2 1.4"/>',
  skip: '<circle cx="8" cy="8" r="6"/><path d="M5.5 8h5"/>',
  dot: '<circle cx="8" cy="8" r="3" fill="currentColor" stroke="none"/>',
  bolt: '<path d="M9 1.8 3.6 9h3.6L6.6 14.2 12.4 7H8.6L9 1.8Z"/>',
  refresh: '<path d="M13 8a5 5 0 1 1-1.6-3.7M13 2.6v2.6h-2.6"/>',
  external: '<path d="M6.5 3.5h-3v9h9v-3M9 3.5h3.5V7M12.3 3.7 7.5 8.5"/>',
  sidebar: '<rect x="2" y="3" width="12" height="10" rx="2"/><path d="M6 3v10"/>',
  search: '<circle cx="7" cy="7" r="4.2"/><path d="m10.2 10.2 3.3 3.3"/>',
  gear: '<circle cx="8" cy="8" r="2.1"/><path d="M8 1.8v1.7M8 12.5v1.7M1.8 8h1.7M12.5 8h1.7M3.6 3.6l1.2 1.2M11.2 11.2l1.2 1.2M12.4 3.6l-1.2 1.2M4.8 11.2l-1.2 1.2"/>',
  bell: '<path d="M4 11.5V7.3a4 4 0 0 1 8 0v4.2l1 1H3l1-1ZM6.7 13.8a1.4 1.4 0 0 0 2.6 0"/>',
  person: '<circle cx="8" cy="8" r="6"/><circle cx="8" cy="6.5" r="2"/><path d="M4.4 12.4c.8-1.5 2-2.2 3.6-2.2s2.8.7 3.6 2.2"/>',
  pulse: '<path d="M1.8 8.5h2.6l1.4-4 2.4 7.4 1.6-5 .9 1.6h3.5"/>',
  eye: '<path d="M1.6 8S4 3.8 8 3.8 14.4 8 14.4 8 12 12.2 8 12.2 1.6 8 1.6 8Z"/><circle cx="8" cy="8" r="1.9"/>',
  plus: '<path d="M8 3.2v9.6M3.2 8h9.6"/>',
  minus: '<path d="M3.2 8h9.6"/>',
  bubble: '<path d="M2.5 4.3a1.8 1.8 0 0 1 1.8-1.8h7.4a1.8 1.8 0 0 1 1.8 1.8v4.9a1.8 1.8 0 0 1-1.8 1.8H7.4l-3 2.5V11h-.1a1.8 1.8 0 0 1-1.8-1.8V4.3Z"/>',
  warning: '<path d="M8 2.3 14.2 13H1.8L8 2.3ZM8 6.4v3.3M8 11.3h.01"/>',
  doc: '<path d="M4 2h5l3 3v9H4V2ZM9 2v3h3"/>',
  folder: '<path d="M1.8 4.2a1 1 0 0 1 1-1h3l1.4 1.5h6a1 1 0 0 1 1 1v6.1a1 1 0 0 1-1 1H2.8a1 1 0 0 1-1-1V4.2Z"/>',
  split: '<rect x="2" y="3" width="12" height="10" rx="2"/><path d="M8 3v10"/>',
  slider: '<path d="M2.5 5h6M11.5 5h2M2.5 11h2M7.5 11h6"/><circle cx="10" cy="5" r="1.5"/><circle cx="6" cy="11" r="1.5"/>',
  branch: '<circle cx="4.5" cy="3.5" r="1.6"/><circle cx="4.5" cy="12.5" r="1.6"/><circle cx="11.5" cy="5.5" r="1.6"/><path d="M4.5 5.1v5.8M11.5 7.1c0 2.4-2.6 2.6-5.6 3.3"/>',
  merge: '<path d="M5 3v10M5 9c4 0 6-1.5 6-4.5"/><circle cx="5" cy="3" r="1.4"/><circle cx="5" cy="13" r="1.4"/><circle cx="11" cy="3.5" r="1.4"/>',
  lock: '<rect x="3.5" y="7" width="9" height="6.5" rx="1.5"/><path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2"/>',
};
function paintIcons(root) {
  root.querySelectorAll('[data-i]').forEach((el) => {
    const [name, ...cls] = el.dataset.i.split(' ');
    const style = el.getAttribute('style') || '';
    el.outerHTML = `<svg class="i ${cls.join(' ')} ${el.className}" style="${style}" viewBox="0 0 16 16" aria-hidden="true">${ICONS[name] || ''}</svg>`;
  });
}
document.addEventListener('DOMContentLoaded', () => paintIcons(document));
// The render script reads this size to set the capture viewport.
window.addEventListener('load', () => {
  const b = document.body.getBoundingClientRect();
  document.documentElement.dataset.size = `${Math.ceil(b.width)}x${Math.ceil(b.height)}`;
});
