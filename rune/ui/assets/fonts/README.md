# Fonts

Latin subsets of three variable fonts, taken from the approved Scene & Ledger sketch (`design/design.md`). All three are licensed under the SIL Open Font License 1.1. Their copyright notices and the full licence text are in [`OFL.txt`](OFL.txt), which the crate exposes as `wt_ui::typography::FONT_LICENSE`. The fonts are embedded in the binary, so every app that ships them must also ship or show that text.

| File                        | Family              | Role                           |
| --------------------------- | ------------------- | ------------------------------ |
| `figtree.woff2`             | Figtree             | UI text                        |
| `bricolage-grotesque.woff2` | Bricolage Grotesque | Headlines and row titles       |
| `fredoka.woff2`             | Fredoka             | Every clock and call to action |

Fredoka's subset has no `tnum` feature and its digits have different widths. Clocks use `wt_ui::display::clock`, which sets each digit in a fixed-width cell so the time doesn't shift as it counts.
