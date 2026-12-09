# To do: bring the Windows look to Linux

Note left on 2026-12-09, at the end of the Windows port, to be finished on Linux (Arch, KDE
Plasma, Wayland). Work on this branch (`feature/linux-windows-look`) and merge it into `main` when
it's done; delete this file then, or turn it into a line in `docs/windows-port.md`.

**Goal:** the tab bar and the Settings sidebar on Linux should look as close as possible to the
Windows version. It doesn't need to match pixel for pixel, but someone switching between the two
should recognise the same app.

## What Windows looks like now

Tabs, plain (the current tab raised with a thin border; short separators between the others):

![Windows tabs](screenshots/windows/tabs.png)

Tabs, with the pointer over the third one (a soft pill on hover):

![Windows tabs, hover](screenshots/windows/tabs-hover.png)

Settings: small capitals for the group headers with a line above each group (except the first),
entries indented under them, small monochrome icons, and a thin accent bar beside the selected
page instead of a filled highlight:

![Windows Settings](screenshots/windows/settings.png)

## What Linux looks like now

The classic attached tabs, and a sidebar with a filled highlight and the desktop's colourful icons:
see `screenshots/tab-widths.png`, `screenshots/main.png` and `screenshots/settings-startup.png`.

## Where the code is (`qml/main.qml`)

Everything Windows-specific is behind `Qt.platform.os === "windows"`:

- **Tab bar** (`header: ToolBar`, id `headerBar`): clipped on Windows, with an opaque backdrop
  `Rectangle` (FluentWinUI3 doesn't paint tool bars, and the window is transparent for the
  background opacity). The `TabBar`'s `contentHeight`, `Layout.maximumHeight` and `AlignVCenter`
  make the tabs fill the bar and stay centred.
- **Tab delegate** (`TabButton`): the `tabShape` item draws the pills: `tabPill` (radius 7, inset 2
  px sideways and 3 px vertically; current tab `shade(0.13)` with a `shade(0.2)` border, hover
  `shade(0.065)`), plus a 1 px separator at half the pill's height (`shade(0.22)`).
  `shade(amount)` mixes the window colour with the text colour, so it works in light and dark
  palettes. On Windows the style's own background is hidden (`background.visible = false`); the
  title and close button are centred on the pill (`verticalCenterOffset`, `rightMargin: 8`).
- **Settings sidebar** (`delegate: Item { id: categoryRow … }`): `readonly property bool fluent`
  switches on the group-header line, upper-case headers at 0.8× size with 0.6 letter spacing and
  0.6 opacity, the 8 px indent of the entries, and more room above each group.

## How to approach it

- Linux runs the KDE style (`org.kde.desktop`) when it's installed, otherwise Fusion, so simply
  removing the `windows` checks won't do: those styles paint tab and tool bar backgrounds of
  their own, highlight list entries differently, and size things differently.
- Probably simplest: turn the checks into one property, e.g. `readonly property bool modernTabs`
  (and the same for the sidebar), true on both platforms, and hide or replace the style's
  background on Linux the way the Windows code does. Then compare the KDE style with Fusion
  (`QT_QUICK_CONTROLS_STYLE=Fusion`) and light with dark.
- The Fluent style draws the accent bar beside the selected sidebar entry by itself. On Linux it
  will need drawing, e.g. a 3 px rounded `Rectangle` in `palette.highlight` on the entry's left,
  with a subtle `shade()` fill instead of the full highlight.
- Icons: Windows bundles Breeze icons (`assets/icon-themes/`, Windows only); on KDE the desktop's
  icon theme is used, which is fine. The sidebar entries could ask for the `-symbolic` variants
  so they're monochrome like on Windows.
- Keep the Windows look exactly as it is, and check the tab height and width settings
  (`screenshots/tab-heights.png`, `tab-widths.png`) and the drop-down terminal on Linux.
- Update the Linux screenshots in `docs/screenshots/` and the README afterwards.
