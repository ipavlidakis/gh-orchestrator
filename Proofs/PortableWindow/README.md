# Portable window proof

One window drawn by the pinned GPUI with `gh_design_system`, on Linux (Wayland and X11), Windows and macOS. It holds the GPUI-drawn text field and menu, a monospace line, text, a button, the Octicons in light and dark and a scrolling list of synthetic rows. It exits with an error when the monospace family of the system is not monospace. It is outside the root workspace and ships nothing. [Task](../../PLAN-linux-windows.md#p0-portable-crates-and-a-gpui-window-on-real-machines)

The [Portable crates workflow](../../.github/workflows/portable.yml) builds it on hosted runners, captures the window and fails when the capture is blank.

- `check_window.py <png>` requires the window background, card, primary button and text colours and at least 32 distinct colours. `--self-test` checks the check.
- `capture_linux.sh x11|wayland <binary> <output>` uses Xvfb or headless Sway with Mesa software rendering.
- `capture_windows.ps1 -Binary <exe> -Out <output>` captures from the runner's desktop.

On macOS run `cargo run --locked` in this folder. The window does not take focus and the process exits after two minutes. `screencapture` keeps the display's colour profile, so convert a macOS capture with `sips --matchTo '/System/Library/ColorSync/Profiles/sRGB Profile.icc'` before checking it.

On X11 and Windows the capture scripts click the field and type into it with real input, and fail when its value differs from the expected one. They also open the context menu with a right press and the control menu from its button, drive both with the keyboard and check the chosen entries. Wayland gets no input. A capture does not show that the button or scrolling respond to input.
