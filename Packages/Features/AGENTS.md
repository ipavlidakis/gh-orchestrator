# Features

One folder for each feature: `<Name>Feature`. Each folder has up to three crates.

| Crate folder | Contents |
| --- | --- |
| `<Name>FeatureCore` | State and rules. No GPUI. |
| `<Name>FeatureUI` | GPUI views. |
| `<Name>Feature-macOS` | AppKit and WebKit adapters. Add it only when the feature needs one. |

- Depend only on Cores, Shared UI and crates in this layer.
- A crate can depend on the Core crate of another feature.
- A UI crate can depend on the UI crate of another feature only if the check script lists that crate. The list starts with `ChecksFeatureUI` and `AccountFeatureUI`. Add a reason when you add a crate to the list.
- Only a `-macOS` crate can depend on a `-macOS` crate.
- Put `extern "C"` and `unsafe` only in a `-macOS` crate.
- Start each other crate with `#![forbid(unsafe_code)]`.
- Keep each source file at or below 500 lines.

`python3 script/architecture_check.py` enforces the rules that a script can check. CI runs it. The full rule list is in [the plan](../../PLAN-gpui-redesign.md#dependency-rules).
