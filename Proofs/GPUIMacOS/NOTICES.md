# GPUI fixture dependency record

The fixture uses the [GPUI v0.3.0 source](https://github.com/zed-industries/gpui/tree/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9) under Apache-2.0. Its [compiler pin](rust-toolchain.toml) and [fixture lock](Cargo.lock) are independent of the production targets. The macOS proof enables `runtime_shaders` through the fixture feature `runtime-shaders`. Both direct GPUI dependencies disable default features. The macOS platform enables upstream `font-kit` to shape and rasterize system text. The sole direct supporting dependency, `raw-window-handle`, is also required by the pinned GPUI macOS backend and provides typed access to its borrowed NSView.

The bundled Pierre resources retain the app's `PRDiff-LICENSE.txt`. A full transitive notices check remains a qualification gate.
