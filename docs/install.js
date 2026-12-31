const agent = navigator.userAgent;
const system = /Windows/.test(agent) ? 'windows'
  : /Linux/.test(agent) && !/Android/.test(agent) ? 'linux'
  : 'macos';
document.querySelector(`#system-${system}`).checked = true;

for (const panel of document.querySelectorAll('.panel')) {
  const button = panel.querySelector('.copy-button');
  const commands = panel.querySelector('code');
  const status = panel.querySelector('[role="status"]');

  button.hidden = false;
  button.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(commands.textContent.trim());
      status.textContent = 'Copied. Paste the commands into your terminal.';
    } catch {
      const range = document.createRange();
      range.selectNodeContents(commands);
      const selection = window.getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      status.textContent = 'Clipboard access is unavailable. The commands are selected; copy them manually.';
    }
  });
}
