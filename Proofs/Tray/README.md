# Tray proof

A tray icon that toggles one window drawn by the pinned GPUI. It is outside the root workspace and ships nothing. All data is synthetic. [Task](../../PLAN-linux-windows.md#s9-s10-proof-a-tray-icon-opens-the-window)

Only the Windows part is left, until the app has its Windows tray icon. [`tray_linux.sh`](../../Applications/desktop/check/tray_linux.sh) checks the Linux tray on the app itself.

Each event is one line on stdout. `run_windows.ps1 -Binary <exe> -Out <output>` posts the tray messages to the app on the runner's desktop.
