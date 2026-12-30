# Tray proof

A tray icon that toggles one window drawn by the pinned GPUI. It is outside the root workspace and ships nothing. All data is synthetic. [Task](../../PLAN-linux-windows.md#s9-s10-proof-a-tray-icon-opens-the-window)

`run_linux.sh x11|sway|sway-normal|mutter <binary> <output>` runs it on Xvfb with Openbox, or on a headless Wayland compositor, with a private session bus and a fake tray watcher. A `RESULT` line records what a desktop did with focus. It does not fail the run.

Each event is one line on stdout. `run_windows.ps1 -Binary <exe> -Out <output>` posts the tray messages to the app on the runner's desktop.

`GHO_TRAY_X11_POPUP=1` opens an override-redirect window on X11. `GHO_TRAY_FORM=layer|x11|normal` forces a window form, and `GHO_TRAY_KEYBOARD=exclusive` changes the layer-shell keyboard mode.
