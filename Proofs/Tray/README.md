# Tray proof

A tray icon that toggles one window drawn by the pinned GPUI. It is outside the root workspace and ships nothing. All data is synthetic. [Task](../../PLAN-linux-windows.md#s9-s10-proof-a-tray-icon-opens-the-window)

`run_linux.sh x11|sway|weston|mutter <binary> <output>` runs it on Xvfb with Openbox, or on a headless Wayland compositor, with a private session bus and a fake tray watcher. A `RESULT` line records what a desktop did with focus. It does not fail the run.

Each event is one line on stdout. `GHO_TRAY_FORM=layer|x11|normal` forces a window form, and `GHO_TRAY_KEYBOARD=exclusive` changes the layer-shell keyboard mode.
