# Application

The macOS host. It starts the app and injects the platform adapters. This is the highest layer.

- Do not add a view here. Views belong in a feature UI crate or in Composition.
- Do not add a reducer or a rule here. They belong in a Core crate.
- This crate can depend on each lower layer and on `-macOS` crates.
- This crate can contain `extern "C"` and `unsafe`, because it exports the entry symbols for the Swift host.
- Keep each source file at or below 500 lines.

`python3 script/architecture_check.py` enforces the rules that a script can check. CI runs it. A reviewer checks the first two rules. The full rule list is in [the plan](../../../PLAN-gpui-redesign.md#dependency-rules).
