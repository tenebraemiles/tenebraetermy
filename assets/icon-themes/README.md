# Bundled icons (Windows)

Windows has no freedesktop icon theme, so the icons the interface asks for by name
(`icon.name: "tab-new"`, ...) are bundled for it. On Linux the desktop's theme is used and these
files aren't built in (`assets/windows_icons.qrc` is only added on Windows, see `build.rs`).

- `breeze/`: icons from KDE's [Breeze icon theme](https://invent.kde.org/frameworks/breeze-icons),
  version 6.32.0 (`icons/<context>/<size>/<name>.svg`), the 16 and 22 px sizes (a larger size when
  there is no small one).
  The Fluent style draws every icon in the text color, so full-color icons would be solid
  shapes: these names hold a monochrome Breeze icon instead (file ← Breeze icon):
  `utilities-terminal` ← `utilities-terminal-symbolic`, `preferences-desktop-color` ←
  `color-picker`, `preferences-desktop-font` ← `font`, `preferences-desktop-keyboard-shortcut` ←
  `input-keyboard`, `preferences-desktop-notification-bell` ← `notifications`, `preferences-system` ←
  `settings-configure`, `dialog-information` ← `help-about`.
- `breeze-dark/`: the same files with the text color (`ColorScheme-Text`, `#232629`) changed to
  Breeze Dark's `#fcfcfc`, as breeze-icons does when it builds its dark theme.

`cpp/app.h` picks one of the two after the system's light or dark mode.

The icons are licensed under the GNU LGPL version 3 or later; see `COPYING-ICONS` (from the
breeze-icons repository). Tenebraetermy's license (GPL-3.0-or-later, `LICENSE`) is compatible.

To add an icon: take `icons/<context>/22/<name>.svg` (and `16/`) from the same breeze-icons
version, copy it into `breeze/16` and `breeze/22`, make the `breeze-dark` copy, and list the
files in `assets/windows_icons.qrc`.
