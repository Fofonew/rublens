# Design

Visual rules of Rublens. The values live in one place, `apps/rublens/src/theme.rs`; no color, size or spacing is written anywhere else.

## Application

Near-black native desktop interface: compact, keyboard first, thin borders, content before chrome. The accent is a muted gold used like the light of an instrument: it tells what is active, it does not decorate.

### Colors

| Token | Value | Use |
|---|---|---|
| `WINDOW` | `#07080A` | window background, text fields |
| `PANEL` | `#101111` | side panels, bars |
| `RAISED` | `#1B1C1E` | buttons, menus, dialogs, tooltips |
| `HOVER` | white 5 % | laid over a control under the pointer |
| `PRESSED` | white 8 % | laid over a control held down |
| `BORDER` | white 8 % | borders and separators, 1 px |
| `TEXT` | `#F4F4F5` | main text |
| `TEXT_SECONDARY` | `#9C9C9D` | explanations, units |
| `DISABLED_ALPHA` | 39 % | whole disabled control; its text comes out at `#6A6B6C` |
| `ACCENT` | `#E3BD63` | see below |
| `ON_ACCENT` | `#18191A` | text over the accent |
| `SELECTION` | accent 14 % | selected item, with a 2 px accent line on its left |
| `SUCCESS` | `#59D499` | |
| `INFO` | `#56C2FF` | |
| `ERROR` | `#FF6363` | |
| `WARNING` | `#FF8A3D` | always with an icon: it is close to the accent |

The accent is for the selected item, what is turned on, the keyboard focus, the value being set, and one main button per screen. Nothing else.

Data keeps a palette of its own (map markers, mates, chart series, extracts), in the same module (`theme::data`). Only the player uses the accent: their position, their path and the place they show.

- Chart series: `#338CED` circle, `#E76624` diamond, `#00A888` triangle. The shape tells them apart without the color.
- Quests on the map are white, so that they are not mistaken for the player or for what is selected.
- The overlay over the game (`crates/ts-overlay/src/style.rs`) has the same colors; a test compares them. Its font, size and opacity are settings of the player.

### Type

| Style | Font | Size, weight |
|---|---|---|
| `body` | Inter | 13, 400 |
| `strong` | Inter | 13, 600 |
| `title` | Inter | 15, 600 |
| `small` | Inter | 12, 400 |
| `mono` | Geist Mono | 12, 400 |

Nothing is smaller than 12 px. Values, measures, paths and shortcuts use `mono`. egui does not give access to the tabular figures of Inter, so numbers in columns use `mono` too, aligned right.

Both fonts are embedded, with their license (SIL Open Font License 1.1) in `apps/rublens/assets/fonts`. The system fonts only fill in for the characters they lack.

### Sizes

- Spacing: 4, 8, 12, 16, 24 px.
- Controls 28 px, list rows 32 px, toolbar 44 px.
- Radius: controls 6 px, panels 10 px, dialogs 12 px.
- Shadows only under what floats: menus, dialogs, tooltips.
- Icons: 16 px, 1.5 px stroke, drawn in `apps/rublens/src/ui/icon.rs`.

Two exceptions, for windows used over the game:

- ammo chart: rows of 24 px at most, so that every caliber shows without scrolling;
- raid map: a 32 px bar, rows of 24 px for the layers and the floors, and no status bar, as the window goes down to 420 × 260.

### States

Every control has a normal, hovered, pressed, focused and disabled look. The focus is a 1.5 px accent ring, never the same as the hover. Every screen handles the empty, loading and failed cases; a failure comes with a way out.

Color never carries an information alone: a position, an icon or a text goes with it.

### Keyboard

- Tab and Shift+Tab go through the controls, Space or Enter activates, the arrows change a slider.
- What gets the focus is scrolled into view.
- A "?" shows its explanation when focused, not only when hovered.
- The raid map leaves the keyboard to the game, except in a text field. It is fully usable from the keyboard only as a standard window.

### Motion

120 ms, on color only. Nothing moves while typing, dragging or showing data. A window at rest is not redrawn.

### Not used

Glow, gradients, metal effects, serif fonts, blurred glass, large titles, cards everywhere, emoji as icons, gold on large surfaces.
