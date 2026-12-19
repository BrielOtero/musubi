---
version: alpha
name: Musubi
description: A quiet, precise desktop tool for mouse buttons, gestures and scrolling, drawn in the style of the system it runs on.
---

# Musubi design system

## Overview

Musubi ties a mouse's buttons to what the person wants them to do. People open it now and then, with the mouse in hand, to make one button useful in seconds; then they close it. The window should feel like a precise instrument on a desk at night: calm, native to the system it runs on, and never louder than the mouse it edits.

Three ideas carry the product:

- **One job per screen.** The sidebar lists pages by job (Buttons, Scrolling, Pointer, Wheel, Battery). The mouse is a switcher at the top of the sidebar, with battery and connection always in view.
- **The photo first, a slim editor.** The mouse photo takes the free width, as large as the window allows, and marks only the buttons visible from that side; a list in two columns under it says what every button does. The editor is a slim 340 column. Pressing a button on the mouse selects it, and the photo turns to a side that shows it.
- **Presets first, power on demand.** Gestures start from a preset; a single direction is changed in the action library, a column that slides in beside the editor; tuning lives in a Customize… sheet with a live miniature.

The signature is the gesture pie: four quarters of a ring around a round pad, the tap. While the button is held, a ball on the pad follows the hand into the quarter it heads for; the quarter lights when the step fires. The quarters a preset fills flash in turn.

Musubi has four styles (Mac, Windows, KDE, GNOME), each in light and dark, chosen automatically from the system or in Settings. Every style uses the same token names; only the values change.

## Colors

One hue per style, stepped in lightness only. Colour means selection or status, never decoration. The accent follows the style (and the system accent where the system offers one). Each style defines the same roles:

- `primary`: the accent, for the one selected or primary thing on a screen.
- `on-primary`: text on the accent.
- `canvas`: the window and sidebar.
- `surface`: the raised content panel.
- `card`, `card-hover`: groups of rows, slots and preset cards.
- `float`: popovers, menus, the palette and sheets; one step above what they cover.
- `line`, `line-strong`: hairlines and control outlines; they disappear until looked for.
- `selected`: a selected sidebar item or list row.
- `segment`, `on-segment`: the pressed segment of a segmented control.
- `on-surface`: primary text. `muted`: descriptions and values. Faint text is `muted` at 62 % and never carries meaning on its own.

Inputs sit darker than their card (`inset`: black at 22 % in dark, 4 % in light). Light cards on a light panel get a one-pixel `line` edge instead of a shadow.

Text contrast is checked in both themes: 4.5:1 for `on-surface` and `muted`, 3:1 for faint text and hairlines that carry meaning.

```yaml
colors:
  primary: "#0A84FF"
  status:
    ok-dark: "#30D158"
    ok-light: "#1F8A3B"
    warn-dark: "#FFD60A"
    warn-light: "#A15C00"
    recording: "#FF453A"
  mac:
    dark:
      primary: "#0A84FF"
      on-primary: "#FFFFFF"
      canvas: "#262628"
      surface: "#1E1E20"
      card: "#2A2A2D"
      card-hover: "#333336"
      float: "#2C2C2F"
      line: "#FFFFFF17"
      line-strong: "#FFFFFF24"
      selected: "#FFFFFF1C"
      segment: "#FFFFFF29"
      on-segment: "#FFFFFF"
      on-surface: "#F5F5F7"
      muted: "#98989D"
    light:
      primary: "#007AFF"
      on-primary: "#FFFFFF"
      canvas: "#ECECEE"
      surface: "#FFFFFF"
      card: "#F5F5F7"
      card-hover: "#ECECEE"
      float: "#FFFFFF"
      line: "#00000014"
      line-strong: "#0000001F"
      selected: "#00000014"
      segment: "#FFFFFF"
      on-segment: "#1D1D1F"
      on-surface: "#1D1D1F"
      muted: "#6A6A6F"
  windows:
    dark:
      primary: "#60CDFF"
      on-primary: "#000000"
      canvas: "#202020"
      surface: "#282828"
      card: "#FFFFFF0D"
      card-hover: "#FFFFFF15"
      float: "#2C2C2C"
      line: "#FFFFFF12"
      line-strong: "#FFFFFF1A"
      selected: "#FFFFFF0F"
      segment: "#FFFFFF1A"
      on-segment: "#FFFFFF"
      on-surface: "#FFFFFF"
      muted: "#FFFFFF9B"
    light:
      primary: "#005FB8"
      on-primary: "#FFFFFF"
      canvas: "#F3F3F3"
      surface: "#F9F9F9"
      card: "#FFFFFF"
      card-hover: "#F6F6F6"
      float: "#FFFFFF"
      line: "#0000000F"
      line-strong: "#0000001A"
      selected: "#0000000A"
      segment: "#FFFFFF"
      on-segment: "#1B1B1B"
      on-surface: "#1B1B1B"
      muted: "#0000009B"
  kde:
    dark:
      primary: "#3DAEE9"
      on-primary: "#232629"
      canvas: "#2A2E32"
      surface: "#1B1E20"
      card: "#2A2E32"
      card-hover: "#31363B"
      float: "#31363B"
      line: "#FFFFFF1A"
      line-strong: "#FFFFFF26"
      selected: "#3DAEE940"
      segment: "#3DAEE940"
      on-segment: "#FCFCFC"
      on-surface: "#FCFCFC"
      muted: "#A1A9B1"
    light:
      primary: "#3DAEE9"
      on-primary: "#232629"
      canvas: "#EFF0F1"
      surface: "#FCFCFC"
      card: "#FFFFFF"
      card-hover: "#F3F4F5"
      float: "#FFFFFF"
      line: "#0000001F"
      line-strong: "#00000033"
      selected: "#3DAEE933"
      segment: "#3DAEE933"
      on-segment: "#232629"
      on-surface: "#232629"
      muted: "#646A6E"
  gnome:
    dark:
      primary: "#3584E4"
      on-primary: "#FFFFFF"
      canvas: "#2E2E32"
      surface: "#1D1D20"
      card: "#303034"
      card-hover: "#38383C"
      float: "#36363A"
      line: "#FFFFFF17"
      line-strong: "#FFFFFF1F"
      selected: "#FFFFFF1A"
      segment: "#FFFFFF26"
      on-segment: "#FFFFFF"
      on-surface: "#FFFFFF"
      muted: "#FFFFFF8C"
    light:
      primary: "#3584E4"
      on-primary: "#FFFFFF"
      canvas: "#EBEBED"
      surface: "#FFFFFF"
      card: "#FFFFFF"
      card-hover: "#F3F3F5"
      float: "#FFFFFF"
      line: "#00000014"
      line-strong: "#0000001F"
      selected: "#00000012"
      segment: "#FFFFFF"
      on-segment: "#2E2E32"
      on-surface: "#2E2E32"
      muted: "#626166"
```

## Typography

The system's own typeface in every style (San Francisco, Segoe UI, Noto Sans, Adwaita Sans), so Musubi reads as part of the desktop. Hierarchy comes from weight and colour before size: three sizes do most of the work (14, 13, 12), with 11 for meta and one display size reserved for the name of the selected button. Numbers that change in place use tabular figures. Never set two styles of the same size side by side.

```yaml
typography:
  display:
    fontFamily: system-ui
    fontSize: 20px
    fontWeight: 600
    lineHeight: 1.25
    letterSpacing: -0.01em
  title:
    fontFamily: system-ui
    fontSize: 14px
    fontWeight: 500
    lineHeight: 1.5
  label:
    fontFamily: system-ui
    fontSize: 13px
    fontWeight: 530
    lineHeight: 1.25
  row:
    fontFamily: system-ui
    fontSize: 13px
    fontWeight: 440
    lineHeight: 1.5
  strong:
    fontFamily: system-ui
    fontSize: 13px
    fontWeight: 550
    lineHeight: 1.5
  description:
    fontFamily: system-ui
    fontSize: 12px
    fontWeight: 440
    lineHeight: 1.35
  meta:
    fontFamily: system-ui
    fontSize: 11px
    fontWeight: 440
    lineHeight: 1.1
  tag:
    fontFamily: system-ui
    fontSize: 11px
    fontWeight: 530
    lineHeight: 1.1
    fontFeature: '"tnum" 1'
```

| Role | Use |
|---|---|
| `display` | The selected button's name in the editor, and nothing else |
| `title` | Page title in the header, sheet title |
| `label` | Section label above a card or a group of controls, in `muted` |
| `row` | Row titles, sidebar items, list rows |
| `strong` | Button text, an assigned action, a value that matters |
| `description` | A row's one-line description, captions, in `muted` |
| `meta` | Battery and connection, "In use now", keyboard hints |
| `tag` | Small counts and readouts that change in place |

## Layout

A 4 pt grid. Allowed steps are 0, 1, 2, 4, 6, 8, 12, 16, 20, 24, 32, 40 and 48; any other number is a named token.

The window is a sidebar of 220 on the canvas and a raised content panel. The Mac style insets the panel by 8 from the top, right and bottom with the card radius; Windows draws a 32 tall title bar and rounds only the panel's top-left corner; KDE draws a 30 tall Breeze title bar and a flat panel with a left hairline; GNOME draws a flat panel and puts a round close button at the end of the header.

The sidebar is shown at its full width or hidden, never squeezed into icons: the smallest window (960 by 620) still fits it beside the Buttons page. Its button comes first in the toolbar, with ⌃⌘S on macOS (the system's own Show Sidebar) and Ctrl+B elsewhere, where Ctrl+S means Save, though not while a panel is open over the window; the choice is kept. Hidden, the page takes the whole width, macOS's window buttons sit over the toolbar, and the button moves 14 past them (not in full screen, where macOS hides them); it wears a dot for what the sidebar would show, in the warning colour while Musubi cannot press keys, else the accent while a newer version waits or the card after an update is waiting. Windows' panel loses its rounded corner while the sidebar is hidden. The sidebar slides away and back (`slide`), drawn at its full width and cut, so its rows move rather than squeeze.

The panel header is 52 tall: the sidebar's button and the page title, and on the right "In use now" and the app profile menu (Every app, each app's profile, Add an app…).

Settings pages (Scrolling, Pointer, Wheel, Battery) sit on two rails: text starts 32 from the panel edge and controls end 32 from the other edge; cards hang outward by 16, so a card's edge is 16 from the panel's. Cards stop growing at 660 and centre in a wider panel. Nothing indents past the rail: name a sub-row instead.

The Buttons page has two columns. The stage (392 wide) holds the photo, the view switch (Top, Angled, Side), the button list and the press hint; the editor takes the rest, with a hairline between them. The photo is sized per style so all ten list rows fit (284 on Mac, 266 on Windows, 268 on KDE, 296 on GNOME).

```yaml
spacing:
  hair: 1px
  xxs: 2px
  xs: 4px
  sm: 8px
  md: 12px
  lg: 16px
  xl: 24px
  xxl: 32px
  rail: 32px
  card-edge: 16px
  section: 24px
  label-gap: 8px
  header: 52px
  row: 48px
  row-described: 60px
  row-compact: 28px
  sidebar: 220px
  settings-list: 200px
  stage: 392px
  card-max: 660px
  panel-inset-mac: 8px
  title-bar-windows: 32px
  title-bar-kde: 30px
  photo-mac: 284px
  photo-windows: 266px
  photo-kde: 268px
  photo-gnome: 296px
  slot-width: 150px
  slot-height: 58px
  knot-pad: 104px
  library: 300px
  editor-least: 420px
  sheet: 560px
```

## Elevation & Depth

Depth is surface colour first, outline second, shadow last. The canvas is the lowest level, the panel sits one step up, cards one step above the panel, and anything floating (menus, the palette, sheets, tooltips, the toast) one step above what it covers, with a hairline ring and a soft shadow. Dark themes lean on the ring because shadows barely show; light themes give cards a hairline instead of a shadow. Sheets darken what is behind them with a scrim (black at 45 % in dark, 25 % in light). Nothing else casts a shadow, except the mouse photo, which stands on the panel with a soft drop shadow.

## Shapes

Radii come from the style. Nested shapes are concentric: an inner radius is the outer radius minus the inset, and when the inset is larger than the outer radius the inner shape takes its own token. Round shapes are reserved for things that are round: dots, switches, the tap slot in the knot, the press pulse, GNOME's close button.

```yaml
rounded:
  none: 0px
  full: 9999px
  mac:
    sm: 6px
    md: 10px
    lg: 14px
    xl: 16px
  windows:
    sm: 2px
    md: 4px
    lg: 8px
    xl: 8px
  kde:
    sm: 2px
    md: 4px
    lg: 6px
    xl: 6px
  gnome:
    sm: 4px
    md: 8px
    lg: 12px
    xl: 12px
```

`md` is a control (button, segmented control, input), `lg` a card, slot or preset, `xl` a popover, sheet or the Mac panel, `sm` a chip inside a control or a sidebar item.

## Motion & Micro-interaction

Motion answers the person: it confirms a press, shows where something came from, or shows the gesture the hand just made. It is quick (always under 300 ms), eases out for anything that responds or enters, eases in and out for anything that travels across the screen, and never eases in. Things repeated many times a day (selecting a row, switching a segment, typing in the palette) do not animate their layout. When the system asks for reduced motion, movement becomes a fade or an instant change, and nothing loops.

What moves:

- **Menus** fade in and settle from just above their trigger; they leave faster than they came.
- **The action library** slides open from the right as the photo column narrows, and closes the same way.
- **Sheets** fade in with the scrim and settle from 97 %; Escape, a click outside or Done closes them.
- **A preset** draws its threads in one after another, then settles; the slots it filled update at once.
- **A press on the mouse** sends a pulse ring out of its dot on the photo, and selects that button.
- **A gesture on the mouse** lights the thread and the slot of the direction it fires.
- **The selected dot** grows into place; the press pulse and hover grow on the same curve.
- **The toast** rises a few points into place and fades out after a few seconds.
- **Switches** slide their knob; **segmented controls** move their pressed fill.

```yaml
motion:
  state-change:
    duration: 120ms
    delay: 0ms
    timingFunction: cubic-bezier(0.23, 1, 0.32, 1)
  dot-grow:
    duration: 180ms
    delay: 0ms
    timingFunction: cubic-bezier(0.23, 1, 0.32, 1)
  popover-enter:
    duration: 160ms
    delay: 0ms
    timingFunction: cubic-bezier(0.23, 1, 0.32, 1)
  popover-exit:
    duration: 110ms
    delay: 0ms
    timingFunction: cubic-bezier(0.23, 1, 0.32, 1)
  surface-enter:
    duration: 220ms
    delay: 0ms
    timingFunction: cubic-bezier(0.23, 1, 0.32, 1)
  surface-exit:
    duration: 140ms
    delay: 0ms
    timingFunction: cubic-bezier(0.23, 1, 0.32, 1)
  slide:
    duration: 240ms
    delay: 0ms
    timingFunction: cubic-bezier(0.77, 0, 0.175, 1)
  switch:
    duration: 180ms
    delay: 0ms
    timingFunction: cubic-bezier(0.77, 0, 0.175, 1)
  thread-draw:
    duration: 280ms
    delay: 90ms
    timingFunction: cubic-bezier(0.23, 1, 0.32, 1)
  press-pulse:
    duration: 520ms
    delay: 0ms
    timingFunction: cubic-bezier(0.23, 1, 0.32, 1)
  toast:
    duration: 180ms
    delay: 0ms
    timingFunction: cubic-bezier(0.23, 1, 0.32, 1)
```

`thread-draw` staggers each thread by its delay. `slide` is the only travelling motion: the sidebar's selection, the sidebar itself showing and hiding, and the window frame.

## Voice & Content Strategy

- **Tone of voice:** plain, precise and calm. Say what a control does, not what it is. No exclamation marks, no marketing words, no "please".
- **Capitalization:** sentence case everywhere: labels, buttons, titles, menu items, section labels. Proper nouns keep their capitals (Mission Control, System Settings, 1Password). The macOS menu bar menu follows the system's title case.
- **Terminology:** a *button* is a control on the mouse; *Default* is what the mouse does on its own; *One action* replaces it; *Gestures* are hold and move with a *tap* and four *directions*; a *preset* fills the directions; a *setup* fills the whole mouse; *Every app* is the base and an app *profile* changes some buttons in one app or a group of apps. Never "binding", "mapping", "macro" or "trigger" in the interface.
- **Button and action labels:** a verb naming the outcome ("Use this setup", "Add an app…", "Record a shortcut…"). "…" (one character) when the button opens a further choice, and for progress.
- **Descriptions:** one line per control, one phrase, no closing full stop. No intro paragraphs above cards and no hint that repeats a label. Two sentences keep their full stops.
- **Empty and error states:** say what belongs there and how to fill it ("Not set" in a slot; "No action matches. Record a shortcut instead."). An error says what failed and the next step; a missing permission names the setting and offers the button that opens it.
- **Numbers and units:** a space between a number and its unit (300 pt, 1600 DPI, 5 min); battery as a whole percentage; tabular figures where numbers change in place.
- **Keyboard shortcuts:** drawn as keycaps in macOS order (⌃ ⌥ ⇧ ⌘, then the key); in sentences, the symbols without spaces (⌃⌥F12).

## Components

The window is built from a small kit; every view names a component or a token, never a literal. Component code lives under `crates/musubi-desktop/src/view/`.

- **Sidebar**: device switcher (photo thumbnail, name, battery and connection, ▴▾), page items with icon and label, and the foot. The foot is Settings, with an accent dot while a newer version waits that Settings has not shown yet. Above it nothing shows while all is well; when something needs the person, a small card says so in a whole sentence with its one step: "Not allowed to press keys yet" with Allow in System Settings… (macOS), or "Dry run" as a plain note. It stays in view on every page, since a missing permission makes every action do nothing; with the sidebar hidden, the sidebar's button carries a dot for it.
- **Settings**: a window of its own, one at a time, opened from the sidebar's Settings, ⌘, (Ctrl+, elsewhere) and the menu bar's Settings…, without bringing up the main window. A 200 wide list of sections on the left (General, Appearance, Shortcuts, Permissions on macOS only, About and updates) and the section's rows on a card on the right, on the two rails, a hairline between rows. On macOS the list sits on the sidebar material under a transparent title bar, and the content is flat, with no panel or outline around it, as in the system's own settings; Windows, KDE and GNOME keep their main window's chrome. Every change applies as it is made: there is no Done. Language is a menu, since three choices are too many for segments beside its description; Theme keeps its three segments, and the look is always the system's. Permissions lists only pressing keys: Musubi opens only its mice's vendor channels and taps mouse events, neither of which needs Input Monitoring. Shortcuts lists Musubi's own keyboard shortcuts, one row each, with the keys as small keycaps on the control rail: side by side in macOS's order on macOS (⌃ ⌘ S), joined by + on Windows and Linux (Ctrl + B); read only, and a list so more can join it.
- **Wheel**: a tab of each mouse that keeps settings, for what its wheels keep in the mouse itself. Where the mouse has SmartShift: the wheel in Notches or Free spin, and SmartShift as Off, Light flick, Medium or Firm flick, each a threshold the mouse keeps (a threshold read back shows as the choice whose range holds it, and one from 50, where the wheel stays in notches, as Off). The mode follows the mode shift button: a press reads the mouse again, and the chosen mode can be clicked again to send it. Where it has a thumb wheel: Reverse direction, set in the mouse so it holds on every system. A mouse with neither gets one card: the MD301's says its wheel switches by itself with no setting for when, and any other that it keeps no wheel settings. On macOS a last card leads to Scrolling, which every mouse shares. The high-resolution wheel is left as the system sets it.
- **Header**: the sidebar's button (main window only, with its dot); page title; "In use now"; the app profile menu as a quiet button with the app's icon.
- **Stage**: photo with hotspots (a ring; filled when the button has something set; accent with a halo when selected; a tooltip with the name on hover; a pulse on a press), the view switch, the button list (dot, name, summary), the press hint.
- **Editor**: display name and a one-line summary; the Default / One action / Gestures segmented control; for gestures the preset grid, the knot and the Feel row; the On the mouse row where the mouse can be changed itself.
- **Mouse memory**: a control that reaches Musubi only once the mouse's own memory changes (a G203's DPI button) asks first, in a sheet naming the mouse, before its first action; Musubi then writes the mouse once and leaves it so, even while closed. While the memory holds Musubi's key, the editor shows a warning card (warn edge, Alert icon) saying so, with Restore the mouse. Settings, General, has Restore the mice for every connected mouse, listing by the mice's own names what each holds.
- **Sensitivity**: in the Customize… sheet, a stepper (less, the name, more) on each side of the pad for the direction there, and one below for all, with a switch: The same in every direction. On, the sides are dimmed and follow it; off, it is dimmed and each side keeps its own. Directions that do nothing have no stepper.
- **Joystick**: a section of the Customize… sheet for any gesture. One switch holds every direction that goes on well (keys, clicks, volume, zoom, scrolling), dimmed when none does; the other, Diagonals, makes both directions act between two. With diagonals the pad loses its cross and lights an eighth of the circle instead of a quarter, and the knot's ball goes wherever the hand does.
- **Report**: from the link beside the press hint on Buttons, a sheet for a button Musubi misses. It listens while it is open, says how many signals arrived and the last one, and shows the whole report in plain text before Copy or Open a GitHub issue; nothing is sent by itself.
- **Stays on**: in the Customize… sheet, what leaves a gesture on once its button is let go: nothing, a tap (in place of the tap's action) or a half-second press without moving, until the next press. While on, the button shows as held; another app coming forward turns it off.
- **Hold**: in a gesture's direction, a chip for any action that can go on while the pointer stays that way: keys and clicks stay down, the rest repeats, faster further out. With any direction held the gesture works as a stick: its edge is half a step out, and Repeat and Coming back are not offered.
- **Pie**: four quarters of a ring around the pad that holds the tap and the ball that follows the hand; a quarter opens the library. Shortcuts in a quarter are written with the Mac's symbols.
- **Library**: a 300 wide column that slides in on the right with what it fills ("Left on Back"), Close, search, Suggested, Record a shortcut…, the action groups, and that direction's options; it stays open after a pick, closes with Close or Escape, and on a narrow window takes the photo column's place so the editor keeps 420 for the knot. With the sidebar shown that is any window under 1020 wide; hiding the sidebar gives the photo its room back.
- **Sheet**: a 560 wide modal with a live miniature, rows on the rails, and Done; every change applies as it is made, so there is no Cancel.
- **Setup cards**: a name, three lines of what changes, "Use this setup".
- **Toast**: what just changed, with Undo.

### The mark

The onigiri: the rice's rounded triangle in real rice, white at the top left (#FFFFFF) shading to #EDE4D8, with a faint warm shade at the foot (#8A6A48 at 20 %), and a face in ink (#2B2522): two round eyes set low and wide, and a small smile. No band of nori. The app icon sets it on a sumi tile (#3A3937 to #1C1B1A); the menu-bar icon is one colour with the eyes cut out, for the system to tint.

The face is sized optically: the smaller the mark, the bigger its eyes in proportion, so it still reads. Units are the mark's 120 by 120 drawing; a size is how wide its 92-unit box around the rice shows on screen.

| Box on screen | Eye radius | Mouth |
|---|---|---|
| 96 pt and up (About) | 3.5 | smile |
| 48 pt (About and updates, in Settings) | 4 | smile |
| 34 pt | 5 | smile |
| 26 pt | 6 | smile |
| 20 pt | 7 | smile |
| 18 pt and below (menu bar, small icons) | 8 | eyes only |

Between two sizes the radius follows a straight line. For an eye radius r, with g = r − 2.3 (the radius the face was first drawn with):

- the eyes sit at 60 ± (11.5 + r / 2) across and 70.5 − g / 4 down;
- the smile is k = 1 + 0.22 g times a curve 6 wide and 1.5 deep, stroked 1.7 (1 + 0.3 g), with its ends r + 3.3 + 0.4 (k − 1) below the eyes.

The mark shows once per window: at 24 pt at the head of the main window's sidebar beside Musubi's name, and at 48 pt beside Musubi's version in Settings' About and updates; title bars and other pages leave it out. In the sidebar its face is painted over the rice, so it can change expression for a moment and come back to rest. Every change is a morph of the same strokes, never a crossfade:

| Expression | When | Into, held, back |
|---|---|---|
| Happy: the eyes bend into arcs, the rice squashes a little and springs back | Home opens | 200, 900, 200 ms |
| Wink: the right eye closes | a change is undone | 180, 900, 200 ms |
| Cat: the smile turns into ω | the mark is hovered, at most every 4 s | 180, 900, 200 ms |
| Blink | now and then, every 6 to 10 s while the window is in front | 90, 0, 140 ms |

At 24 pt Happy and the blink read clearly, Wink and Cat only just. With reduced motion every change is instant and nothing blinks.

```yaml
components:
  button-primary:
    backgroundColor: "{colors.primary}"
    textColor: "#FFFFFF"
    typography: "{typography.strong}"
    rounded: "{rounded.mac.md}"
    height: 28px
    padding: 14px
  button-quiet:
    backgroundColor: "{colors.mac.dark.card}"
    textColor: "{colors.mac.dark.on-surface}"
    typography: "{typography.strong}"
    rounded: "{rounded.mac.md}"
    height: 28px
    padding: 10px
  segmented:
    backgroundColor: "{colors.mac.dark.card}"
    textColor: "{colors.mac.dark.muted}"
    typography: "{typography.row}"
    rounded: "{rounded.mac.md}"
    height: 28px
  segmented-pressed:
    backgroundColor: "{colors.mac.dark.segment}"
    textColor: "{colors.mac.dark.on-segment}"
  sidebar-item:
    textColor: "{colors.mac.dark.muted}"
    typography: "{typography.row}"
    rounded: "{rounded.mac.sm}"
    height: 30px
  sidebar-item-selected:
    backgroundColor: "{colors.mac.dark.selected}"
    textColor: "{colors.mac.dark.on-surface}"
  list-row:
    typography: "{typography.row}"
    rounded: "{rounded.mac.sm}"
    height: 28px
  list-row-selected:
    backgroundColor: "{colors.mac.dark.selected}"
  preset-card:
    backgroundColor: "{colors.mac.dark.card}"
    textColor: "{colors.mac.dark.on-surface}"
    typography: "{typography.description}"
    rounded: "{rounded.mac.lg}"
    height: 66px
  preset-card-selected:
    backgroundColor: "{colors.mac.dark.selected}"
  slot:
    backgroundColor: "{colors.mac.dark.card}"
    textColor: "{colors.mac.dark.on-surface}"
    typography: "{typography.strong}"
    rounded: "{rounded.mac.lg}"
    width: 150px
    height: 58px
  knot-pad:
    rounded: "{rounded.full}"
    size: 104px
  knot-ball:
    backgroundColor: "{colors.primary}"
    rounded: "{rounded.full}"
    size: 20px
  library:
    backgroundColor: "{colors.mac.dark.canvas}"
    width: 300px
  sheet:
    backgroundColor: "{colors.mac.dark.float}"
    rounded: "{rounded.mac.xl}"
    width: 560px
  hotspot:
    size: 11px
    rounded: "{rounded.full}"
  hotspot-selected:
    backgroundColor: "{colors.primary}"
    size: 13px
  chip:
    textColor: "{colors.mac.dark.on-surface}"
    typography: "{typography.description}"
    rounded: "{rounded.full}"
  chip-selected:
    backgroundColor: "{colors.primary}"
    textColor: "#FFFFFF"
```

The component tokens show the Mac dark values; every other style and theme uses the same component with its own `colors.<style>.<theme>` and `rounded.<style>` tokens.

### Updates

Musubi learns of a newer version from its channel's feed: Stable (each release) or Dev (builds of `dev`, made by hand). Settings chooses the channel, whether Musubi looks Automatically (10 s after start, then every 6 hours) or When I ask, and whether the first start after an update says so. Code lives in `view/updates.rs`; `scripts/release-feed.sh` writes the feed and git-cliff the notes (`cliff.toml`).

**About and updates** is the last section of Settings, one card: the onigiri at 48 pt beside Musubi's name, "Version X" and the check's state, with that state's action on the control rail; under them the channel, Look for updates and Show what's new after an update; at its foot "What's new in X" for the version running. The version is written once. Check for Updates… in the menu bar opens Settings here and checks.

| State | Line | Action |
|---|---|---|
| Not asked yet | nothing | Check now |
| Checking | a turning ring and "Checking for updates…"; the ring holds still with reduced motion | none |
| Up to date | "Musubi is up to date" | Check now |
| A newer version | an accent dot and "Musubi X is available" | What's new, then Download (this system's build, else its notes) |
| Couldn't check | "Couldn't check for updates" in `warn` | Try again |

While a newer version waits, the sidebar's Settings carries a small accent dot until Settings has shown it, so the news is seen from any page.

**The opening after an update** plays once, on the first start of a version newer than the last to open; never on a fresh install, nor when Settings turns it off. A soft light rises through the whole window from its foot in 350 ms, easing out, and the window's edge lights 80 ms behind it. The sidebar's onigiri goes Happy as the light passes it (330 ms). At 1 s a card rises into the foot of the sidebar: it fades in over 300 ms while a quick spring (stiffness 500, damping 25, settled in about 500 ms) carries it up 50 pt. It holds "Musubi has been updated", a close button and What's new in X; the onigiri stays at the head of the sidebar. It leaves by itself 15 s later, as a thin bar along its foot empties, fading out as it drops 10 pt; the bar holds while the pointer is over the card. The light is white in dark themes and the accent, fainter, in light ones. With reduced motion there is no light and the card simply appears and goes. With the sidebar hidden, the card waits and the sidebar's button carries the accent dot; the card comes in when the sidebar is shown, so it is never missed. Hiding the sidebar while the card shows ends a hover. This is the one moment longer than 300 ms: it comes once per version.

**What's new** is a 400 wide panel over the scrim. The onigiri hops (from 240 ms, 560 ms, overshooting) and goes Happy (300 ms); twelve grains of rice burst from it and fall (from 380 ms in four waves 25 ms apart, 900 ms each); the version rolls up from the one before (from 520 ms, 520 ms); the highlights come in 60 ms apart from 700 ms (320 ms each), and the actions at 920 ms. Continue, Escape or a click outside closes it; opened from Settings, it shows over the Settings window. For the version running its highlights are the New items of its section in the release notes built in, each with its first sub-bullet as the detail, at most four; for a version on offer, the feed's. With reduced motion it simply appears.

### Lifecycle

Musubi lives in the menu bar (the system tray on Windows and Linux) and keeps working with no window open: closing the window or Settings never quits it; only Quit Musubi does, in the menu bar menu or in Settings' General. Opening Musubi again while it runs brings its window forward: macOS hands a second launch to the running app as a reopen, and on Windows and Linux a second launch asks the running Musubi to open its window, then exits. Show Musubi in the menu bar hides or shows the icon at once; hidden, opening Musubi again is the way back. Open Musubi at login is set in the system itself (a login item on macOS, the Run key on Windows, an autostart entry on Linux) and read back from it each time Settings comes forward, so a change made in the system's own settings shows. When macOS holds the login item back, the row says so and offers Open Login Items; a copy run from the disk image or a temporary copy cannot turn it on and says to move Musubi to Applications. A start at login opens no window: macOS tells Musubi it was opened as a login item, and on Windows and Linux the entry passes `--background`. Dry runs and debug scenes act on nothing, so they run beside the real Musubi.

`just memory-test` closes and opens the window ten times in a throwaway home folder and fails if Musubi's memory after the last close is more than 8 MB above what it was after the second (`scripts/memory-test.sh`).

### Mouse pictures

Any mouse without support of its own gets Musubi's own render of a classic, unbranded one from above, two buttons and a wheel, built into the app (`crates/musubi-desktop/assets/mice`); a second render adds the back and forward buttons, shown only where Musubi has found one. The other photos are their makers' renders: the ProArt's three views from ASUS's eStore, and each Logitech mouse's buttons render with its markers from the OpenLogi project's mirror (`assets.openlogi.org`) of Logitech's device depots. They are not Musubi's to redistribute, so the Linux packages carry none and each person's Musubi downloads them itself, the first time the window shows a mouse, from the addresses and sha256 pins in `crates/musubi-desktop/assets/renders.txt` (which `scripts/sync-assets.sh` reads too). A file that does not match its pin is refused and logged. They are kept in the user's cache (`~/Library/Caches/Musubi/devices` on macOS, `%LOCALAPPDATA%\Musubi\devices` on Windows, `$XDG_CACHE_HOME/musubi/devices` or `~/.cache/musubi/devices` on Linux), after any copy installed with the app; what is there and matches is never downloaded again, and a failed mouse is tried once more at the next launch. Until a picture arrives, offline, or with downloads off, the window draws its own outline in its place, and redraws when the picture comes.

Settings' General has Download mouse pictures, on by default, which names both servers; off, nothing is downloaded, and pictures already kept still show.

Each render is kept beside smaller copies for the sizes the window draws, 64, 360 and 920 px on the longer side: the sidebar's thumbnail (32 pt), Home's photo (180 pt) and the Buttons photo (up to 460 pt), at 2x. The window draws the smallest copy at least as large as its place, and the 920 px copy instead of a larger original. The dots are fractions of the picture, so a copy never moves them.

## Do's and Don'ts

- Do give each screen one focal point: on Buttons it is the selected button's editor.
- Do use the accent for one thing per screen: the selection, or the one primary button in a sheet. A state is a dot, not a coloured button.
- Do mark on each photo only the buttons that photo shows, and turn to a photo that shows the selected button.
- Do start gestures from a preset and keep Custom as the state the person reaches by changing a direction.
- Do keep tuning (step, movement) in the Customize… sheet with a live miniature; the main view shows one Feel row.
- Do apply every change as it is made, and offer Undo in the toast instead of a Cancel button.
- Do take sizes, colours, radii and timings from the tokens: no literal outside the tokens module, and a new number is a new named token.
- Do check every view by looking at it: render it in each style, light and dark, at the opening size and the smallest, before calling it done.
- Don't show a label for every button on the photo; the list says what each button does.
- Don't stack every option in the editor: no inline action list, no paragraphs of help, no tuning chips in the main view.
- Don't mix depth strategies within a style, and don't use colour or gradients as decoration.
- Don't animate layout for actions repeated many times a day, don't loop anything, and don't move anything when the system asks for reduced motion.
- Don't name other apps in the interface or in code; credit them in `ACKNOWLEDGEMENTS.md`.
