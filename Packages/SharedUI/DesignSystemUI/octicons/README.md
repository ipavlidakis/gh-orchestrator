# Octicons

Except the files named below, the 16 px SVG files are unchanged copies from [Primer Octicons](https://github.com/primer/octicons) 19.44.0,
the npm package `@primer/octicons` (SHA-256 of the archive: `ad1d76770de6a9b041a4c7e669669ccac3663b6529ff0a241245c049af5f484f`).
[LICENSE](LICENSE) is the MIT license of that release. [octicons.rs](../src/octicons.rs) maps symbol names to these files.

`filter-badge-16.svg` is our own change to the `filter` Octicon, under the same license: the top bar is shorter, and a filled dot is at the top right. It marks an active filter, so that the state does not depend on colour.

`exclamation-circle-16.svg` and `ellipsis-circle-16.svg` are also ours, under the same license: the ring of `circle`, with the mark of `stop` or three dots inside. Octicons has no such glyph, and macOS draws both symbols in a circle.

`chevron-up-down-16.svg` is ours, under the same license: two chevrons for a selector. `unfold` has a dashed line between its arrows, which reads as something else.
