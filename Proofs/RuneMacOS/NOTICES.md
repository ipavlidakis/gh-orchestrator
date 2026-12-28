# Toolkit dependency record

The fixture uses [Rune commit 3df660729c109cf99639c77c81ec41cd802db042](https://github.com/anomalyco/rune/tree/3df660729c109cf99639c77c81ec41cd802db042) and its [Rust 1.99.1 pin](https://github.com/anomalyco/rune/blob/3df660729c109cf99639c77c81ec41cd802db042/rust-toolchain.toml). The separately built Rust backend remains on Rust 1.91.1.

Rune defaults are disabled. The fixture enables `accessibility`, `embedded-sans`, `macos-standard-menus`, `metal-backend`, and `metal-wgsl-compiler`. Cargo.lock SHA-256 `a9ca4bf5f76d6b6484eb6a417737e17db06af676b1b14746bc2a719bc67b28e6`. The two macOS targets resolved the same build and normal dependency package set for these features. Cargo.lock also records packages outside those target/feature combinations.

- The Rune workspace root has the [MIT license](https://github.com/anomalyco/rune/blob/3df660729c109cf99639c77c81ec41cd802db042/LICENSE). The [workspace third-party notices](https://github.com/anomalyco/rune/blob/3df660729c109cf99639c77c81ec41cd802db042/THIRD_PARTY_NOTICES.md) include assets for targets or optional features outside this proof. The linked macOS accessibility code carries [AccessKit, Chromium and kurbo notices](https://github.com/anomalyco/rune/blob/3df660729c109cf99639c77c81ec41cd802db042/crates/rune-a11y/THIRD_PARTY_NOTICES.md). The selected text feature uses [Inter under OFL-1.1](https://github.com/anomalyco/rune/blob/3df660729c109cf99639c77c81ec41cd802db042/crates/rune-text/assets/Inter-LICENSE.txt). [Rune Text BSD notice](https://github.com/anomalyco/rune/blob/3df660729c109cf99639c77c81ec41cd802db042/crates/rune-text/LICENSE-BSD-3-CLAUSE) and [Rune SVG BSD notice](https://github.com/anomalyco/rune/blob/3df660729c109cf99639c77c81ec41cd802db042/crates/rune-svg/LICENSE-BSD-3-CLAUSE).
- The objc2 source notice was identical at the resolved framework revision [7b1abfd750a2cacaea71d6a56ecfb83cb7de560b](https://github.com/madsmtm/objc2/blob/7b1abfd750a2cacaea71d6a56ecfb83cb7de560b/LICENSE.md), the objc2 revision [d7d2fa23ceaa5e6096c923b081040e5d81b3b9df](https://github.com/madsmtm/objc2/blob/d7d2fa23ceaa5e6096c923b081040e5d81b3b9df/LICENSE.md), [block2 b4167b582b2f75f9a1be75495c41b765344fd03c](https://github.com/madsmtm/objc2/blob/b4167b582b2f75f9a1be75495c41b765344fd03c/LICENSE.md), and [objc2-encode 8d214f5477365ffcbcbb7de058c86ed9a518efb7](https://github.com/madsmtm/objc2/blob/8d214f5477365ffcbcbb7de058c86ed9a518efb7/LICENSE.md). The notice describes the SDK-derived bindings. [Taffy 0.15.1 MIT notice](https://github.com/DioxusLabs/taffy/blob/0064bd54cbe38bf1d8bcd6ec6ab0704d45fb048a/LICENSE).
- The shared fixture uses the Pierre renderer that the app had and ships its complete existing [renderer notice](https://github.com/ipavlidakis/gh-orchestrator/blob/46dcdf3c7186e424bf8672d819a505c644250960/App/Resources/PRDiff-LICENSE.txt). PRDiff.js SHA-256 `cf351315b3323c6cf960ac877b3609e44e4fe6dc585cb929f741928c37ff8523`.

This publication record identifies the dependencies bundled or enabled for the isolated #180 Rune proof. Production distribution requires its own dependency qualification and complete notices.

## Active package licenses

| Package | Version | Declared license |
| --- | --- | --- |
| `bitflags` | 2.13.2 | MIT OR Apache-2.0 |
| `block2` | 0.6.2 | MIT |
| `bytemuck` | 1.25.2 | Zlib OR Apache-2.0 OR MIT |
| `bytemuck_derive` | 1.12.1 | Zlib OR Apache-2.0 OR MIT |
| `font-types` | 0.12.7 | MIT OR Apache-2.0 |
| `harfrust` | 0.12.0 | MIT |
| `libc` | 0.2.191 | MIT OR Apache-2.0 |
| `objc2` | 0.6.5 | MIT |
| `objc2-app-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| `objc2-core-foundation` | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| `objc2-core-graphics` | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| `objc2-core-text` | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| `objc2-core-video` | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| `objc2-encode` | 4.1.0 | MIT |
| `objc2-foundation` | 0.3.2 | MIT |
| `objc2-metal` | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| `objc2-quartz-core` | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| `once_cell` | 1.21.4 | MIT OR Apache-2.0 |
| `proc-macro2` | 1.0.107 | MIT OR Apache-2.0 |
| `procwatch` | 0.1.0 | MIT |
| `quote` | 1.0.47 | MIT OR Apache-2.0 |
| `raw-window-handle` | 0.6.2 | MIT OR Apache-2.0 OR Zlib |
| `read-fonts` | 0.41.0 | MIT OR Apache-2.0 |
| `rune` | 0.0.1 | MIT |
| `rune-a11y` | 0.0.1 | MIT |
| `rune-core` | 0.0.1 | MIT |
| `rune-deflate` | 0.1.0 | MIT |
| `rune-edit` | 0.0.1 | MIT |
| `rune-gpu` | 0.0.1 | MIT |
| `rune-image` | 0.0.1 | MIT |
| `rune-justify` | 0.1.0 | MIT |
| `rune-motion` | 0.1.0 | MIT |
| `rune-paint` | 0.0.1 | MIT |
| `rune-present` | 0.0.1 | MIT |
| `rune-render` | 0.0.1 | MIT |
| `rune-spell` | 0.0.1 | MIT |
| `rune-staging` | 0.0.1 | MIT |
| `rune-svg` | 0.0.1 | MIT AND BSD-3-Clause |
| `rune-taffy` | 0.0.1 | MIT |
| `rune-text` | 0.0.1 | MIT AND BSD-3-Clause AND OFL-1.1 |
| `rune-transfer` | 0.0.1 | MIT |
| `rune-unicode` | 0.1.0 | MIT |
| `rune-window` | 0.0.1 | MIT |
| `skrifa` | 0.44.0 | MIT OR Apache-2.0 |
| `smallvec` | 1.16.6 | MIT OR Apache-2.0 |
| `syn` | 3.0.10 | MIT OR Apache-2.0 |
| `taffy` | 0.15.1 | MIT |
| `unicode-ident` | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| `zeroize` | 1.9.2 | Apache-2.0 OR MIT |
