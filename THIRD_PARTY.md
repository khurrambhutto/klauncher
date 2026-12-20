# Third-party code

`src/input.rs` adapts the text-input example from Zed's GPUI framework at
commit `e5bdd01cd819d6348ae764e69218adfee3d7edab`:
https://github.com/zed-industries/zed/blob/e5bdd01cd819d6348ae764e69218adfee3d7edab/crates/gpui/examples/input.rs

The example belongs to the Zed GPUI crate and is licensed under Apache-2.0.
The license is retained in `licenses/GPUI-APACHE-2.0.txt`.

`assets/fonts/Inter-Regular.ttf` and `assets/fonts/Inter-Medium.ttf` are the
static TTFs from Inter 4.1 (https://github.com/rsms/inter/releases/tag/v4.1),
copyright The Inter Project Authors, licensed under the SIL Open Font License
1.1. The license is retained in `licenses/Inter-OFL-1.1.txt`. They are embedded
in the binary unmodified.

The launcher does not load the extracted macOS program or its bundled assets.
Its design follows measurements of Raycast's interface, described in
`docs/design.md`; it contains no Raycast code, icons, or artwork.

Search uses the unmodified [nucleo-matcher 0.3.1 source](https://crates.io/crates/nucleo-matcher/0.3.1)
from the nucleo project under the Mozilla Public License 2.0. The license is
included in `licenses/nucleo-matcher-MPL-2.0.txt`.

[unicode-normalization 0.1.26](https://crates.io/crates/unicode-normalization/0.1.26)
provides Unicode normalization. Its MIT notice and the Unicode data license
are included in `licenses/unicode-normalization.txt`.
