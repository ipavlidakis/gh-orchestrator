# Cores

Portable domain values and contracts for the Rust frontend. This is the lowest layer.

- Put values, settings, routes, ports and wire types here.
- Do not depend on GPUI.
- Do not depend on a crate in Shared UI, Features, Composition or the Application.
- Put `extern "C"` and `unsafe` only in a crate whose folder name ends in `-macOS`.
- Start each other crate with `#![forbid(unsafe_code)]`.
- Keep each source file at or below 500 lines.

`python3 script/architecture_check.py` enforces the rules that a script can check. CI runs it. The full rule list is in [the plan](../../PLAN-gpui-redesign.md#dependency-rules).
