# Design system

This document is the reference for klauncher's interface. It records the rules, the tokens that implement them, and where those values came from. [src/theme.rs](../src/theme.rs) holds every token, and [src/ui.rs](../src/ui.rs) holds the shared components built from them.

The design follows Raycast 2.10 for macOS. Its sizes, alphas, and type scale were read from the CSS of that release's frontend. The values were adapted where Linux differs, for example an opaque surface instead of macOS glass. klauncher takes measurements and behavior from Raycast, not its code, icons, or artwork.

## Rules for changing the interface

1. Take every color, size, radius, spacing step, and text size from `src/theme.rs`. A test in that file fails if `src/main.rs`, `src/input.rs`, `src/ui.rs`, `src/search_ui.rs`, `src/clipboard_ui.rs`, or `src/update_ui.rs` contains `rgb(`, `rgba(`, `hsla(`, a literal `px(<number>)`, or a literal font family.
2. When a design needs a value that no token provides, add the token to `src/theme.rs` and document it here in the same change. Prefer an existing step over a new one.
3. Build repeated pieces, such as pills, buttons, keycaps, and toasts, in `src/ui.rs`, and use them from the views.
4. Check both appearances. See [Checking a change](#checking-a-change).

## Principles

- **The search field comes first.** The 20 px query is the largest text in the window and has focus whenever the window opens. Nothing else competes with it: no divider under it, no heading above it.
- **One foreground color at fixed alphas.** Text, labels, borders, selection, and hover are the foreground color at 100, 60, 40, 20, 10, and 5 percent. Color comes from application icons, match highlights, selection in the input and status colors. A theme is therefore a short list: two surfaces, a foreground, an accent, and status colors.
- **Keyboard first, and the interface teaches its keys.** Every action on screen shows its shortcut in keycaps, such as `Open ↵`.
- **Instant changes.** Selection, hover, and results change without animation. If motion is added later, keep it short and limit it to surfaces that appear, such as popovers: about 250 ms to open and 150 ms to close.
- **Follow the desktop.** The window follows the desktop's light or dark style, and ships its own font so it looks the same on every distribution.

## Color

### Palettes

| Token | Dark | Light | Use |
| --- | --- | --- | --- |
| `surface` | `#1E1E21` | `#F5F5F7` | Window background |
| `surface_raised` | `#2A2A2E` | `#FFFFFF` | Opaque layers floating over the list, such as pills |
| foreground | `#FFFFFF` | `#000000` | Base of every derived color below |
| `accent` | `#4FA3F8` | `#138AF2` | Text selection in the search field and matching result characters |
| `red` | `#FF6363` | `#B12424` | Failures |
| `green` | `#59D499` | `#006B4F` | Success |

The accent and status colors are Raycast's bundled dark and light values. If Raycast's other status colors are needed, use orange `#FF9217`/`#C75D07`, yellow `#FFC531`/`#F8A300`, blue `#56C2FF`/`#138AF2`, purple `#A485FF`/`#6A3DEC`, and magenta `#CF2F98`/`#9A1B6E` (dark/light).

Raycast draws its surface as translucent macOS glass. klauncher uses opaque surfaces because GNOME and most wlroots compositors do not blur behind Wayland windows. KDE Plasma does, and GPUI's `WindowBackgroundAppearance::Blurred` could use it later.

### Derived colors

| Method | Value | Use |
| --- | --- | --- |
| `text()` | foreground 100% | Query, row titles, button labels |
| `text_secondary()` | foreground 60% | Accessories such as `Application`, section labels, keycap glyphs, descriptions |
| `text_tertiary()` | foreground 40% | Placeholder text |
| `border_strong()` | foreground 20% | Keycap outlines |
| `border()` | foreground 10% | Window outline, pill outlines, dividers |
| `selection()` | foreground 10% | Selected row fill, letter-icon fallback |
| `hover()` | foreground 5% | Row under the pointer, when it is not selected |
| `text_selection()` | accent 30% | Selected text in the search field |

The selected row is a fill only, with no border or accent. Hover applies only to rows that are not selected.

### Appearance

GPUI reads `color-scheme` from the XDG settings portal on Wayland and X11. `prefer-dark` selects the dark palette. `prefer-light` and `default` (no preference) select the light palette, as do desktops without the portal. The window updates while it is open when the desktop style changes. `Theme::apply` installs the palette as a GPUI global; views read it with `Theme::global(cx)`.

## Typography

klauncher embeds Inter 4.1 Regular (400) and Medium (500) in the binary (`assets/fonts`, SIL Open Font License; see [THIRD_PARTY.md](../THIRD_PARTY.md)). Do not use a system font family; the window sets `font::FAMILY` once at its root.

| Token | Size | Weight | Use |
| --- | --- | --- | --- |
| `text::SEARCH` | 20 px | 400 | Query and placeholder; line height 28 px |
| `text::TITLE` | 17 px | 400 | Empty-state title |
| `text::BODY` | 14 px | 400 | Row titles, accessories, descriptions (the window default) |
| `text::SMALL` | 13 px | 400 | Pill buttons, toasts |
| `text::CAPTION` | 12 px | 400 | Section labels, letter-icon fallback |
| `text::KEYCAP` | 11 px | 500 | Keycap glyphs |

Raycast sets the query at weight 350 and enables Inter's `ss03` feature. klauncher uses 400 because it bundles only the static Regular and Medium fonts, and it leaves the default OpenType features on.

### Scale on Linux

Every size here is one step larger than Raycast's: 14 px body text instead of 13, 44 px rows instead of 38, 28 px icons instead of 22, and a 780 × 510 window instead of 750 × 475. Raycast's values are macOS points drawn on high-density displays; at the 1× scale common on Linux desktops they read too small. Keep the proportions when changing a size: the icon about 64% of the row height, and body text half the icon size.

## Spacing

Spacing comes from one scale: `space::XXS` 2, `XS` 4, `S` 6, `M` 8, `L` 12, `XL` 16 px.

| Where | Value |
| --- | --- |
| Search bar side padding, which also sets the text's left edge | `XL` 16 |
| List side padding, row side padding | `M` 8 |
| Gap between icon, title, and accessory in a row | `L` 12 |
| Pill inset from the window edge | `M` 8 |
| Pill padding | `XS` 4 |
| Button padding: left, right | `M` 8, `S` 6 |
| Gap between keycaps | `XXS` 2 |
| Keycap side padding | `XS` 4 |

## Radius and shape

| Token | Value | Use |
| --- | --- | --- |
| `radius::WINDOW` | 20 px | Window corners |
| `radius::ROW` | 12 px | Result rows, selection and hover fills |
| `radius::ICON_FALLBACK` | 8 px | Letter icon when an app has no icon |
| `radius::KEYCAP` | 6 px | Keycaps |
| full (`rounded_full`) | — | Pills and the buttons inside them |

Nested shapes use a smaller radius than their container: window 20, row 12, keycap 6. Raycast uses 26 px for the window to match macOS 26; 20 px sits closer to GNOME and KDE windows. Application icons are drawn bare at 28 px, with no tile or background behind them.

## Component sizes

| Token | Value |
| --- | --- |
| `size::WINDOW_WIDTH` × `WINDOW_HEIGHT` | 780 × 510 px |
| `size::WINDOW_TOP_FRACTION` | 0.27: the top edge sits 27% of the way down the free vertical space |
| `size::HEADER_HEIGHT` | 68 px search bar |
| `size::SEARCH_FIELD_HEIGHT` | 36 px, with 4 px above and below a 28 px line |
| `size::SECTION_HEIGHT` | 22 px section label row |
| `size::ROW_HEIGHT` | 44 px |
| `size::RESULT_TITLE_LINE` | 20 px title line in a two-line result |
| `size::RESULT_DETAIL_LINE` | 16 px matching alias or metadata line |
| `size::ICON` | 28 px |
| `size::PILL_HEIGHT` | 40 px |
| `size::BUTTON_HEIGHT` | 32 px |
| `size::KEYCAP` | 20 px tall, at least 20 px wide |
| `size::STATUS_DOT` | 8 px toast status dot |
| `size::TOAST_MAX_WIDTH` | 460 px |
| `size::BORDER` | 1 px |
| `size::CARET_WIDTH` | 2 px |
| `size::UNDERLINE` | 1 px, under input-method composition text |

## Layout

The window opens horizontally centered in the upper third of the primary display, as Raycast does, so the results grow downward from where the eye lands. `launcher_bounds` in `src/main.rs` requests that position. Wayland compositors place windows themselves, and GNOME also centers the window under XWayland because GPUI sets no X11 position hint; other X11 window managers can honor it.

The window has four parts.

1. **Search bar.** 68 px tall, the query starting 16 px from the left edge, no divider below.
2. **Section label.** A 22 px row with a 12 px label in `text_secondary()`, aligned with the row icons 16 px from the window edge: `Applications` before a search, `Results` during one. It stays in place while the list scrolls. Action lists use the same section label for the selected app or current menu.
3. **Result list.** A virtualized list, 8 px from the window sides. It runs to the bottom edge. A trailing empty row lets the last result scroll clear of the floating pills.
4. **Floating pills.** 40 px tall, 8 px from the bottom and sides, drawn over the list on `surface_raised` with a `border()` outline. The right pill holds `Open ↵` and `Actions Ctrl K`. Inside a menu it shows the current action and `Back Esc`. The left pill appears for a toast or an available update.

### Search results and actions

Rows keep the same height for all search modes. Use the accent and Inter Medium for matches, highlighting whole graphemes. When the alias or desktop metadata matched, use a second caption line with the matching text below the title. Otherwise an assigned alias sits beside the title in secondary text. Right-aligned accessories identify favorites and up to five suggestions.

The actions menu replaces the list and keeps the input focused. Each choice uses the row fill, hover, keycaps and spacing from the main list. Alias editing reuses the input, changing its placeholder and accessible name. Escape restores the original query. With no matches the center offers Copy Query and Search Sensitivity, and the primary action becomes Show All.

### Browser profiles

Browser results show the preferred profile or “Browser default” next to the Ctrl+Enter keycaps. The picker reuses the action list, search input and footer. The preferred row has a check mark and a text label. Each circular initial uses `size::ICON` and `text::CAPTION` Medium. `Theme::profile_color` maps the name to one of `#AECAFF`, `#A7E6CA`, `#FFCF98`, `#CCB9FC`, `#FFB9CD`, `#F2E294` with dark surface lettering in both appearances.

### Toasts

Messages go in the bottom-left pill, not in the list or under the search bar. A toast is one line of 13 px text, truncated at 460 px, with an 8 px status dot:

| Style | Dot | Use |
| --- | --- | --- |
| `Toast::success` | `green` | Setup finished, for example `Alt+Space opens klauncher` |
| `Toast::failure` | `red` | A launch or setup failure |
| `Toast::info` | none | A step the user still has to take, such as binding a shortcut manually |

A launch failure replaces the setup message. A failed launch reopens the window with its toast; the next search clears it, and hiding the window clears the setup message. Keep the full error text in the log and in `--status`, since the toast may truncate it.

The empty state centers a 17 px title (`No applications found`) and a 14 px description in `text_secondary()`, 8 px apart.

## Components

| Function | Draws |
| --- | --- |
| `ui::keycap(label, theme)` | One key: 20 px, radius 6, 1 px `border_strong()` outline, 11 px Medium glyph in `text_secondary()`, no fill |
| `ui::shortcut(keys, theme)` | Several keycaps, 2 px apart, for combinations such as `Ctrl` `K` |
| `ui::pill(theme)` | The floating container: 40 px, fully rounded, 4 px padding, `surface_raised`, `border()` outline |
| `ui::action_button(label, keys, theme)` | A 32 px button inside a pill: 13 px label, then its shortcut |
| `ui::Toast::render(theme)` | A pill with an optional status dot and one truncated line of text |

### Release updates

The update button uses the 40 px pill height for both dimensions and a 20 px outlined circle around the arrow. It sits at the bottom left with the standard 8 px inset. Toasts move one button width plus 8 px to the right. The floating panel above the button uses `size::UPDATE_WIDTH` (320 px), `surface_raised`, row corners and 16 px padding. While open, its action takes over Enter and the action pill disappears.

## Application icon

The icon is a blue kite on a near-black tile: something you launch, with a silhouette that stays readable at 16 px. The tile runs from `#2E2E33` to `#0E0E10`, with a lighter rim (`#77777F` to `#3A3A40`) that keeps its edge visible on dark desktops. The sail panels are `#E2F6FF`, `#8FD8FF`, `#45B4FF`, and `#1673D9`, close to the interface accent, and the tail is `#8FD8FF`.

There are two drawings. The scalable SVG in `packaging/icons/hicolor` is the source for the 48 px and larger PNGs. `packaging/klauncher-small.svg` has a larger kite and a thicker tail, and is the source for the 16, 24, and 32 px PNGs. Change both together and export every size again. These colors belong to the artwork, not to `src/theme.rs`.

## Checking a change

Run formatting, tests, and Clippy as the README describes; `theme::tests` catches literal colors and sizes. Then look at both appearances on the desktop:

- Dark: run the build in a session whose style is dark.
- Light without changing the desktop: start the instance with `DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent`, so no portal answers and GPUI falls back to light. Use a separate `XDG_RUNTIME_DIR` and `KLAUNCHER_SKIP_SETUP=1` so it does not meet the running launcher or change desktop settings.

## Sources

- Raycast 2.10 for macOS, frontend CSS and JavaScript, read locally from an untracked copy: sizes and type in `css-CmIIIGWi.css`, theme colors in `contrast-improvement-sYfvmVES.js`, window radius in `main-window-Dqp44VY4.css`, and Raycast's own web rendering of the launcher in `theme-studio-window-B9uAu0-t.css`.
- Raycast's design principles (fast, simple, delightful) and the reasons for the action bar and the larger search bar: [A fresh look and feel](https://www.raycast.com/blog/a-fresh-look-and-feel).
- Raycast v2's Liquid Glass redesign and compact mode: [New in Raycast v2](https://manual.raycast.com/new-in-v2).

## Clipboard History

Clipboard History keeps the launcher window, input, typography and keycaps. The back button returns to application search. A type filter sits at the right of the search field. The list uses `size::CLIP_LIST` (41% of the body) and standard result rows. A pinned section precedes recent results. The right pane uses the remaining width for the selected preview and its information. The footer reserves space for recording and storage status alongside the action pill.

`size::SWATCH` is 96 px for the selected color. Small swatches use the keycap size. `Theme::swatch` renders the actual clipboard color in both appearances, with a strong theme border so light and dark samples remain visible. Image thumbnails preserve aspect ratio. Text previews show up to 8192 UTF-8 bytes, with an ellipsis on truncation. Copying uses the full entry.

On GNOME, the empty state presents the next setup action using the shared action button. When there are already saved clips, the same action appears above the list, keeping history accessible during setup. Installation and activation are separate user choices. An active extension removes the setup prompt even before the first copy.
