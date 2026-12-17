# work-time-ui (`wt_ui`)

Scene & Ledger, the Work Time design system, as native [Rune](https://github.com/anomalyco/rune) components for the Rune rewrite. No webview.

- **Source of the look:** `design/design.md` (Scene & Ledger) and the current app's `src/styles.css` at main b0015af. Tokens keep the stylesheet's hex values so they can be diffed.
- **Behaviour:** `rune_headless` (roles, focus, Space/Return, arrows, Escape, dismissal, focus return). This crate only supplies the look, as UI SDK did for React.
- **Pin:** `anomalyco/rune` ee8292efbc2fae95cba793cdda7db67c8221f25f with the `woff2` feature (the app's fonts are woff2; without it Rune silently falls back to a system font).
- **Standalone for now:** the empty `[workspace]` table and this crate's `Cargo.lock` let it build alone. NAU-420 folds it into the `rune/` workspace later.

## Use

```rust
fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let ui = wt_ui::Ui::install(cx); // ink text, 2.5pt ink keyboard focus ring, window class
    wt_ui::Button::new("save", "Save").on_press(|s: &mut AppState| s.save()).build(&ui)
}

rune::run(AppSpec {
    fonts: wt_ui::typography::FONTS,
    families: wt_ui::typography::FAMILIES,
    ..AppSpec::new("Work Time", (1280.0, 820.0), AppState::default, view)
});
```

Components are generic over the app's state; handlers are `impl Fn(&mut S)`.

| Module            | What                                                                                                                                  |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| `tokens`          | Ledger palette, Scene skies (idle, focus, break), radii, spacing, focus ring, shadows, motion springs                                 |
| `typography`      | Bricolage Grotesque (headlines, rows), Fredoka (every clock and CTA; clocks through `display::clock` fixed digit cells), Figtree (UI) |
| `button`          | `TactileButton` (Scene 64, Go 40, Play 46, sinks into its lip), `Button` (solid, quiet, danger, ghost), `icon_button`, `kbd`          |
| `toggle`          | `DoneCheckbox`, `Switch`, `ViewSwitch` (sliding indicator, live clock, full width under 720)                                          |
| `field`, `select` | `TextField` (quick-add slip, submit, announced error), `add_button`, `PickList` (effort select)                                       |
| `overlay`         | `ConfirmDialog`, `toasts`, `panel`, `with_layer`                                                                                      |
| `display`         | `pips`, `effort_chip`, `chip`, `marker`, `section_label`, `ruled_paper`, `sky`                                                        |
| `responsive`      | `Breakpoint` from the stylesheet's 1100/1000/720/360 queries; 44pt targets when the pointer can't hover                               |
| `icons`           | The app's icons, path for path                                                                                                        |

Rules from the design that the components enforce or assume: marker yellow only for the current subject; every clock in Fredoka through `display::clock`, so its digits never shift; only the Scene paints a sky; icon-only controls take a required name.

## Gallery and checks

```sh
cd rune/ui
cargo run --example gallery                      # the window
G=target/debug/examples/gallery
$G --snap ledger.png --settle --size 1280x2400   # headless PNG (no display needed)
$G --scene select-open --snap select.png --settle --size 1280x2400
$G --scene dialog --snap dialog.png --settle --size 1280x2400
$G --snap narrow.png --settle --size 390x3600
$G --tree tree.json --settle                     # elements, layout and accessibility tree
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

Tests drive each control headlessly the way a person does (pointer, Tab, Space, Return, arrows, Escape) and read the accessibility tree a screen reader gets.

Not covered here: real screen readers, IME composition and GPU drivers on macOS and Windows need device QA.

Fonts are the Latin subsets the current app ships, under the SIL Open Font License 1.1.
