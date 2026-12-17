# Composition

This layer connects the features. It owns the root state, the windows and the key bindings.

- Put the root state, the session and the effect vocabulary in `PlatformCompositionCore`.
- Put the GPUI shell, the windows, the key bindings and the app menu in `PlatformCompositionUI`.
- Depend on Features, Shared UI and Cores. Do not depend on the Application.
- A crate in this layer can depend on a `-macOS` crate.
- Start each crate with `#![forbid(unsafe_code)]`.
- Keep each source file at or below 500 lines.

`python3 script/architecture_check.py` enforces the rules that a script can check. CI runs it. The full rule list is in [the plan](../../PLAN-gpui-redesign.md#dependency-rules).
