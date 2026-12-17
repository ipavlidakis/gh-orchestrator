# Shared UI

Design tokens and GPUI components that each feature view uses.

- Put tokens, controls, lists and window chrome in `DesignSystemUI`.
- Put the native menu, text field and icon adapters in `DesignSystemUI-macOS`.
- Depend only on Cores and on crates in this layer.
- Do not import a backend type, a settings type or a feature type.
- Put `extern "C"` and `unsafe` only in a crate whose folder name ends in `-macOS`.
- Start each other crate with `#![forbid(unsafe_code)]`.
- Keep each source file at or below 500 lines.

`python3 script/architecture_check.py` enforces the rules that a script can check. CI runs it. The full rule list is in [the plan](../../PLAN-gpui-redesign.md#dependency-rules).
