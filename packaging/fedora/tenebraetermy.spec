%global debug_package %{nil}

Name:           tenebraetermy
Version:        0.2.10
Release:        1%{?dist}
Summary:        GPU-accelerated terminal emulator (Qt Quick, KDE Frameworks 6, Rust)
License:        GPL-3.0-or-later
URL:            https://github.com/tenebraemiles/tenebraetermy
Source0:        %{name}-%{version}.tar.gz

BuildRequires:  cargo
BuildRequires:  rust
BuildRequires:  gcc-c++
BuildRequires:  lld
BuildRequires:  qt6-qtbase-devel
BuildRequires:  qt6-qtbase-private-devel
BuildRequires:  qt6-qtdeclarative-devel
BuildRequires:  qt6-qtsvg-devel
BuildRequires:  qt6-qtwayland-devel
BuildRequires:  qt6-qtshadertools-devel
BuildRequires:  vulkan-headers
BuildRequires:  kf6-kcoreaddons-devel
BuildRequires:  kf6-kwindowsystem-devel
BuildRequires:  kf6-knotifications-devel
BuildRequires:  kf6-kcrash-devel
BuildRequires:  kf6-kiconthemes-devel
BuildRequires:  kf6-kglobalaccel-devel
BuildRequires:  layer-shell-qt-devel
BuildRequires:  librsvg2-tools
BuildRequires:  desktop-file-utils
BuildRequires:  hicolor-icon-theme

Requires:       qt6-qtdeclarative
Requires:       qt6-qtsvg
Requires:       qt6-qtwayland
Requires:       hicolor-icon-theme
Recommends:     qqc2-desktop-style
Recommends:     breeze-icon-theme
Recommends:     vulkan-loader

%description
Tenebraetermy is a GPU-accelerated terminal emulator written in Rust and Qt Quick
with full KDE Frameworks 6 integration (KWin background blur, KNotifications,
KAboutData, KCrash, KIconThemes, and Wayland drop-down mode via KGlobalAccel and
LayerShellQt).

%prep
%autosetup -n %{name}-%{version}
cargo_ver=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
if [ "$cargo_ver" != "%{version}" ]; then
    echo "Spec version %{version} != Cargo.toml $cargo_ver" >&2
    exit 1
fi

%build
export QMAKE=%{_bindir}/qmake6
export CARGO_TARGET_DIR="%{_builddir}/%{name}-%{version}/target"
cargo build --release --locked

%check
export QMAKE=%{_bindir}/qmake6
export CARGO_TARGET_DIR="%{_builddir}/%{name}-%{version}/target"
cargo test --release --locked

%install
install -Dm755 target/release/%{name} %{buildroot}%{_bindir}/%{name}
install -Dm644 assets/%{name}.desktop %{buildroot}%{_datadir}/applications/%{name}.desktop
desktop-file-validate %{buildroot}%{_datadir}/applications/%{name}.desktop
install -Dm644 assets/%{name}.notifyrc %{buildroot}%{_datadir}/knotifications6/%{name}.notifyrc
install -Dm644 assets/%{name}.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/%{name}.svg

for size in 16 22 24 32 48 64 128 256; do
    src="assets/%{name}.svg"
    if [ "$size" -le 24 ]; then
        src="assets/%{name}-small.svg"
    fi
    install -d "%{buildroot}%{_datadir}/icons/hicolor/${size}x${size}/apps"
    rsvg-convert -w "$size" -h "$size" "$src" -o "%{buildroot}%{_datadir}/icons/hicolor/${size}x${size}/apps/%{name}.png"
done

for shell in bash zsh fish; do
    install -Dm644 "shell-integration/%{name}.${shell}" "%{buildroot}%{_datadir}/%{name}/shell-integration/%{name}.${shell}"
done

%files
%license LICENSE
%license THIRD-PARTY-NOTICES.md
%license licenses/*
%{_bindir}/%{name}
%{_datadir}/applications/%{name}.desktop
%{_datadir}/knotifications6/%{name}.notifyrc
%{_datadir}/icons/hicolor/scalable/apps/%{name}.svg
%{_datadir}/icons/hicolor/*/apps/%{name}.png
%{_datadir}/%{name}/

%changelog
* Fri Jan 01 2027 Tenebraetermy Contributors <https://github.com/tenebraemiles/tenebraetermy> - 0.2.10-1
- Guard cosmic-text shaping against empty font databases in fontless build environments

* Fri Jan 01 2027 Tenebraetermy Contributors <https://github.com/tenebraemiles/tenebraetermy> - 0.2.9-1
- Fix font shaping pool unit test when building in minimal containers without system fonts

* Fri Jan 01 2027 Tenebraetermy Contributors <https://github.com/tenebraemiles/tenebraetermy> - 0.2.8-1
- Speed up Windows startup (fast-start font seeding, deferred WSL probe, lazy QML panels/dialogs) and optimize cross-platform frame caching, cursor blink, shaping pool, and process polling

* Thu Dec 31 2026 Tenebraetermy Contributors <https://github.com/tenebraemiles/tenebraetermy> - 0.2.7-1
- Add Windows Run as administrator profile option (UAC elevation) and per-tab Administrator shield and amber accent indicators

* Thu Dec 31 2026 Tenebraetermy Contributors <https://github.com/tenebraemiles/tenebraetermy> - 0.2.6-1
- Keep current folder names readable in tab titles, center tab labels optically, and span the active tab accent line across the full tab width

* Wed Dec 30 2026 Tenebraetermy Contributors <https://github.com/tenebraemiles/tenebraetermy> - 0.2.5-1
- Modernize tab bar design, adopt KDE Konsole tab naming and path abbreviation, fix Windows WSL-to-PowerShell home folder handling, and add Git Bash, cmd.exe, and remote SSH current-path tracking

* Mon Dec 28 2026 Tenebraetermy Contributors <https://github.com/tenebraemiles/tenebraetermy> - 0.2.4-1
- Add SSH folders with drag-and-drop ordering/moving, reusable saved usernames and server domains, and update dependencies

* Wed Dec 23 2026 Tenebraetermy Contributors <https://github.com/tenebraemiles/tenebraetermy> - 0.2.3-1
- Add automatic scrolling during drag text selection and right-click Start/End Selection Here menu actions

* Thu Dec 17 2026 Tenebraetermy Contributors <https://github.com/tenebraemiles/tenebraetermy> - 0.2.2-1
- Answer synchronous terminal queries directly on the PTY thread, fit oversized fallback glyphs into cells, track glyph atlas generations, and keep cursor steady while typing

* Tue Dec 15 2026 Tenebraetermy Contributors <https://github.com/tenebraemiles/tenebraetermy> - 0.2.1-1
- Fix false SSH failure dialog when closing sessions whose remote shell exits with a non-zero status

* Tue Dec 15 2026 Tenebraetermy Contributors <https://github.com/tenebraemiles/tenebraetermy> - 0.2.0-1
- Release 0.2.0 with full KDE Frameworks 6 integration, blur background, and custom background images
