import QtCore
import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import com.tenebrae.term

// The interface uses the platform's Controls style and palette (KDE: org.kde.desktop / Breeze with
// the user's color scheme and icon theme), so no colors are hardcoded here.
ApplicationWindow {
    id: window

    property int nextUid: 1
    // Set by WindowHub.openWindow (see cpp/windowhub.h). The primary window is the one opened on
    // startup: it restores the session, remembers its size and can be the drop-down terminal.
    // Other windows start with the tabs given in `startTabs` (moved from another window, as
    // { customTitle, tree } with live sessions in the tree, see paneTree) or a new tab.
    property bool primary: false
    // True when launched specifically for an elevated profile (--profile), so it doesn't restore
    // or overwrite the standard user's session or hijack drop-down mode.
    property bool elevatedLaunch: false
    readonly property bool isElevated: WindowHub.isElevated()
    property var startTabs: null
    property int startCurrent: 0
    property int startWidth: 0
    property int startHeight: 0
    // Uses the tab count, so it's re-evaluated when tabs are added or removed.
    property Item currentPage: views.count > 0 ? views.itemAt(tabBar.currentIndex) : null
    // The focused pane of the current tab, and its terminal.
    property Item currentPane: currentPage ? currentPage.activePane : null
    property Item currentView: currentPane ? currentPane.view : null

    width: 960
    height: 620
    // Shown from Component.onCompleted, maximized or not depending on the settings.
    // Transparent window background: the terminal paints its own background, with the configured
    // opacity, so the desktop can show through it. The tab bar and search bar stay opaque (on
    // Windows the Fluent style doesn't paint tool bars, so the header gets a background of its own).
    color: "transparent"
    title: (isElevated ? "Administrator: " : "")
           + (currentPage && currentPage.displayTitle !== ""
              ? currentPage.displayTitle + " — Tenebraetermy"
              : "Tenebraetermy")

    // Persisted in ~/.config/tenebraetermy/tenebraetermy.conf
    Settings {
        id: settings
        // The profile new tabs use (a file name in the "profiles" folder, see src/profiles.rs).
        property string defaultProfile: ""
        // WSL distributions that already got a profile of their own (JSON list of names; see
        // addWslProfiles): a profile deleted by hand doesn't come back.
        property string wslProfilesAdded: "[]"
        // Reopen the last tabs and panes on startup (see saveSession), and what was open.
        property bool restoreSession: false
        // Drop-down mode (see DropDownController): height in percent of the screen, hide when
        // another application gets the focus, and the global shortcut.
        property bool dropDown: false
        property int dropDownHeight: 50
        property bool dropDownAutoHide: true
        // (F12 is often taken on Windows: by other programs, and reserved for debuggers.)
        property string dropDownShortcut: Qt.platform.os === "windows" ? "Ctrl+Shift+F12" : "F12"
        // Windows: F12 saved by earlier versions was moved to the new default (see Component.onCompleted).
        property bool dropDownShortcutMoved: false
        // Earlier versions defaulted tabTitleFormat to "%p:%D"; migrated once to Konsole's "%d : %p".
        property bool tabTitleFormatMigrated: false
        // SSH session manager panel (see sshPanel): which side of the window, whether it slides
        // in and out, how long that takes (ms), and its width.
        property string sshPanelSide: "left"
        property bool sshPanelAnimate: true
        property int sshPanelDuration: 250
        property int sshPanelWidth: 300
        // "lastSession" (what was open) isn't a property here: every window has its own Settings
        // object (with its own copy of the values), so it's read and written with value() and
        // setValue(), which go straight to the shared settings file.
        // Terminal settings (font, colors, cursor, scrollback, command, bell) live in profiles. The
        // keys below marked "(profile)" are from older versions: they become the first profile,
        // "Default", and aren't used after that.
        property string fontFamily: ""   // (profile) empty: automatic choice
        property int fontSize: 10        // points
        property bool swapMouseButtons: false
        property int historyLines: 10000
        property bool unlimitedHistory: false
        property int backgroundOpacity: 100   // percent
        property string theme: "tenebrae"      // color theme id (see src/colors.rs)
        // Edits to built-in themes as JSON {id: colors}; colors are 21 "#rrggbb" values in the order
        // of ThemeColors::to_list. User-made themes are files in the "themes" folder next to this
        // settings file (see src/themes.rs); `customThemes` is where older versions kept them.
        property string customThemes: "[]"
        property string themeOverrides: "{}"
        // Window on startup: "remember" (last size and maximized state) or "maximized".
        property string windowStartup: "remember"
        property bool startMaximized: false   // older setting, migrated to windowStartup
        // Last window size (normal, not maximized) and whether the window was maximized.
        property int windowWidth: 960
        property int windowHeight: 620
        property bool windowMaximized: false
        // Customized shortcuts as JSON {"action-id": ["primary", "alternate"]}; empty = defaults.
        property string shortcuts: ""

        // General
        property string command: ""                 // empty: the login shell
        property string startDirectory: "launch"    // "launch", "home" or "custom"
        property string customDirectory: ""
        property bool newTabsInCurrentDirectory: true
        // Tab titles; placeholders as in tabTitle(). A renamed tab uses its own text instead.
        property string tabTitleFormat: "%d : %p"
        onTabTitleFormatChanged: window.updateTabTitles()
        property bool confirmClose: true
        // Appearance
        property int lineSpacing: 0                 // extra pixels between lines
        property int padding: 4                     // pixels around the text
        property bool boldIsBright: true
        // Cursor
        property int cursorShape: 0                 // 0 block, 1 I-beam, 2 underline
        property bool cursorBlink: true
        // Window & tabs ("fixed" startup size uses these)
        property int initialColumns: 80
        property int initialRows: 24
        property string tabBar: "always"            // "always" or "multiple"
        property string tabSize: "normal"           // tab width, one of window.tabSizes
        property string tabHeight: "normal"         // tab height, one of window.tabHeights
        // Mouse & clipboard
        property bool copyOnSelect: false
        property bool warnMultilinePaste: true
        property bool hidePointerWhileTyping: true
        property int wheelLines: 3
        property string wordSeparators: ""          // empty: the default separators
        // Scrollback
        property bool scrollOnOutput: false
        // Bell
        property string bellMode: "sound"           // "sound", "visual", "both" or "off"
        property bool bellAttention: true
        // Notifications: a command that ran at least this long finished in the background (needs
        // shell integration), and how long a monitored tab must be quiet to count as silent.
        property bool notifyCommands: true
        property int notifyCommandSeconds: 10
        property int silenceSeconds: 10
    }

    // Shortcut actions shown in Settings. The ids and default keys live in src/shortcuts.rs.
    readonly property var shortcutActions: [
        { id: "new-tab", name: "New tab" },
        { id: "new-window", name: "New window" },
        { id: "ssh-panel", name: "SSH sessions panel" },
        { id: "close-tab", name: "Close tab" },
        { id: "next-tab", name: "Next tab" },
        { id: "previous-tab", name: "Previous tab" },
        { id: "move-tab-left", name: "Move tab left" },
        { id: "move-tab-right", name: "Move tab right" },
        { id: "move-tab-to-new-window", name: "Move tab to new window" },
        { id: "rename-tab", name: "Rename tab" },
        { id: "find", name: "Find" },
        { id: "clear-scrollback", name: "Clear scrollback" },
        { id: "save-output", name: "Save output as…" },
        { id: "copy", name: "Copy" },
        { id: "paste", name: "Paste" },
        { id: "zoom-in", name: "Increase font size" },
        { id: "zoom-out", name: "Decrease font size" },
        { id: "zoom-reset", name: "Reset font size" },
        { id: "scroll-page-up", name: "Scroll up one page" },
        { id: "scroll-page-down", name: "Scroll down one page" },
        { id: "scroll-top", name: "Scroll to top" },
        { id: "scroll-bottom", name: "Scroll to bottom" },
        { id: "previous-prompt", name: "Jump to previous prompt (shell integration)" },
        { id: "next-prompt", name: "Jump to next prompt (shell integration)" },
        { id: "copy-last-output", name: "Copy last command output (shell integration)" },
        { id: "split-left-right", name: "Split pane left / right" },
        { id: "split-top-bottom", name: "Split pane top / bottom" },
        { id: "close-pane", name: "Close pane" },
        { id: "zoom-pane", name: "Zoom pane (toggle)" },
        { id: "focus-pane-left", name: "Focus pane to the left" },
        { id: "focus-pane-right", name: "Focus pane to the right" },
        { id: "focus-pane-up", name: "Focus pane above" },
        { id: "focus-pane-down", name: "Focus pane below" }
    ]
    // Effective shortcuts: {"action-id": ["primary", "alternate"]} in Qt portable text.
    property var shortcutMap: ({})
    // A session for the key-sequence, theme and profile helpers, shared by all windows (a pane's
    // session could move to another window and close there).
    readonly property TerminalSession helperSession: WindowHub.helperSession()
    property bool initialized: false

    function defaultShortcutMap(session) {
        const map = {};
        for (const entry of session.defaultShortcuts()) {
            const [id, sequence] = entry.split("\t");
            (map[id] = map[id] || []).push(sequence);
        }
        return map;
    }

    function loadShortcuts(session) {
        const defaults = defaultShortcutMap(session);
        let saved = {};
        try { saved = settings.shortcuts ? JSON.parse(settings.shortcuts) : {}; } catch (e) { saved = {}; }
        const map = {};
        for (const action of shortcutActions)
            map[action.id] = (saved[action.id] !== undefined ? saved[action.id] : defaults[action.id]) || [];
        shortcutMap = map;
    }

    function shortcutBindings(map) {
        const bindings = [];
        for (const id in map)
            for (const sequence of map[id])
                if (sequence) bindings.push(id + "\t" + sequence);
        return bindings;
    }

    // Primary shortcut for an action (portable text), or "".
    function shortcutFor(id) {
        const list = shortcutMap[id];
        return list ? (list.find(s => s) || "") : "";
    }

    function displayShortcut(sequence) {
        return sequence && helperSession ? helperSession.keySequenceDisplay(sequence) : "";
    }

    // Qt's Quick Controls Menu (FluentWinUI3, Windows, Fusion, Basic) gives its ListView no
    // implicitWidth, so menus stay fixed at the background's 200 px and clip wider items or
    // shortcuts. Size each menu to its widest visible item right before it opens.
    function fitMenuWidth(menu) {
        if (!menu)
            return;
        let maxItem = 0;
        let maxTextPad = 0;
        for (let i = 0; i < menu.count; i++) {
            const item = menu.itemAt(i);
            if (!item || !item.visible)
                continue;
            if (item.implicitTextPadding !== undefined)
                maxTextPad = Math.max(maxTextPad, item.implicitTextPadding);
        }
        for (let i = 0; i < menu.count; i++) {
            const item = menu.itemAt(i);
            if (!item || !item.visible)
                continue;
            const extraPad = item.textPadding !== undefined ? Math.max(0, maxTextPad - item.textPadding) : 0;
            // MenuItemIconLabel leaves only `spacing` between label and shortcut; add breathing room.
            const shortcutGap = (item.action && item.action.shortcut) ? 16 : 0;
            maxItem = Math.max(maxItem, item.implicitWidth + extraPad + shortcutGap);
        }
        if (maxItem <= 0)
            return;
        const needed = Math.ceil(maxItem) + menu.leftPadding + menu.rightPadding;
        const limit = window.width > 0 ? Math.max(menu.implicitWidth, window.width - 16) : needed;
        menu.width = Math.min(Math.max(needed, menu.implicitWidth), limit);
    }

    readonly property bool isFluentWinUI3: WindowHub.styleName() === "FluentWinUI3"

    // Qt's Windows 11 style (FluentWinUI3) draws menus and drop-down lists over an image with a
    // noise texture, its stand-in for acrylic, which looks grainy: give them a plain panel there.
    // Other styles keep their own background.
    function usePlainPopupBackground(popup) {
        if (!isFluentWinUI3 || !popup)
            return;
        popup.leftInset = 0;
        popup.topInset = 0;
        popup.rightInset = 0;
        popup.bottomInset = 0;
        const previous = popup.background;
        // Owned by the popup so it is destroyed with it.
        popup.background = plainPopupBackground.createObject(popup);
        // Qt Quick Controls does not destroy a replaced background; free the old StyleImage tree.
        if (previous)
            previous.destroy();
    }
    Component {
        id: plainPopupBackground
        Rectangle {
            readonly property bool highContrast:
                Application.styleHints.accessibility.contrastPreference === Qt.HighContrast
            implicitWidth: 200
            implicitHeight: 30
            radius: 8
            // The colors of Windows 11's own menus, respecting High Contrast mode.
            color: highContrast ? palette.window
                                : (Application.styleHints.colorScheme === Qt.Dark ? "#2c2c2c" : "#f9f9f9")
            border.color: highContrast ? palette.text
                                       : (Application.styleHints.colorScheme === Qt.Dark ? "#474747" : "#d4d4d4")
            border.width: highContrast ? 2 : 1
        }
    }

    function tooltipWithShortcut(text, id) {
        const keys = displayShortcut(shortcutFor(id));
        return keys ? text + " (" + keys + ")" : text;
    }

    readonly property string defaultDropDownShortcut: Qt.platform.os === "windows" ? "Ctrl+Shift+F12" : "F12"

    // The first terminal loads shortcuts, themes and profiles (the helpers need a session).
    function initialize(session) {
        if (initialized)
            return;
        initialized = true;
        loadShortcuts(session);
        loadUserThemes();
        loadProfiles();
    }

    // Windows: a profile for each WSL distribution, like Windows Terminal does, once each. It runs
    // a moment after the first window opens (asking wsl.exe takes a little while).
    Timer {
        interval: 1500
        running: Qt.platform.os === "windows" && window.primary && window.initialized && !window.elevatedLaunch
        onTriggered: window.addWslProfiles()
    }
    function addWslProfiles() {
        const shells = parseJson(helperSession.availableShells(), []).filter(s => s.wsl);
        const added = parseJson(settings.wslProfilesAdded, []);
        const fresh = shells.filter(s => !added.includes(s.wsl));
        if (fresh.length === 0)
            return;
        // From the files: another window may have just added them.
        loadProfiles();
        const base = profileById(defaultProfileId);
        // (Leave out distributions that already have a profile, e.g. made by hand.)
        const opens = (p, distro) => {
            const words = String(p.command || "").trim().split(/\s+/);
            const at = words.findIndex(w => w === "-d" || w === "--distribution");
            return /^wsl(\.exe)?$/i.test(words[0]) && at > 0 && words[at + 1] === distro;
        };
        const wanted = fresh.filter(s => !profiles.some(p => opens(p, s.wsl)));
        if (wanted.length > 0) {
            const created = wanted.map((s, i) => Object.assign({}, base, { id: "new-wsl-" + i, name: s.name, command: s.command }));
            if (saveProfiles(profiles.concat(created)) === null)
                return;
            console.info("Added profiles for WSL:", wanted.map(s => s.wsl).join(", "));
        }
        settings.wslProfilesAdded = JSON.stringify(added.concat(fresh.map(s => s.wsl)));
        WindowHub.announceSettingsChanged(window);
    }

    // Cache of validated local background image paths ({ rawPath -> validateBackgroundImage() }).
    property var validatedBgImages: ({})

    function resolveBackgroundImage(path, forceRefresh) {
        const key = String(path || "").trim();
        if (key === "")
            return { valid: false, url: "", path: "", error: "", width: 0, height: 0 };
        if (!forceRefresh && validatedBgImages[key])
            return validatedBgImages[key];
        const result = WindowHub.validateBackgroundImage(key);
        validatedBgImages[key] = result;
        return result;
    }

    // Enable compositor blur behind this window only while at least one pane in the active tab
    // requests blur AND has transparency (< 100% opacity), saving GPU work on opaque tabs.
    function syncWindowBlur() {
        if (!visible)
            return;
        let wantBlur = false;
        const page = currentPage;
        if (page) {
            for (const pane of page.panes()) {
                if (pane.bgBlur && pane.bgOpacity < 1.0) {
                    wantBlur = true;
                    break;
                }
            }
        }
        WindowHub.setWindowBlur(window, wantBlur);
    }

    function applyPaneBackground(pane, opacityPercent, blur, imagePath, imageOpacityPercent, imageFill, themeBg) {
        if (!pane || !pane.view)
            return;
        const opacity = Math.max(0.1, Math.min(1.0, Number(opacityPercent) / 100));
        const imgOpacity = Math.max(0.05, Math.min(1.0, Number(imageOpacityPercent) / 100));
        const info = resolveBackgroundImage(imagePath, false);
        pane.bgOpacity = opacity;
        pane.bgBlur = !!blur;
        pane.bgColor = themeBg || pane.bgColor || "#0d0c0e";
        pane.bgImageUrl = info.valid ? info.url : "";
        pane.bgImageWidth = info.valid ? (info.width || 0) : 0;
        pane.bgImageHeight = info.valid ? (info.height || 0) : 0;
        pane.bgImageOpacity = imgOpacity;
        pane.bgImageFill = imageFill || "cover";
        if (pane.bgImageUrl !== "") {
            // The custom image and theme backdrop sit behind TerminalView, so default cells clear
            // to transparent while text and colored ANSI cells remain solid and crisp.
            pane.view.session.setBackgroundOpacity(0);
            pane.view.alphaBlending = true;
        } else {
            pane.view.session.setBackgroundOpacity(opacity);
            pane.view.alphaBlending = opacity < 1.0;
        }
    }

    // Apply the settings to a terminal: its profile's, plus the application-wide ones.
    function applySettingsTo(view, profile, pane) {
        initialize(view.session);
        view.session.applySettings(profile.fontFamily, profile.fontSize, settings.swapMouseButtons,
                                   profile.unlimitedHistory ? -1 : profile.historyLines);
        const colors = themeColorsFor(profile.theme);
        view.session.setThemeColors(colors);
        if (pane) {
            applyPaneBackground(pane, profile.backgroundOpacity, profile.backgroundBlur,
                                profile.backgroundImage, profile.backgroundImageOpacity,
                                profile.backgroundImageFill, colors.length > 0 ? colors[0] : "#0d0c0e");
            syncWindowBlur();
        } else {
            view.session.setBackgroundOpacity(profile.backgroundOpacity / 100);
            view.alphaBlending = profile.backgroundOpacity < 100;
        }
        view.session.setShortcuts(shortcutBindings(shortcutMap));
        view.session.setCursorStyle(profile.cursorShape, profile.cursorBlink);
        view.session.setWordSeparators(settings.wordSeparators !== ""
                                       ? settings.wordSeparators : view.session.defaultWordSeparators());
        view.session.setTextLayout(profile.lineSpacing, profile.padding, profile.boldIsBright);
        view.session.setLigatures(profile.ligatures);
        view.session.setBehavior(settings.copyOnSelect, profile.wheelLines, profile.scrollOnOutput,
                                 settings.warnMultilinePaste);
        view.hidePointerWhileTyping = settings.hidePointerWhileTyping;
    }

    // A local file path from a file:// URL. On Windows: file:///C:/My%20Files -> C:\My Files,
    // and file://server/share -> \\server\share.
    function urlToPath(url) {
        const raw = url.toString().replace(/^file:\/\//, "");
        let path = raw;
        try {
            path = decodeURIComponent(raw);
        } catch (e) {
            path = raw;
        }
        if (Qt.platform.os !== "windows")
            return path;
        if (/^\/[A-Za-z]:/.test(path))
            return path.slice(1).replace(/\//g, "\\");
        if (!path.startsWith("/") && path.includes("/"))
            return "\\\\" + path.replace(/\//g, "\\");
        return path;
    }

    // Folder for the first tab (and new tabs when they don't follow the current tab).
    function startDirectory(profile) {
        if (profile.startDirectory === "home")
            return urlToPath(StandardPaths.writableLocation(StandardPaths.HomeLocation));
        if (profile.startDirectory === "custom")
            return profile.customDirectory;
        return ""; // the folder Tenebraetermy was started from
    }

    // Starting folder for a new pane: keep `directory` (inherited from the current tab or a
    // restored session) when it is usable by `command`, otherwise fall back to the profile's
    // configured starting folder. On Windows, a Linux path from a WSL tab (e.g. /home/me or /)
    // only applies to WSL profiles — not PowerShell or other native Windows shells.
    function startupDirectory(directory, command, profile) {
        const dir = String(directory || "").trim();
        if (dir !== "") {
            const posixOnWindows = Qt.platform.os === "windows"
                && dir.startsWith("/") && !dir.startsWith("//");
            const targetIsWsl = posixOnWindows && helperSession
                && helperSession.isWslProfile(command || "");
            if (!posixOnWindows || targetIsWsl)
                return dir;
        }
        return startDirectory(profile);
    }

    // Names of programs running in any tab (other than the shells themselves).
    // Every pane of every tab (or of one tab).
    function allPanes() {
        let found = [];
        for (let i = 0; i < views.count; ++i)
            found = found.concat(views.itemAt(i).panes());
        return found;
    }

    function runningPrograms(panes) {
        const names = [];
        for (const pane of panes || allPanes()) {
            const name = pane.view.session.runningProgram();
            if (name !== "" && !names.includes(name))
                names.push(name);
        }
        return names;
    }

    function tabIndexByUid(uid) {
        for (let i = 0; i < tabs.count; ++i)
            if (tabs.get(i).uid === uid)
                return i;
        return -1;
    }

    function pageForUid(uid) {
        for (let i = 0; i < views.count; ++i)
            if (views.itemAt(i).uid === uid)
                return views.itemAt(i);
        return null;
    }

    // Close a tab on the user's request, asking first if a program is still running in it.
    function requestCloseTab(uid) {
        const page = pageForUid(uid);
        const running = page && settings.confirmClose ? runningPrograms(page.panes()) : [];
        if (running.length === 0) {
            closeTab(uid);
            return;
        }
        confirmDialog.ask("Close Tab?",
                          "Still running in this tab: " + running.join(", ") + ". Close it anyway?",
                          "Close Tab", "tab-close", () => closeTab(uid), null);
    }

    // --- Panes ---------------------------------------------------------------------------------

    // `session`: a running terminal session moved from another window (see moveTabToNewWindow),
    // which the pane shows instead of starting a new shell.
    // `command`: run this instead of the profile's command (e.g. ssh, see SshPanel).
    // `sshInfo`: metadata for SSH panel connections so failures show a popup before closing.
    function createPane(page, directory, isRoot, profileId, session, command, sshInfo) {
        // Parented to the tab page (also as QObject parent), so the pane lives as long as the tab
        // even while it moves between split views.
        const properties = { tabPage: page, directory: directory, profileId: profileId || "",
                             movedSession: session || null, startCommand: command || "",
                             sshInfo: sshInfo || null };
        if (isRoot)
            properties["anchors.fill"] = page;
        return paneComponent.createObject(page, properties);
    }

    function indexInSplit(split, item) {
        for (let i = 0; i < split.count; ++i)
            if (split.itemAt(i) === item)
                return i;
        return -1;
    }

    // A SplitView sizes each item from its preferred size (only the last item fills what's left),
    // so every item placed in a split needs one.

    // Give every item of a split view the same share of `total` (default: the split's own size).
    function equalizeSplit(split, total) {
        const horizontal = split.orientation === Qt.Horizontal;
        const size = total !== undefined ? total : (horizontal ? split.width : split.height);
        const share = size / Math.max(1, split.count);
        for (let i = 0; i < split.count; ++i) {
            if (horizontal)
                split.itemAt(i).SplitView.preferredWidth = share;
            else
                split.itemAt(i).SplitView.preferredHeight = share;
        }
    }

    // Give `item` (already in the split `owner`) a size that was measured from what it replaces.
    // Attached SplitView properties only work on items that are already in the split.
    function takeOverSize(item, size, owner) {
        if (owner.orientation === Qt.Horizontal)
            item.SplitView.preferredWidth = size.width;
        else
            item.SplitView.preferredHeight = size.height;
    }

    // Split a pane: Qt.Horizontal puts the new pane on the right, Qt.Vertical below.
    // --- Zoom pane: one pane of a split fills the tab for a while (toggle back) ---------------

    function toggleZoom(pane) {
        if (!pane || !pane.tabPage)
            return;
        const page = pane.tabPage;
        if (page.zoomedPane)
            unzoom(page);
        else if (page.paneCount > 1) {
            page.zoomedPane = pane;
            applyZoom(page);
        }
        if (pane.view)
            pane.view.forceActiveFocus();
    }

    function unzoom(page) {
        if (!page.zoomedPane)
            return;
        page.zoomedPane = null;
        applyZoom(page);
    }

    // Hide every pane but the zoomed one, and the splits holding only hidden panes (split views
    // leave hidden items out); with no zoomed pane, show everything again at its old size.
    function applyZoom(page) {
        const zoomed = page.zoomedPane;
        const items = [];
        const collect = item => {
            if (!item)
                return;
            items.push(item);
            if (!item.isTerminalPane)
                for (let i = 0; i < item.count; ++i)
                    collect(item.itemAt(i));
        };
        collect(page.root);
        if (zoomed) {
            // Remember every size, to put back when leaving zoom.
            page.zoomSizes = items.map(item => ({ item: item, width: item.width, height: item.height }));
        } else {
            // Put the sizes back right away (the split views only lay out later), so code running
            // next, e.g. splitting a pane right after leaving zoom, sees the real sizes.
            for (const saved of page.zoomSizes) {
                if (items.includes(saved.item)) {
                    saved.item.width = saved.width;
                    saved.item.height = saved.height;
                }
            }
            page.zoomSizes = [];
        }
        const show = item => {
            if (!item)
                return false;
            // Return what was set: `visible` reads false while a parent split is still hidden.
            if (item.isTerminalPane) {
                const shown = !zoomed || item === zoomed;
                item.visible = shown;
                return shown;
            }
            let any = false;
            for (let i = 0; i < item.count; ++i)
                any = show(item.itemAt(i)) || any;
            item.visible = any;
            return any;
        };
        show(page.root);
        if (page.index >= 0 && page.index < tabs.count)
            tabs.setProperty(page.index, "zoomed", zoomed !== null);
    }

    // `directory` and `profileId` are for restoring a session; by default the new pane follows
    // the split one. Returns the new pane.
    function splitPane(pane, orientation, directory, profileId, session, command, sshInfo) {
        if (!pane || !pane.tabPage)
            return null;
        const page = pane.tabPage;
        unzoom(page);
        if (directory === undefined)
            directory = settings.newTabsInCurrentDirectory ? pane.view.session.currentDirectory() : "";
        const targetProfileId = profileId || pane.profileId;
        const targetProfile = profileById(targetProfileId);
        // Windows: a non-elevated window cannot host an elevated ConPTY process directly, so
        // launch the profile in an elevated Tenebraetermy window via UAC.
        if (!session && Qt.platform.os === "windows" && targetProfile.runAsAdmin && !isElevated) {
            const targetCmd = command || targetProfile.command;
            const dir = startupDirectory(directory, targetCmd, targetProfile);
            WindowHub.launchElevated(targetProfile.id, dir, command || "", window);
            return null;
        }
        const newPane = createPane(page, directory, false, targetProfileId, session, command, sshInfo);
        const owner = pane.ownerSplit;
        if (owner && owner.orientation === orientation) {
            // Same direction as the surrounding split: just add a neighbor.
            owner.insertItem(indexInSplit(owner, pane) + 1, newPane);
            newPane.ownerSplit = owner;
            equalizeSplit(owner);
        } else {
            // Replace the pane with a split holding it and the new pane. The split takes over the
            // pane's space, and the two halves are sized from that (the live sizes are still
            // settling at this point).
            const area = orientation === Qt.Horizontal ? pane.width : pane.height;
            const split = splitComponent.createObject(page, { orientation: orientation });
            if (owner) {
                const paneSize = { width: pane.width, height: pane.height };
                const index = indexInSplit(owner, pane);
                owner.takeItem(index);
                owner.insertItem(index, split);
                takeOverSize(split, paneSize, owner);
                split.ownerSplit = owner;
            } else {
                pane.anchors.fill = undefined;
                split.anchors.fill = page;
                page.root = split;
            }
            split.addItem(pane);
            split.addItem(newPane);
            pane.ownerSplit = split;
            newPane.ownerSplit = split;
            equalizeSplit(split, area);
        }
        page.paneCount = page.panes().length;
        Qt.callLater(() => { if (newPane && newPane.view) newPane.view.forceActiveFocus(); });
        return newPane;
    }

    // Close a pane on the user's request, asking first if a program is still running in it.
    function requestClosePane(pane) {
        if (!pane || !pane.tabPage || !pane.view)
            return;
        const program = settings.confirmClose ? pane.view.session.runningProgram() : "";
        if (program === "") {
            closePane(pane);
            return;
        }
        confirmDialog.ask("Close Pane?",
                          "“" + program + "” is still running in this pane. Close it anyway?",
                          "Close Pane", "view-close", () => closePane(pane), null);
    }

    function closePane(pane) {
        if (!pane || !pane.tabPage)
            return;
        const page = pane.tabPage;
        unzoom(page);
        const owner = pane.ownerSplit;
        if (!owner) {
            // The tab's only pane: close the tab.
            closeTab(page.uid);
            return;
        }
        const wasActive = page.activePane === pane;
        const ownerArea = owner.orientation === Qt.Horizontal ? owner.width : owner.height;
        owner.takeItem(indexInSplit(owner, pane));
        pane.destroy();
        if (owner.count > 1) {
            // The remaining neighbors share the freed space.
            equalizeSplit(owner, ownerArea);
        } else {
            // A split with one item left is replaced by that item, which takes over its space.
            const remaining = owner.takeItem(0);
            const outer = owner.ownerSplit;
            if (outer) {
                const ownerSize = { width: owner.width, height: owner.height };
                const index = indexInSplit(outer, owner);
                outer.takeItem(index);
                outer.insertItem(index, remaining);
                takeOverSize(remaining, ownerSize, outer);
                remaining.ownerSplit = outer;
            } else {
                remaining.parent = page;
                remaining.anchors.fill = page;
                remaining.ownerSplit = null;
                page.root = remaining;
            }
            owner.destroy();
        }
        const left = page.panes().filter(p => p !== pane);
        page.paneCount = left.length;
        if (wasActive && left.length > 0) {
            page.activePane = left[0];
            if (page === window.currentPage)
                Qt.callLater(() => { if (page && page === window.currentPage && page.activePane && page.activePane.view) page.activePane.view.forceActiveFocus(); });
        }
    }

    // Move the focus to the nearest pane in a direction (dx, dy: -1, 0 or 1).
    function focusPane(pane, dx, dy) {
        if (!pane || !pane.tabPage)
            return;
        const page = pane.tabPage;
        // Moving to another pane leaves zoom (as in tmux).
        unzoom(page);
        const rectOf = item => {
            const p = item.mapToItem(page, 0, 0);
            return { x: p.x, y: p.y, w: item.width, h: item.height };
        };
        const r = rectOf(pane);
        let best = null;
        let bestDistance = Infinity;
        for (const other of page.panes()) {
            if (other === pane)
                continue;
            const o = rectOf(other);
            // Only panes lying entirely on that side.
            if ((dx > 0 && o.x < r.x + r.w - 1) || (dx < 0 && o.x + o.w > r.x + 1)
                    || (dy > 0 && o.y < r.y + r.h - 1) || (dy < 0 && o.y + o.h > r.y + 1))
                continue;
            const distance = Math.abs(o.x + o.w / 2 - (r.x + r.w / 2)) + Math.abs(o.y + o.h / 2 - (r.y + r.h / 2));
            if (distance < bestDistance) {
                best = other;
                bestDistance = distance;
            }
        }
        if (best)
            best.view.forceActiveFocus();
    }

    // Shortcuts for interface actions, coming from a pane's session (ids in src/shortcuts.rs).
    function runAction(action, pane) {
        if (!pane || !pane.tabPage)
            return;
        switch (action) {
        case "new-tab": newTab(); break;
        case "new-window": openNewWindow(); break;
        case "ssh-panel": sshPanel.toggle(); break;
        case "close-tab": Qt.callLater(requestCloseTab, pane.tabPage.uid); break;
        case "next-tab": cycleTab(1); break;
        case "previous-tab": cycleTab(-1); break;
        case "move-tab-left": moveTab(tabBar.currentIndex, tabBar.currentIndex - 1); break;
        case "move-tab-right": moveTab(tabBar.currentIndex, tabBar.currentIndex + 1); break;
        // Later: the key press is still being handled by the session that moves.
        case "move-tab-to-new-window": Qt.callLater(moveTabToNewWindow, pane.tabPage.uid); break;
        case "rename-tab": renameTab(pane.tabPage.uid); break;
        case "find": pane.openSearch(); break;
        case "clear-scrollback": pane.view.session.clearScrollback(); break;
        case "save-output": saveOutputDialog.saveFor(pane); break;
        case "split-left-right": splitPane(pane, Qt.Horizontal); break;
        case "split-top-bottom": splitPane(pane, Qt.Vertical); break;
        case "close-pane": Qt.callLater(requestClosePane, pane); break;
        case "zoom-pane": toggleZoom(pane); break;
        case "focus-pane-left": focusPane(pane, -1, 0); break;
        case "focus-pane-right": focusPane(pane, 1, 0); break;
        case "focus-pane-up": focusPane(pane, 0, -1); break;
        case "focus-pane-down": focusPane(pane, 0, 1); break;
        }
    }

    // The terminal bell: sound, flash, and attention for tabs or windows in the background.
    property real lastBell: 0
    function ringBell(pane) {
        if (!pane || !pane.tabPage || !pane.view)
            return;
        const page = pane.tabPage;
        const now = Date.now();
        if (now - lastBell < 150)
            return; // programs can ring many times in a row
        lastBell = now;
        const profile = profileById(pane.profileId);
        const mode = profile.bellMode;
        if (mode === "sound" || mode === "both")
            pane.view.session.beep();
        if (mode === "visual" || mode === "both")
            pane.flash();
        if (profile.bellAttention && mode !== "off") {
            if (page !== currentPage && page.index >= 0 && page.index < tabs.count)
                tabs.setProperty(page.index, "bell", true);
            if (!window.active)
                window.alert(0);
        }
    }

    // "Open with a size of N columns x M rows": applied once the first tab knows its cell size.
    property bool fixedSizePending: false
    function applyFixedSize(pane) {
        if (!fixedSizePending)
            return;
        const grid = pane.view.session.gridPixelSize(settings.initialColumns, settings.initialRows);
        if (grid.width <= 0)
            return;
        fixedSizePending = false;
        // Everything around the terminal (tab bar, scroll bar...) keeps its size.
        width = Math.ceil(grid.width + width - pane.view.width);
        height = Math.ceil(grid.height + height - pane.view.height);
    }

    // Another window saved new settings (see the Settings dialog's apply()): read them again.
    Connections {
        target: WindowHub
        function onSettingsChanged(source) {
            if (source !== window)
                window.reloadSettings(source.appSettings);
        }
        function onSshHostsChanged(source) {
            if (source !== window && sshPanel.open)
                sshPanel.load();
        }
    }

    // The settings object, for the other windows (see reloadSettings).
    readonly property Settings appSettings: settings

    // Take the settings another window saved (from its Settings object: they reach the settings
    // file only a moment later), and the profiles, themes and shortcuts.
    function reloadSettings(from) {
        const perWindow = ["objectName", "category", "location",
                           "windowWidth", "windowHeight", "windowMaximized", "sshPanelWidth"];
        for (const key of Object.keys(settings)) {
            const value = from[key];
            if (!perWindow.includes(key)
                    && ["boolean", "number", "string"].includes(typeof value) && settings[key] !== value)
                settings[key] = value;
        }
        loadShortcuts(helperSession);
        loadUserThemes();
        loadProfiles();
        if (sshPanel.open)
            sshPanel.load();
        for (const pane of allPanes())
            if (!profiles.some(p => p.id === pane.profileId))
                pane.profileId = defaultProfileId;
        applySettingsToAll();
        updateTabTitles();
    }

    function applySettingsToAll() {
        for (const pane of allPanes())
            applySettingsTo(pane.view, profileById(pane.profileId), pane);
        syncWindowBlur();
    }

    // --- Profiles ------------------------------------------------------------------------------
    // A profile is a named set of terminal settings, { id, name, <the keys of profileDefaults> },
    // stored one per file (see src/profiles.rs). Every terminal (pane) uses one; new tabs use the
    // default profile, and split panes the profile of the pane they split.

    readonly property var profileDefaults: ({
        fontFamily: "", fontSize: 10, lineSpacing: 0, padding: 4, boldIsBright: true, ligatures: false,
        theme: "tenebrae", backgroundOpacity: 100, backgroundBlur: false,
        backgroundImage: "", backgroundImageOpacity: 35, backgroundImageFill: "cover",
        cursorShape: 0, cursorBlink: true,
        historyLines: 10000, unlimitedHistory: false, scrollOnOutput: false, wheelLines: 3,
        command: "", runAsAdmin: false, startDirectory: "launch", customDirectory: "",
        bellMode: "sound", bellAttention: true
    })

    // All profiles, sorted by name.
    property var profiles: []
    readonly property string defaultProfileId:
        (profiles.find(p => p.id === settings.defaultProfile) || profiles[0] || { id: "" }).id

    // A profile with every setting present (files may leave some out).
    function completeProfile(profile) {
        const complete = Object.assign({}, profileDefaults, profile);
        complete.name = String(complete.name || "Profile");
        return complete;
    }

    function profileById(id) {
        return profiles.find(p => p.id === id) || profiles.find(p => p.id === defaultProfileId)
               || profiles[0] || completeProfile({ id: "", name: "Default" });
    }

    function sortedProfiles(list) {
        return list.slice().sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
    }

    function loadProfiles() {
        profiles = sortedProfiles(parseJson(helperSession.loadProfiles(), []).map(completeProfile));
        if (profiles.length === 0)
            migrateProfile();
    }

    // First start with profiles: the terminal settings so far become the "Default" profile.
    function migrateProfile() {
        const legacy = { name: "Default" };
        for (const key of Object.keys(profileDefaults))
            legacy[key] = settings[key];
        const ids = saveProfiles([Object.assign({ id: "new" }, legacy)]);
        settings.defaultProfile = ids ? ids["new"] : "";
    }

    // Write the profiles to their files. Returns { oldId: newId } (file names follow the names),
    // or null if saving failed (the profiles are then kept for this session only).
    function saveProfiles(list) {
        const reply = parseJson(helperSession.saveProfiles(JSON.stringify(list)), {});
        if (!Array.isArray(reply.profiles)) {
            console.warn("Saving profiles failed:", reply.error);
            profiles = sortedProfiles(list.map(completeProfile));
            return null;
        }
        const ids = {};
        list.forEach((p, i) => ids[p.id] = reply.profiles[i].id);
        profiles = sortedProfiles(reply.profiles.map(completeProfile));
        return ids;
    }

    // --- Themes --------------------------------------------------------------------------------
    // A theme is { id, name, colors, builtin }. Built-in themes come from src/colors.rs and can't
    // be changed (copy one to make your own); user-made themes are stored one per file.

    property var builtinThemeCache: []

    function builtinThemes() {
        if (builtinThemeCache.length === 0 && helperSession) {
            builtinThemeCache = helperSession.themes().map(entry => {
                const [id, name] = entry.split("\t");
                return { id: id, name: name, colors: helperSession.themeColors(id) };
            });
        }
        return builtinThemeCache;
    }

    function parseJson(text, fallback) {
        try {
            const value = JSON.parse(text);
            return value === null || value === undefined ? fallback : value;
        } catch (e) {
            return fallback;
        }
    }

    // User-made themes from their files: [{ id (= file name), name, colors }].
    property var userThemes: []
    // Cached read-only list of built-in + user themes (avoids cloning color arrays per pane).
    property var allThemesCache: []

    function rebuildThemesCache() {
        allThemesCache = builtinThemes().concat(userThemes);
    }

    function loadUserThemes() {
        userThemes = parseJson(helperSession.loadUserThemes(), []);
        migrateCustomThemes();
        migrateThemeOverrides();
        rebuildThemesCache();
    }

    // Write the user's themes to their files. Returns { oldId: newId } (file names follow theme
    // names), or null if saving failed (the themes are then kept for this session only).
    function saveUserThemes(themes) {
        const reply = parseJson(helperSession.saveUserThemes(JSON.stringify(themes)), {});
        if (!Array.isArray(reply.themes)) {
            console.warn("Saving themes failed:", reply.error);
            userThemes = themes;
            rebuildThemesCache();
            return null;
        }
        const ids = {};
        themes.forEach((t, i) => ids[t.id] = reply.themes[i].id);
        userThemes = reply.themes;
        rebuildThemesCache();
        return ids;
    }

    // Older versions kept user themes in the settings file: move them into theme files.
    function migrateCustomThemes() {
        const legacy = parseJson(settings.customThemes, [])
            .filter(t => t && typeof t.id === "string" && Array.isArray(t.colors))
            .map(t => ({ id: t.id, name: String(t.name || "Untitled"), colors: t.colors }));
        if (legacy.length === 0)
            return;
        // Existing theme files are part of the list, so saving keeps them.
        const ids = saveUserThemes(userThemes.concat(legacy));
        if (!ids)
            return; // keep the old setting and try again next time
        if (ids[settings.theme])
            settings.theme = ids[settings.theme];
        settings.customThemes = "[]";
    }

    // Older versions let built-in themes be edited, keeping the edits in the settings: turn each
    // edited built-in theme into a user theme ("Ember (edited)"), so no work is lost.
    function migrateThemeOverrides() {
        const overrides = parseJson(settings.themeOverrides, {});
        const edited = builtinThemes().filter(t => Array.isArray(overrides[t.id])
                                               && JSON.stringify(overrides[t.id]) !== JSON.stringify(t.colors));
        if (edited.length === 0) {
            settings.themeOverrides = "{}";
            return;
        }
        const names = userThemes.map(t => t.name);
        const added = edited.map(t => {
            let name = t.name + " (edited)", n = 2;
            while (names.includes(name))
                name = t.name + " (edited " + n++ + ")";
            names.push(name);
            return { id: "edited-" + t.id, name: name, colors: overrides[t.id].slice(), from: t.id };
        });
        const ids = saveUserThemes(userThemes.concat(added.map(t => ({ id: t.id, name: t.name,
                                                                          colors: t.colors }))));
        if (!ids)
            return; // keep the old setting and try again next time
        // Whoever used an edited built-in theme keeps seeing the same colors.
        const current = added.find(t => t.from === settings.theme);
        if (current)
            settings.theme = ids[current.id];
        settings.themeOverrides = "{}";
    }

    // All themes: built-in ones, then user-made ones.
    function savedThemes() {
        const builtins = builtinThemes().map(t => ({ id: t.id, name: t.name, builtin: true,
                                                     colors: t.colors.slice() }));
        const custom = userThemes.map(t => ({ id: t.id, name: t.name, builtin: false,
                                              colors: t.colors.slice() }));
        return builtins.concat(custom);
    }

    function themeColorsFor(id, themes) {
        if (!themes && allThemesCache.length === 0)
            rebuildThemesCache();
        const list = themes || allThemesCache;
        const theme = list.find(t => t.id === id) || list[0];
        return theme ? theme.colors : [];
    }

    // Live preview of theme colors on every pane, without saving them.
    function previewThemeColors(colors, profileId) {
        for (const pane of allPanes()) {
            if (!profileId || pane.profileId === profileId) {
                pane.view.session.setThemeColors(colors);
                if (colors.length > 0)
                    pane.bgColor = colors[0];
            }
        }
    }

    // Live preview of background opacity, blur, and custom image on matching panes, without saving.
    function previewBackground(opacityPercent, blur, imagePath, imageOpacityPercent, imageFill, profileId) {
        for (const pane of allPanes()) {
            if (!profileId || pane.profileId === profileId) {
                applyPaneBackground(pane, opacityPercent, blur, imagePath, imageOpacityPercent,
                                    imageFill, pane.bgColor);
            }
        }
        syncWindowBlur();
    }

    // --- Tab titles -----------------------------------------------------------------------------
    // A tab's title comes from a template: the tab's own (after Rename Tab) or the format in
    // Settings. Placeholders:
    //   %t  title set by the shell or program     %p  program running (e.g. "vim", or the shell)
    //   %d  current folder name                   %D  current folder path (~ for home)
    //   %n  tab number                            %%  a literal %
    readonly property string homePath: urlToPath(StandardPaths.writableLocation(StandardPaths.HomeLocation))

    // The folder separator in a path shown: "\" in Windows paths, "/" in others (also those of WSL
    // tabs on Windows, e.g. /home/me).
    function pathSeparator(path) {
        return Qt.platform.os === "windows" && (path.includes("\\") || /^[A-Za-z]:/.test(path)) ? "\\" : "/";
    }

    function normalizePath(path) {
        const s = String(path || "").trim();
        if (s === "" || s === "~" || s === "/")
            return s;
        const sep = pathSeparator(s);
        if (sep === "\\" && /^[A-Za-z]:\\+$/.test(s))
            return s.slice(0, 3);
        let end = s.length;
        while (end > 1 && s[end - 1] === sep)
            --end;
        return s.slice(0, end);
    }

    function shortPath(path, remote) {
        path = normalizePath(path);
        if (path === "")
            return "";
        // Linux home (/home/<user> or /root) -> ~ for WSL tabs on Windows and remote SSH sessions.
        if ((remote || Qt.platform.os === "windows") && path.startsWith("/"))
            return path.replace(/^(\/home\/[^\/]+|\/root)(?=\/|$)/, "~");
        if (homePath === "")
            return path;
        // (Windows paths don't care about case.)
        const same = Qt.platform.os === "windows" ? (a, b) => a.toLowerCase() === b.toLowerCase()
                                                   : (a, b) => a === b;
        if (same(path, homePath))
            return "~";
        const prefix = homePath + pathSeparator(homePath);
        return same(path.slice(0, prefix.length), prefix) ? "~" + path.slice(homePath.length) : path;
    }

    // Extract a working folder from a shell-provided window title (OSC 0/2), used as a fallback
    // for SSH sessions on servers that don't emit OSC 7 (e.g. "user@host: /var/log",
    // "user@host:~/app", "user@win: C:\Users\me").
    function pathFromTitle(title) {
        const s = String(title || "").trim();
        if (s === "")
            return "";
        const at = s.match(/^[^:\s]+@[^:\s]+:\s*(.+)$/);
        const candidate = at ? at[1].trim() : s;
        if (candidate === "~" || candidate.startsWith("~/") || candidate.startsWith("~\\")
            || (candidate.startsWith("/") && !candidate.startsWith("//"))
            || /^[A-Za-z]:[\\\/]/.test(candidate))
            return candidate;
        return "";
    }

    // Common directory names that need their parent folder for context in tab titles (e.g.
    // ~/Projects/rust/git/tenebraetermy/scripts -> tenebraetermy/scripts instead of just scripts,
    // and ~/Projects/tenebraetermy/src/tests -> tenebraetermy/s/tests).
    readonly property var konsoleCommonDirNames: ({
        "src": true, "build": true, "include": true, "lib": true, "lib64": true,
        "bin": true, "sbin": true, "doc": true, "docs": true, "test": true, "tests": true,
        "pkg": true, "cmd": true, "internal": true, "app": true, "apps": true,
        "config": true, "etc": true, "var": true, "log": true, "logs": true,
        "tmp": true, "share": true, "local": true, "usr": true, "opt": true,
        "target": true, "dist": true, "out": true, "scripts": true, "assets": true,
        "public": true, "private": true, "common": true, "core": true,
        "util": true, "utils": true, "components": true, "modules": true,
        "packages": true, "vendor": true, "qml": true, "cpp": true
    })

    function abbreviateSegment(part) {
        if (part === "" || part === "~" || /^[A-Za-z]:$/.test(part))
            return part;
        const chars = Array.from(part);
        return chars.slice(0, part.startsWith(".") ? 2 : 1).join("");
    }

    // Short folder name for `%d`: keeps the current directory name readable, and when it is a
    // generic name (scripts, src, build, tests, ...) includes the meaningful parent folder for
    // context, progressively shortening if a tab is very narrow:
    //   level 0  tenebraetermy/scripts   (or tenebraetermy/s/tests; ~/Projects/tenebraetermy -> tenebraetermy)
    //   level 1  t/scripts               (parent abbreviated when tab is crowded)
    //   level 2  scripts                 (deepest folder name when tab is very narrow)
    function konsoleShortDir(path, level) {
        path = normalizePath(path);
        if (path === "" || path === "~" || path === "/")
            return path;
        const sep = pathSeparator(path);
        if (sep === "\\" && /^[A-Za-z]:\\$/.test(path))
            return path;
        const parts = path.split(sep);
        const last = parts.length - 1;
        if ((level || 0) >= 2)
            return parts[last];
        let anchor = last;
        while (anchor > 0 && parts[anchor - 1] !== "" && konsoleCommonDirNames[parts[anchor].toLowerCase()])
            --anchor;
        if (anchor === last)
            return parts[last];
        const out = [(level || 0) >= 1 ? abbreviateSegment(parts[anchor]) : parts[anchor]];
        for (let i = anchor + 1; i < last; ++i)
            out.push(abbreviateSegment(parts[i]));
        out.push(parts[last]);
        return out.join(sep);
    }

    // A path made shorter, for tabs that are too narrow for the whole title (`%D`):
    //   level 0  ~/Projects/rust/git/tenebraetermy/scripts   (the whole path)
    //   level 1  ~/P/r/g/tenebraetermy/scripts               (ancestors abbreviated; parent + current kept)
    //   level 2  tenebraetermy/scripts                       (short folder with parent context)
    function abbreviatePath(path, level) {
        path = normalizePath(path);
        if (level <= 0 || path === "" || path === "~" || path === "/")
            return path;
        const sep = pathSeparator(path);
        if (sep === "\\" && /^[A-Za-z]:\\$/.test(path))
            return path;
        if (level >= 2)
            return konsoleShortDir(path, 0);
        const parts = path.split(sep);
        const last = parts.length - 1;
        if (parts.length <= 2)
            return path;
        let anchor = last;
        while (anchor > 0 && parts[anchor - 1] !== "" && konsoleCommonDirNames[parts[anchor].toLowerCase()])
            --anchor;
        return parts.map((part, i) => {
            if (i === anchor || i === last || part === "" || part === "~" || /^[A-Za-z]:$/.test(part))
                return part;
            return abbreviateSegment(part);
        }).join(sep);
    }

    function isSshProgram(name) {
        const lower = String(name || "").toLowerCase();
        return lower === "ssh" || lower === "sftp" || lower === "mosh" || lower === "mosh-client";
    }

    // `lookups` (optional) keeps the program and folder between calls for the same tab: asking for
    // them takes a moment (on Windows a list of all processes), and a tab makes three titles.
    function tabTitle(template, pane, number, level, lookups) {
        const session = pane.view.session;
        const known = lookups || {};
        const lookUp = (key, get) => key in known ? known[key] : (known[key] = get());
        const rawProgram = () => lookUp("rawProgram", () => session.processName());
        const programValue = () => lookUp("program", () => {
            if (pane.sshInfo && (pane.sshInfo.name || pane.sshInfo.host))
                return pane.sshInfo.name || pane.sshInfo.host;
            return rawProgram();
        });
        const pathValue = () => lookUp("path", () => {
            const remoteDir = session.remoteDirectory();
            if (remoteDir !== "")
                return shortPath(remoteDir, true);
            const isRemote = !!pane.sshInfo || isSshProgram(rawProgram());
            if (isRemote) {
                const fromTitle = pathFromTitle(session.title);
                return fromTitle !== "" ? shortPath(fromTitle, true) : "";
            }
            const localDir = session.currentDirectory();
            if (localDir !== "")
                return shortPath(localDir, false);
            const fromTitle = pathFromTitle(session.title);
            return fromTitle !== "" ? shortPath(fromTitle, false) : "";
        });
        // Placeholders that had a value; if none had, the title falls back to the shell's.
        let placeholders = 0, filled = 0;
        let hadEmptyDir = false;
        const text = template.replace(/%([tpdDn%])/g, (match, code) => {
            const value = expand(code);
            if (code !== "%") {
                ++placeholders;
                if (value !== "")
                    ++filled;
                else if (code === "d" || code === "D")
                    hadEmptyDir = true;
            }
            return value;
        });
        // Avoid dangling separators like "ssh:" or ": bash" when %d/%D hasn't reported a path yet.
        const cleaned = (hadEmptyDir
            ? text.replace(/(?:\s*[:—–-]\s*)+$/, "").replace(/^(?:\s*[:—–-]\s*)+/, "")
            : text).trim();
        if (cleaned !== "" && (placeholders === 0 || filled > 0))
            return cleaned;
        if (pane.sshInfo && (pane.sshInfo.name || pane.sshInfo.host))
            return pane.sshInfo.name || pane.sshInfo.host;
        return session.title;

        function expand(code) {
            switch (code) {
            case "t": return session.title;
            case "p": return programValue();
            case "n": return String(number);
            case "%": return "%";
            }
            const path = pathValue();
            if (path === "")
                return "";
            if (code === "D")
                return abbreviatePath(path, level || 0);
            return konsoleShortDir(path, level || 0);
        }
    }

    // The program and folder aren't announced by the shell, so titles using them are refreshed
    // every second.
    function titleNeedsPolling() {
        const uses = template => /%[pdD]/.test(template);
        if (uses(settings.tabTitleFormat))
            return true;
        for (let i = 0; i < tabs.count; ++i)
            if (uses(tabs.get(i).customTitle))
                return true;
        return false;
    }

    function updateTabTitles() {
        for (let i = 0; i < views.count; ++i)
            views.itemAt(i).updateTitle();
    }

    // Bumped whenever custom tab titles change so `titlePollingNeeded` stays reactive.
    property int tabTitleEpoch: 0
    readonly property bool titlePollingNeeded: {
        void tabTitleEpoch;
        void tabs.count;
        void settings.tabTitleFormat;
        return titleNeedsPolling();
    }

    Timer {
        interval: 1000
        repeat: true
        running: window.visible && window.visibility !== Window.Minimized && window.titlePollingNeeded
        onTriggered: window.updateTabTitles()
    }
    onVisibleChanged: {
        if (visible) {
            Qt.callLater(syncWindowBlur);
            if (visibility !== Window.Minimized && titlePollingNeeded)
                updateTabTitles();
        }
    }

    function renameTab(uid) {
        if (tabIndexByUid(uid) >= 0)
            renameDialog.ask(uid);
    }

    function setCustomTitle(index, text) {
        if (index < 0 || index >= tabs.count)
            return;
        tabs.setProperty(index, "customTitle", text);
        tabTitleEpoch++;
        const page = views.itemAt(index);
        if (page)
            page.updateTitle();
    }

    // How the first panes of tabs being created start, by tab uid: { session, command, sshInfo } (the tab page takes it).
    property var pendingSessions: ({})

    // A new tab with the given profile (the default one if none is given), in `directory` if given.
    // `session`: a running session for the tab's first pane (see createPane).
    function newTab(profileId, directory, session, command, sshInfo) {
        const resolvedProfileId = profileId || defaultProfileId;
        const profile = profileById(resolvedProfileId);
        // New tabs can start in the current tab's folder.
        if (directory === undefined)
            directory = settings.newTabsInCurrentDirectory && currentView
                        ? currentView.session.currentDirectory() : "";
        // Windows: profiles marked "Run as administrator" launch in an elevated Tenebraetermy
        // window via UAC when opened from a standard window. Inside an elevated window they open
        // directly as a normal tab without another UAC prompt.
        if (!session && Qt.platform.os === "windows" && profile.runAsAdmin && !isElevated) {
            const targetCmd = command || profile.command;
            const dir = startupDirectory(directory, targetCmd, profile);
            if (WindowHub.launchElevated(profile.id, dir, command || "", window)) {
                if (tabs.count === 0) {
                    sessionEnded = true;
                    finishClosing();
                }
                return;
            }
            if (tabs.count > 0)
                return;
        }
        if (session || command || sshInfo)
            pendingSessions[nextUid] = { session: session || null, command: command || "", sshInfo: sshInfo || null };
        tabs.append({ uid: nextUid++, title: "", titleShort: "", titleShortest: "", tooltip: "",
                      customTitle: "", directory: directory, profile: resolvedProfileId,
                      bell: false, zoomed: false, attention: false });
        tabBar.currentIndex = tabs.count - 1;
    }

    function closeTab(uid) {
        for (let i = 0; i < tabs.count; ++i) {
            if (tabs.get(i).uid !== uid)
                continue;
            // Closing the last tab closes the window without emptying the tab bar first: KDE's
            // TabBar style sizes itself from its first tab and errors out when there is none.
            if (tabs.count === 1) {
                saveGeometry();
                sessionEnded = true;
                // The last terminal was closed on purpose: start fresh next time, or with the
                // other windows' tabs. Elevated admin launches leave the normal session alone.
                if (!elevatedLaunch && !isElevated) {
                    if (otherWindows().length === 0)
                        settings.setValue("lastSession", "");
                    else
                        saveSession();
                }
                finishClosing();
            }
            else {
                const prevCurrent = tabBar.currentIndex;
                const nextIndex = Math.min(i === prevCurrent ? i : (i < prevCurrent ? prevCurrent - 1 : prevCurrent),
                                           tabs.count - 2);
                tabs.remove(i);
                tabBar.currentIndex = Math.max(0, nextIndex);
                tabBar.syncChecked();
            }
            return;
        }
    }

    // Window size memory. Only normal (not maximized) sizes are stored as the size, so leaving the
    // maximized state goes back to the size the user actually chose.
    property bool trackGeometry: false

    function saveGeometry() {
        if (!trackGeometry)
            return;
        if (visibility === Window.Maximized) {
            settings.windowMaximized = true;
        } else if (visibility === Window.Windowed) {
            settings.windowMaximized = false;
            settings.windowWidth = width;
            settings.windowHeight = height;
        }
    }

    // Save shortly after resizing stops (maximizing changes size and state in separate steps).
    Timer {
        id: geometrySaver
        interval: 400
        onTriggered: window.saveGeometry()
    }
    onWidthChanged: if (trackGeometry) geometrySaver.restart()
    onHeightChanged: if (trackGeometry) geometrySaver.restart()
    onVisibilityChanged: {
        if (trackGeometry) geometrySaver.restart();
        if (visible && visibility !== Window.Minimized && titlePollingNeeded) updateTabTitles();
    }
    // Closing the window asks first if programs are still running.
    property bool closeConfirmed: false
    onClosing: close => {
        if (settings.confirmClose && !closeConfirmed) {
            const running = runningPrograms();
            if (running.length > 0) {
                close.accepted = false;
                confirmDialog.ask(otherWindows().length > 0 ? "Close Window?" : "Close Tenebraetermy?",
                                  "Still running: " + running.join(", ") + ". Close all tabs anyway?",
                                  "Close Window", "window-close",
                                  () => { window.closeConfirmed = true; window.close(); }, null);
                return;
            }
        }
        saveGeometry();
        // Closing one of several windows leaves its tabs out of the next session (the others
        // are still open); the last window saves itself.
        if (otherWindows().length > 0)
            sessionEnded = true;
        saveSession();
        finishClosing();
    }

    // The other open windows.
    function otherWindows() {
        return WindowHub.windows().filter(w => w !== window);
    }

    property bool finished: false

    function discardTreeSessions(node) {
        if (!node)
            return;
        if (node.session) {
            WindowHub.discardParked(node.session);
            node.session = null;
        }
        if (Array.isArray(node.children)) {
            for (const child of node.children)
                discardTreeSessions(child);
        }
    }

    // Close the window for good (WindowHub deletes it, and quits after the last one).
    function finishClosing() {
        if (finished)
            return;
        finished = true;
        for (const uid in pendingSessions) {
            if (pendingSessions[uid] && pendingSessions[uid].session)
                WindowHub.discardParked(pendingSessions[uid].session);
        }
        pendingSessions = {};
        for (const layout of pendingLayouts)
            discardTreeSessions(layout.tree);
        pendingLayouts = [];
        hide();
        settings.sync();
        Qt.callLater(() => WindowHub.closeWindow(window));
    }

    // --- Restore session: the tabs, their split panes (sizes, folders, profiles) and custom
    // titles are saved when the window closes (and every 30 s, in case of a crash), and reopened
    // on the next start. Each pane starts a new shell in its folder; programs aren't restored.

    // A tab's layout as plain data: { directory, profile } for a pane, or { orientation,
    // children: [{ size (fraction), ...node }] } for a split.
    // With `release`, every pane also hands over its running session (`session`, kept alive by
    // WindowHub) and is left with an idle one: for moving the tab to another window.
    function paneTree(item, page, release) {
        if (item.isTerminalPane) {
            const node = { directory: item.view.session.currentDirectory(), profile: item.profileId };
            // SSH sessions reconnect when restored.
            if (item.startCommand !== "")
                node.command = item.startCommand;
            if (item.sshInfo)
                node.sshInfo = item.sshInfo;
            if (release)
                node.session = WindowHub.park(item.view.releaseSession());
            return node;
        }
        const horizontal = item.orientation === Qt.Horizontal;
        // A zoomed tab is saved with its sizes from before zooming.
        const saved = page.zoomSizes;
        const sizeOf = child => {
            const before = saved.find(s => s.item === child);
            const w = before ? before.width : child.width, h = before ? before.height : child.height;
            return horizontal ? w : h;
        };
        const children = [];
        for (let i = 0; i < item.count; ++i)
            children.push(sizeOf(item.itemAt(i)));
        const total = Math.max(1, children.reduce((a, b) => a + b, 0));
        return {
            orientation: horizontal ? "horizontal" : "vertical",
            children: children.map((size, i) => Object.assign({ size: size / total },
                                                             paneTree(item.itemAt(i), page, release)))
        };
    }

    // Set when the last tab was closed: nothing to save any more.
    property bool sessionEnded: false

    // This window's tabs, for saving the session.
    function sessionData() {
        const saved = [];
        for (let i = 0; i < tabs.count; ++i) {
            const page = views.itemAt(i);
            if (page && page.root)
                saved.push({ customTitle: tabs.get(i).customTitle, tree: paneTree(page.root, page) });
        }
        return { current: tabBar.currentIndex, tabs: saved };
    }

    // Save the tabs of all open windows (but not those of closed ones, see onClosing).
    function saveSession() {
        if (elevatedLaunch || isElevated)
            return;
        if (!settings.restoreSession) {
            settings.setValue("lastSession", "");
            return;
        }
        const windows = WindowHub.windows().filter(w => !w.sessionEnded).map(w => w.sessionData())
                                           .filter(w => w.tabs.length > 0);
        if (windows.length > 0)
            settings.setValue("lastSession", JSON.stringify({ windows: windows }));
    }

    Timer {
        interval: 30000
        repeat: true
        running: settings.restoreSession && !window.sessionEnded
        onTriggered: {
            const list = WindowHub.windows();
            if (list.length > 0 && list[0] === window)
                window.saveSession();
        }
    }

    function firstPaneOf(node) {
        return node.children ? firstPaneOf(node.children[0]) : node;
    }

    // Tabs whose split panes are built once the window has its size (see restoreSession).
    property var pendingLayouts: []

    // Reopen the last session's tabs. Returns false if there is nothing to restore.
    // The session is { windows: [{ current, tabs }] } (older versions: one { current, tabs }).
    // This window gets the first one, and opens a window for each of the others.
    function restoreSession() {
        if (!settings.restoreSession)
            return false;
        const data = parseJson(settings.value("lastSession", ""), null);
        const windows = !data ? [] : Array.isArray(data.windows) ? data.windows : [data];
        const valid = windows.filter(w => w && Array.isArray(w.tabs) && w.tabs.length > 0);
        if (valid.length === 0)
            return false;
        openTabs(valid[0].tabs, valid[0].current || 0);
        for (const other of valid.slice(1))
            WindowHub.openWindow({ startTabs: other.tabs, startCurrent: other.current || 0 });
        return true;
    }

    // Open tabs described as { customTitle, tree } (see paneTree), and select `current`. Panes in
    // the trees may carry a running session (moved from another window).
    function openTabs(list, current) {
        const layouts = [];
        for (const tab of list) {
            const first = firstPaneOf(tab.tree);
            newTab(first.profile || "", first.directory || "", first.session || null, first.command || "", first.sshInfo || null);
            const index = tabs.count - 1;
            if (tab.customTitle) {
                tabs.setProperty(index, "customTitle", String(tab.customTitle));
                if (!tab.tree.children) {
                    const page = views.itemAt(index);
                    if (page)
                        page.updateTitle();
                }
            }
            if (tab.tree.children)
                layouts.push({ page: views.itemAt(index), tree: tab.tree });
        }
        tabBar.currentIndex = Math.max(0, Math.min(tabs.count - 1, current || 0));
        pendingLayouts = layouts;
        layoutTimer.start();
    }

    // Split the panes of the restored tabs, then size them, outermost split first.
    Timer {
        id: layoutTimer
        interval: 50
        onTriggered: {
            const layouts = window.pendingLayouts;
            window.pendingLayouts = [];
            for (const layout of layouts) {
                if (!layout.page || !layout.page.root || !layout.page.parent) {
                    window.discardTreeSessions(layout.tree);
                    continue;
                }
                window.buildTree(layout.page.root, layout.tree);
                // Tabs not shown yet have no size; every tab gets the size of the tab area.
                const area = layout.page.parent;
                window.sizeTree(layout.page.root, layout.tree, area.width, area.height);
                // The first pane is the active one (splitting focused the newest).
                const panes = layout.page.panes();
                if (panes.length > 0)
                    layout.page.activePane = panes[0];
                layout.page.updateTitle();
            }
            // Building the splits moved the focus; give it back to the current tab's first pane.
            if (window.currentPage) {
                Qt.callLater(() => {
                    if (!window.currentPage)
                        return;
                    const panes = window.currentPage.panes();
                    if (panes.length > 0 && panes[0].view)
                        panes[0].view.forceActiveFocus();
                });
            }
        }
    }

    // Turn `pane` into the split described by `node`: first its siblings, then their own splits.
    function buildTree(pane, node) {
        if (!node.children)
            return;
        const orientation = node.orientation === "vertical" ? Qt.Vertical : Qt.Horizontal;
        const panes = [pane];
        for (let i = 1; i < node.children.length; ++i) {
            const first = firstPaneOf(node.children[i]);
            panes.push(splitPane(panes[i - 1], orientation, first.directory || "", first.profile || "",
                                 first.session || null, first.command || "", first.sshInfo || null));
        }
        for (let i = 0; i < panes.length; ++i)
            buildTree(panes[i], node.children[i]);
    }

    // Give the items of a rebuilt split their saved shares of `width` x `height`.
    function sizeTree(item, node, width, height) {
        if (!node.children || item.isTerminalPane)
            return;
        const horizontal = node.orientation !== "vertical";
        for (let i = 0; i < item.count && i < node.children.length; ++i) {
            const child = item.itemAt(i), share = Math.max(0.05, Number(node.children[i].size) || 0);
            const w = horizontal ? width * share : width, h = horizontal ? height : height * share;
            if (horizontal)
                child.SplitView.preferredWidth = w;
            else
                child.SplitView.preferredHeight = h;
            sizeTree(child, node.children[i], w, h);
        }
    }

    // Move a tab to another position (its terminals keep running); it stays the current tab.
    function moveTab(from, to) {
        to = Math.max(0, Math.min(tabs.count - 1, to));
        if (from < 0 || from >= tabs.count || from === to)
            return;
        tabs.move(from, to, 1);
        tabBar.currentIndex = to;
        // Titles with the tab number (%n) follow the new order.
        updateTabTitles();
    }

    // --- Windows (see cpp/windowhub.h) --------------------------------------------------------

    function openNewWindow() {
        WindowHub.openWindow({ startWidth: width, startHeight: height });
    }

    // Move a tab, with its splits and running programs, to a new window of the same size. The
    // terminal sessions move; the new window builds new panes around them.
    function moveTabToNewWindow(uid) {
        const index = tabIndexByUid(uid);
        if (index < 0 || index >= tabs.count || tabs.count < 2)
            return;
        const page = views.itemAt(index);
        if (!page || !page.root)
            return;
        const tab = { customTitle: tabs.get(index).customTitle, tree: paneTree(page.root, page, true) };
        // The window size, not its maximized state: a moved tab gets a window of its own.
        const size = visibility === Window.Windowed ? { w: width, h: height }
                                                    : { w: settings.windowWidth, h: settings.windowHeight };
        const prevCurrent = tabBar.currentIndex;
        const nextIndex = Math.min(index === prevCurrent ? index : (index < prevCurrent ? prevCurrent - 1 : prevCurrent),
                                   tabs.count - 2);
        tabs.remove(index);
        tabBar.currentIndex = Math.max(0, nextIndex);
        tabBar.syncChecked();
        if (!WindowHub.openWindow({ startTabs: [tab], startCurrent: 0, startWidth: size.w, startHeight: size.h }))
            discardTreeSessions(tab.tree);
    }

    function cycleTab(step) {
        if (tabs.count > 0)
            tabBar.currentIndex = (tabBar.currentIndex + step + tabs.count) % tabs.count;
    }

    onCurrentViewChanged: if (currentView) currentView.forceActiveFocus()
    Connections {
        target: tabBar
        function onCurrentIndexChanged() {
            if (tabBar.currentIndex >= 0 && tabBar.currentIndex < tabs.count)
                window.clearAttention(tabBar.currentIndex);
            window.syncWindowBlur();
        }
    }
    // Back in the window: the current tab has been seen. In drop-down mode, leaving it may hide it.
    onActiveChanged: {
        if (active)
            clearAttention(tabBar.currentIndex);
        else if (dropDownMode)
            autoHideTimer.restart();
    }

    function clearAttention(index) {
        if (index >= 0 && index < tabs.count) {
            tabs.setProperty(index, "bell", false);
            tabs.setProperty(index, "attention", false);
            views.itemAt(index).activityNotified = false;
        }
    }

    // --- Notifications (desktop notifications through D-Bus; Windows: toasts) -------------------

    DesktopNotifications {
        id: notifications
        // A notification was clicked: show its tab.
        onActivated: key => {
            for (let i = 0; i < tabs.count; ++i) {
                if (String(tabs.get(i).uid) === key) {
                    tabBar.currentIndex = i;
                    break;
                }
            }
            if (!window.visible)
                window.show();
            else if (window.visibility === Window.Minimized)
                window.showNormal();
            window.raise();
            window.requestActivate();
        }
    }

    // Whether a pane is out of sight: another tab, another pane of a zoomed tab, or the window
    // isn't active.
    function paneHidden(pane) {
        if (!pane || !pane.tabPage)
            return true;
        const page = pane.tabPage;
        return !window.active || page !== currentPage || (page.zoomedPane !== null && page.zoomedPane !== pane);
    }

    // Tell the user about something in a pane: a desktop notification, and a mark on its tab
    // until the tab is looked at.
    function notifyFrom(pane, title, body) {
        if (!pane || !pane.tabPage)
            return;
        const page = pane.tabPage;
        if (page.index < 0 || page.index >= tabs.count)
            return;
        notifications.notify(String(page.uid), title, body + "\n" + tabs.get(page.index).title);
        if (page !== currentPage || !window.active)
            tabs.setProperty(page.index, "attention", true);
    }

    function durationText(seconds) {
        const s = Math.round(seconds);
        if (s < 60)
            return s + " s";
        const m = Math.floor(s / 60);
        return m < 60 ? m + " min " + (s % 60) + " s" : Math.floor(m / 60) + " h " + (m % 60) + " min";
    }
    Component.onCompleted: {
        // Settings are loaded by now (they're read while the components are created).
        if (settings.startMaximized) {
            // Migrate the older "start maximized" checkbox.
            settings.windowStartup = "maximized";
            settings.startMaximized = false;
        }
        // Windows: the drop-down shortcut used to be F12, which other programs often hold.
        if (Qt.platform.os === "windows" && !settings.dropDownShortcutMoved) {
            if (settings.dropDownShortcut === "F12")
                settings.dropDownShortcut = defaultDropDownShortcut;
            settings.dropDownShortcutMoved = true;
        }
        // Migrate the earlier "%p:%D" default to Konsole's "%d : %p" tab naming scheme once.
        if (!settings.tabTitleFormatMigrated) {
            if (settings.tabTitleFormat === "%p:%D")
                settings.tabTitleFormat = "%d : %p";
            settings.tabTitleFormatMigrated = true;
        }
        // Load profiles and shortcuts up front so startup tabs know profile settings (e.g. Run as
        // administrator on Windows) before the first TerminalView is created.
        if (helperSession)
            initialize(helperSession);
        if (!primary) {
            // Another window: the size of the window its first tab came from, or the usual one.
            width = Math.max(400, startWidth > 0 ? startWidth : settings.windowWidth);
            height = Math.max(250, startHeight > 0 ? startHeight : settings.windowHeight);
            show();
        } else if (!elevatedLaunch && settings.dropDown && dropDown.setUp(window, settings.dropDownHeight)) {
            // Drop-down mode: the window's place and size come from the screen.
            dropDownMode = true;
            if (!dropDown.setShortcut(settings.dropDownShortcut))
                console.warn("Couldn't set the drop-down shortcut", settings.dropDownShortcut);
            show();
        } else {
            width = Math.max(400, settings.windowWidth);
            height = Math.max(250, settings.windowHeight);
            fixedSizePending = settings.windowStartup === "fixed";
            if (settings.windowStartup === "maximized"
                    || (settings.windowStartup === "remember" && settings.windowMaximized))
                showMaximized();
            else
                show();
            trackGeometry = true;
        }
        if (startTabs && startTabs.length > 0) {
            openTabs(startTabs, startCurrent);
            startTabs = null;
        } else if (!(primary && restoreSession())) {
            newTab();
        }
    }

    // --- Drop-down mode (like Yakuake) ----------------------------------------------------------

    property bool dropDownMode: false

    DropDownController {
        id: dropDown
        onToggled: window.toggleDropDown()
    }

    // The global shortcut: show the terminal, bring it to the front, or hide it.
    function toggleDropDown() {
        if (!visible) {
            show();
            raise();
            requestActivate();
        } else if (!active) {
            raise();
            requestActivate();
        } else {
            hide();
        }
    }

    // Hide when another application or another terminal window gets the focus (not our dialogs).
    Timer {
        id: autoHideTimer
        interval: 250
        onTriggered: {
            if (window.dropDownMode && settings.dropDownAutoHide && window.visible
                    && (Qt.application.state !== Qt.ApplicationActive
                        || window.otherWindows().some(w => w.active)))
                window.hide();
        }
    }

    ListModel { id: tabs }
    // The KDE style shows "&" in texts as it is; other styles (Fusion, Fluent) take it for a
    // keyboard accelerator.
    readonly property bool kdeStyle: WindowHub.styleName() === "org.kde.desktop"
    function escapeAmpersand(text) {
        return kdeStyle ? text : text.replace(/&/g, "&&");
    }
    function profileMenuLabel(profile) {
        const tags = [];
        if (Qt.platform.os === "windows" && profile.runAsAdmin)
            tags.push("Admin");
        if (profile.id === defaultProfileId)
            tags.push("default");
        return escapeAmpersand(profile.name) + (tags.length > 0 ? "  (" + tags.join(", ") + ")" : "");
    }
    // Every tab has the same width (logical pixels), chosen from these in Settings.
    readonly property var tabSizes: [
        { id: "extra-narrow", name: "Extra narrow", width: 140 },
        { id: "narrow", name: "Narrow", width: 180 },
        { id: "normal", name: "Normal", width: 220 },
        { id: "wide", name: "Wide", width: 280 },
        { id: "extra-wide", name: "Extra wide", width: 340 }
    ]
    readonly property int tabWidth: (tabSizes.find(size => size.id === settings.tabSize) || tabSizes[2]).width
    // Tab heights: added to the height the desktop style gives tabs (Normal keeps it).
    readonly property var tabHeights: [
        { id: "extra-short", name: "Extra short", change: -10 },
        { id: "short", name: "Short", change: -5 },
        { id: "normal", name: "Normal", change: 0 },
        { id: "tall", name: "Tall", change: 6 },
        { id: "extra-tall", name: "Extra tall", change: 12 }
    ]
    readonly property int tabHeightChange: (tabHeights.find(size => size.id === settings.tabHeight) || tabHeights[2]).change
    readonly property int tabHeight: Math.max(18, tabHeightProbe.implicitHeight + tabHeightChange)
    // The tab bar's height: what the style gives it, changed as much as the tabs.
    readonly property int tabBarHeight: Math.max(24, toolBarProbe.implicitHeight + tabHeightChange)
    // The style's tab and tab bar heights, for tabHeight and tabBarHeight.
    TabButton {
        id: tabHeightProbe
        visible: false
        text: "Tab"
    }
    ToolBar {
        id: toolBarProbe
        visible: false
        ToolButton {
            icon.name: "tab-new"
            display: AbstractButton.IconOnly
        }
    }

    // Whether the window chrome is dark (for modern surface elevation and contrast in light vs dark).
    readonly property bool darkChrome: window.palette.window.hslLightness < 0.5

    header: ToolBar {
        id: headerBar
        // The bar follows the tab height: it changes by as much as the tabs do, also below the
        // style's own height for tool bars (Normal keeps the usual size).
        implicitHeight: window.tabBarHeight
        // Nothing in the bar may draw over the terminal below it (the style's tabs can be taller
        // than its tool bar).
        clip: true
        topPadding: window.isFluentWinUI3 && window.tabHeightChange < 0 ? 4 : undefined
        bottomPadding: window.isFluentWinUI3 && window.tabHeightChange < 0 ? 4 : undefined
        contentHeight: window.tabBarHeight - topPadding - bottomPadding

        // Opaque backdrop for translucent windows (FluentWinUI3 leaves tool bars unpainted) and a
        // subtle bottom hairline separating the modern tab strip from the terminal viewport.
        Rectangle {
            parent: headerBar
            anchors.fill: parent
            z: -2
            color: window.palette.window
            visible: window.isFluentWinUI3
        }
        Rectangle {
            parent: headerBar
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            height: 1
            z: 2
            color: Qt.rgba(window.palette.text.r, window.palette.text.g, window.palette.text.b,
                           window.darkChrome ? 0.10 : 0.08)
        }
        visible: settings.tabBar === "always" || tabs.count > 1

        RowLayout {
            anchors.fill: parent
            spacing: 0

            // Left area: scroll arrows (when overflowing), the tabs, and the New Tab button
            // positioned directly to the right of the last tab.
            Item {
                id: tabStripArea
                Layout.fillWidth: true
                Layout.fillHeight: true

                // When the tabs don't fit, arrows scroll through them (hold to keep scrolling; the
                // mouse wheel over the tabs works too).
                ToolButton {
                    id: scrollLeftButton
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    height: Math.min(parent.height, implicitHeight)
                    topPadding: window.isFluentWinUI3 && window.tabHeightChange < 0 ? 2 : undefined
                    bottomPadding: window.isFluentWinUI3 && window.tabHeightChange < 0 ? 2 : undefined
                    icon.name: "go-previous"
                    text: "Scroll Tabs Left"
                    display: AbstractButton.IconOnly
                    focusPolicy: Qt.NoFocus
                    visible: tabBar.overflowing
                    enabled: !tabBar.atStart
                    autoRepeat: true
                    onClicked: tabBar.scrollTabs(-1)
                }

                TabBar {
                    id: tabBar
                    x: overflowing ? scrollLeftButton.width : 4
                    anchors.verticalCenter: parent.verticalCenter
                    height: parent.height
                    spacing: 2
                    width: overflowing
                           ? Math.max(0, tabStripArea.width - scrollLeftButton.width - scrollRightButton.width - newTabButton.width - 8)
                           : neededWidth
                    contentHeight: parent.height
                    property int hoveredIndex: -1
                    Component.onCompleted: {
                        topPadding = 0;
                        bottomPadding = 0;
                        if (background)
                            background.visible = false;
                    }
                    // Tabs scrolled out of view must not draw over the arrows or New Tab button.
                    clip: true

                    FontMetrics { id: tabBarFont; font: tabBar.font }
                    FontMetrics {
                        id: tabBarMediumFont
                        font: {
                            const f = tabBar.font;
                            return f.pixelSize > 0
                                ? Qt.font({ family: f.family, pixelSize: f.pixelSize, weight: Font.Medium })
                                : Qt.font({ family: f.family, pointSize: f.pointSize > 0 ? f.pointSize : 10, weight: Font.Medium });
                        }
                    }
                    readonly property ListView strip: contentItem as ListView
                    readonly property real neededWidth: tabs.count * window.tabWidth
                                                        + Math.max(0, tabs.count - 1) * spacing
                                                        + leftPadding + rightPadding
                    readonly property bool overflowing: neededWidth > tabStripArea.width - newTabButton.width - 10
                    readonly property bool atStart: strip === null || strip.contentX <= strip.originX + 1
                    readonly property bool atEnd: strip === null
                                                  || strip.contentX + strip.width >= strip.originX + strip.contentWidth - 1

                    // Keep the current tab entirely in view, also when the strip gets narrower (the
                    // scroll arrows appear once the tabs overflow, e.g. right after a new tab opens).
                    function showCurrentTab() {
                        if (!strip)
                            return;
                        if (!overflowing)
                            strip.contentX = strip.originX;
                        else if (currentIndex >= 0)
                            strip.positionViewAtIndex(currentIndex, ListView.Contain);
                    }
                    // Qt's TabBar + Repeater can leave the promoted tab unchecked after the active
                    // tab is removed; keep `checked` synchronized with `currentIndex`.
                    function syncChecked() {
                        const item = itemAt(currentIndex);
                        if (item && !item.checked)
                            item.checked = true;
                    }
                    onCurrentIndexChanged: Qt.callLater(() => { showCurrentTab(); syncChecked(); })
                    onWidthChanged: Qt.callLater(showCurrentTab)
                    onCountChanged: {
                        hoveredIndex = -1;
                        Qt.callLater(() => { showCurrentTab(); syncChecked(); });
                    }
                    onOverflowingChanged: Qt.callLater(showCurrentTab)

                    // Scroll by about one tab.
                    function scrollTabs(direction) {
                        if (!strip)
                            return;
                        const max = strip.originX + strip.contentWidth - strip.width;
                        strip.contentX = Math.max(strip.originX, Math.min(max, strip.contentX + direction * window.tabWidth));
                    }

                    WheelHandler {
                        acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
                        onWheel: event => {
                            const delta = event.angleDelta.y !== 0 ? event.angleDelta.y : event.angleDelta.x;
                            if (delta !== 0)
                                tabBar.scrollTabs(delta > 0 ? -1 : 1);
                        }
                    }

                    Repeater {
                        model: tabs

                        delegate: TabButton {
                            id: tab

                            required property int index
                            required property int uid
                            required property string title
                            required property string titleShort
                            required property string titleShortest
                            required property string tooltip
                            required property bool bell
                            required property bool zoomed
                            required property bool attention
                            readonly property bool activeTab: tab.index === tabBar.currentIndex

                            // Tabs keep one size; titles that don't fit get a shorter folder path.
                            width: window.tabWidth
                            implicitHeight: tabBar.availableHeight
                            focusPolicy: Qt.NoFocus
                            hoverEnabled: true
                            onHoveredChanged: {
                                if (hovered)
                                    tabBar.hoveredIndex = tab.index;
                                else if (tabBar.hoveredIndex === tab.index)
                                    tabBar.hoveredIndex = -1;
                            }
                            Accessible.name: (Qt.platform.os === "windows" && window.isElevated ? "Administrator: " : "") + title
                            // Faded while dragged out of the bar: dropping it opens a new window.
                            opacity: tabDrag.detaching ? 0.5 : 1

                            // Modern tab chrome (Windows Terminal / Ghostty / Zed / browser refresh):
                            // elevated active tab with a sleek accent indicator bar, clean borderless
                            // inactive tabs with subtle vertical hairlines and a soft hover fill.
                            Item {
                                id: tabShape
                                anchors.fill: parent

                                // The height the tab shows: never more than the bar's.
                                readonly property real shownHeight: Math.min(tab.height, tabBar.height)
                                readonly property real verticalOffset: (shownHeight - tab.height) / 2
                                readonly property color textColor: tab.palette.text
                                readonly property color activeFill: window.darkChrome
                                    ? Qt.tint(tab.palette.window, Qt.rgba(1, 1, 1, 0.10))
                                    : tab.palette.base
                                readonly property color hoverFill: Qt.rgba(
                                    textColor.r, textColor.g, textColor.b,
                                    window.darkChrome ? 0.075 : 0.055)
                                readonly property color activeBorder: window.darkChrome
                                    ? Qt.rgba(1, 1, 1, 0.14)
                                    : Qt.rgba(textColor.r, textColor.g, textColor.b, 0.12)

                                Rectangle {
                                    id: tabPill
                                    x: 1
                                    y: Math.max(2, (tabShape.shownHeight - height) / 2)
                                    width: parent.width - 2
                                    height: Math.max(18, tabShape.shownHeight - 6)
                                    radius: 7
                                    color: tab.activeTab ? tabShape.activeFill
                                         : tab.hovered ? tabShape.hoverFill : "transparent"
                                    border.width: tab.activeTab ? 1 : 0
                                    border.color: tab.activeTab ? tabShape.activeBorder : "transparent"
                                    Behavior on color { ColorAnimation { duration: 140 } }
                                    Behavior on border.color { ColorAnimation { duration: 140 } }

                                    // Full-width accent indicator along the bottom of the active tab,
                                    // clipped to a bottom strip so it follows the pill's rounded corners
                                    // (warm amber when running elevated as Administrator on Windows).
                                    Item {
                                        anchors.left: parent.left
                                        anchors.right: parent.right
                                        anchors.bottom: parent.bottom
                                        height: 3
                                        clip: true

                                        Rectangle {
                                            id: activeAccent
                                            anchors.bottom: parent.bottom
                                            anchors.horizontalCenter: parent.horizontalCenter
                                            height: tabPill.radius * 2
                                            radius: tabPill.radius
                                            width: tab.activeTab ? parent.width : 0
                                            opacity: tab.activeTab ? 1 : 0
                                            color: (Qt.platform.os === "windows" && window.isElevated)
                                                   ? (window.darkChrome ? "#f59e0b" : "#d97706")
                                                   : window.palette.highlight
                                            Behavior on width { NumberAnimation { duration: 160; easing.type: Easing.OutCubic } }
                                            Behavior on opacity { NumberAnimation { duration: 130 } }
                                        }
                                    }
                                }

                                // Subtle vertical divider between adjacent inactive tabs.
                                Rectangle {
                                    id: tabDivider
                                    anchors.right: parent.right
                                    anchors.rightMargin: -1
                                    anchors.verticalCenter: parent.verticalCenter
                                    anchors.verticalCenterOffset: tabShape.verticalOffset
                                    width: 1
                                    height: Math.max(10, Math.round(tabShape.shownHeight * 0.44))
                                    color: Qt.rgba(tabShape.textColor.r, tabShape.textColor.g, tabShape.textColor.b,
                                                   window.darkChrome ? 0.14 : 0.12)
                                    readonly property bool hidden: tab.index >= tabs.count - 1
                                        || tab.activeTab || tab.index + 1 === tabBar.currentIndex
                                        || tab.hovered || tabBar.hoveredIndex === tab.index + 1
                                    opacity: hidden ? 0 : 1
                                    Behavior on opacity { NumberAnimation { duration: 100 } }
                                }
                            }
                            Component.onCompleted: {
                                // The style's own background (attached tab shapes, hover fills, Fluent's
                                // short pill): the modern tab surface above replaces it.
                                if (background)
                                    background.visible = false;
                            }

                            RowLayout {
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.leftMargin: 7
                                anchors.rightMargin: 7
                                anchors.verticalCenter: parent.verticalCenter
                                anchors.verticalCenterOffset: tabShape.verticalOffset
                                spacing: 6

                                // Left badge slot matching closeButton's width so the tab title
                                // stays optically centered inside the tab surface.
                                Item {
                                    implicitWidth: closeButton.buttonSize
                                    implicitHeight: closeButton.buttonSize

                                    // Background bell indicator (warm dot with subtle halo).
                                    Item {
                                        anchors.centerIn: parent
                                        visible: tab.bell
                                        width: 10
                                        height: 10
                                        Rectangle {
                                            anchors.centerIn: parent
                                            width: 10
                                            height: 10
                                            radius: 5
                                            color: "#f59e0b"
                                            opacity: 0.24
                                        }
                                        Rectangle {
                                            anchors.centerIn: parent
                                            width: 6
                                            height: 6
                                            radius: 3
                                            color: "#f59e0b"
                                        }
                                    }

                                    // Background attention / notification dot.
                                    Rectangle {
                                        anchors.centerIn: parent
                                        visible: tab.attention && !tab.bell
                                        width: 6
                                        height: 6
                                        radius: 3
                                        color: window.palette.highlight
                                    }

                                    // Zoomed pane badge.
                                    Label {
                                        anchors.centerIn: parent
                                        visible: tab.zoomed && !tab.bell && !tab.attention
                                        text: "⤢"
                                        font.pixelSize: Math.max(10, tabBar.font.pixelSize > 0 ? tabBar.font.pixelSize - 1 : 11)
                                        opacity: 0.72
                                    }

                                    // Windows Administrator shield indicator on elevated tabs.
                                    Canvas {
                                        id: adminShield
                                        anchors.centerIn: parent
                                        visible: Qt.platform.os === "windows" && window.isElevated
                                                 && !tab.bell && !tab.attention && !tab.zoomed
                                        width: 13
                                        height: 14
                                        readonly property color shieldColor: window.darkChrome ? "#fbbf24" : "#b45309"
                                        onShieldColorChanged: requestPaint()
                                        onVisibleChanged: if (visible) requestPaint()
                                        onPaint: {
                                            const ctx = getContext("2d");
                                            ctx.clearRect(0, 0, width, height);
                                            ctx.beginPath();
                                            ctx.moveTo(width / 2, 1);
                                            ctx.lineTo(width - 1.2, 3.2);
                                            ctx.lineTo(width - 1.2, 7.2);
                                            ctx.quadraticCurveTo(width - 1.2, 11.0, width / 2, height - 1);
                                            ctx.quadraticCurveTo(1.2, 11.0, 1.2, 7.2);
                                            ctx.lineTo(1.2, 3.2);
                                            ctx.closePath();
                                            ctx.fillStyle = Qt.rgba(shieldColor.r, shieldColor.g, shieldColor.b,
                                                                    window.darkChrome ? 0.24 : 0.16);
                                            ctx.fill();
                                            ctx.lineWidth = 1.3;
                                            ctx.strokeStyle = shieldColor;
                                            ctx.stroke();
                                            ctx.beginPath();
                                            ctx.moveTo(width / 2, 3.6);
                                            ctx.lineTo(width / 2, height - 3.6);
                                            ctx.lineWidth = 1.1;
                                            ctx.strokeStyle = Qt.rgba(shieldColor.r, shieldColor.g, shieldColor.b, 0.75);
                                            ctx.stroke();
                                        }
                                        opacity: tab.activeTab ? 1.0 : (tab.hovered ? 0.90 : 0.72)
                                        Behavior on opacity { NumberAnimation { duration: 120 } }
                                    }
                                }

                                // The title is drawn as a plain label rather than the button text: the KDE
                                // style would add keyboard-accelerator underlines to shell-provided titles.
                                Label {
                                    id: tabLabel
                                    Layout.fillWidth: true
                                    readonly property var metrics: tab.activeTab ? tabBarMediumFont : tabBarFont
                                    // The longest title that fits; the shortest one is elided if needed.
                                    text: [tab.title, tab.titleShort].find(t => metrics.advanceWidth(t) <= width)
                                          ?? tab.titleShortest
                                    font.weight: tab.activeTab ? Font.Medium : Font.Normal
                                    elide: Text.ElideRight
                                    horizontalAlignment: Text.AlignHCenter
                                    opacity: tab.activeTab ? 1 : (tab.hovered ? 0.90 : 0.68)
                                    Behavior on opacity { NumberAnimation { duration: 120 } }
                                }

                                // Clean minimal vector close button (replaces the dated tab-close box icon).
                                AbstractButton {
                                    id: closeButton
                                    readonly property real buttonSize: Math.max(16, Math.min(tabShape.shownHeight - 12, 20))
                                    implicitWidth: buttonSize
                                    implicitHeight: buttonSize
                                    focusPolicy: Qt.NoFocus
                                    hoverEnabled: true
                                    enabled: tab.hovered || tab.activeTab
                                    opacity: enabled ? 1 : 0
                                    Behavior on opacity { NumberAnimation { duration: 100 } }
                                    text: "Close Tab"
                                    onClicked: window.requestCloseTab(tab.uid)
                                    ToolTip.visible: hovered && enabled
                                    ToolTip.delay: 600
                                    ToolTip.text: window.tooltipWithShortcut("Close tab", "close-tab")

                                    background: Rectangle {
                                        radius: 5
                                        color: closeButton.down
                                               ? Qt.rgba(tabShape.textColor.r, tabShape.textColor.g, tabShape.textColor.b,
                                                         window.darkChrome ? 0.22 : 0.16)
                                               : closeButton.hovered
                                                 ? Qt.rgba(tabShape.textColor.r, tabShape.textColor.g, tabShape.textColor.b,
                                                           window.darkChrome ? 0.14 : 0.10)
                                                 : "transparent"
                                        Behavior on color { ColorAnimation { duration: 100 } }
                                    }

                                    contentItem: Item {
                                        Rectangle {
                                            anchors.centerIn: parent
                                            width: 9
                                            height: 1.4
                                            radius: 0.7
                                            rotation: 45
                                            antialiasing: true
                                            color: tabShape.textColor
                                            opacity: closeButton.hovered ? 0.95 : 0.62
                                        }
                                        Rectangle {
                                            anchors.centerIn: parent
                                            width: 9
                                            height: 1.4
                                            radius: 0.7
                                            rotation: -45
                                            antialiasing: true
                                            color: tabShape.textColor
                                            opacity: closeButton.hovered ? 0.95 : 0.62
                                        }
                                    }
                                }
                            }

                            ToolTip.visible: hovered && ((Qt.platform.os === "windows" && window.isElevated)
                                                         || (tab.tooltip !== ""
                                                             && (tab.tooltip !== tabLabel.text || tabLabel.truncated)))
                            ToolTip.delay: 600
                            ToolTip.text: (Qt.platform.os === "windows" && window.isElevated ? "Administrator — " : "")
                                          + (tab.tooltip !== "" ? tab.tooltip : tab.title)

                            // Middle click closes the tab, like in browsers.
                            TapHandler {
                                acceptedButtons: Qt.MiddleButton
                                onTapped: window.requestCloseTab(tab.uid)
                            }
                            // Drag a tab along the bar to move it; it changes place when the pointer
                            // passes the middle of a neighbor. Dropped well above or below the bar,
                            // it moves to a new window.
                            DragHandler {
                                id: tabDrag
                                target: null
                                acceptedButtons: Qt.LeftButton
                                property int startIndex: -1
                                property bool detaching: false
                                onActiveChanged: {
                                    if (active) {
                                        startIndex = tab.index;
                                        detaching = false;
                                        tabBar.currentIndex = tab.index;
                                    } else {
                                        if (detaching && startIndex >= 0)
                                            Qt.callLater(window.moveTabToNewWindow, tab.uid);
                                        startIndex = -1;
                                        detaching = false;
                                    }
                                }
                                onTranslationChanged: {
                                    if (startIndex < 0)
                                        return;
                                    detaching = tabs.count > 1 && Math.abs(translation.y) > tab.height * 2.5;
                                    if (detaching)
                                        return;
                                    const target = Math.floor(startIndex + 0.5 + translation.x / window.tabWidth);
                                    window.moveTab(tab.index, target);
                                }
                            }
                            // Double-click renames the tab.
                            TapHandler {
                                acceptedButtons: Qt.LeftButton
                                onDoubleTapped: window.renameTab(tab.uid)
                            }
                            TapHandler {
                                acceptedButtons: Qt.RightButton
                                onTapped: (eventPoint, button) => tabMenu.openFor(tab.uid, tab, eventPoint.position)
                            }
                        }
                    }
                }

                ToolButton {
                    id: scrollRightButton
                    x: tabBar.x + tabBar.width
                    anchors.verticalCenter: parent.verticalCenter
                    height: Math.min(parent.height, implicitHeight)
                    topPadding: window.isFluentWinUI3 && window.tabHeightChange < 0 ? 2 : undefined
                    bottomPadding: window.isFluentWinUI3 && window.tabHeightChange < 0 ? 2 : undefined
                    icon.name: "go-next"
                    text: "Scroll Tabs Right"
                    display: AbstractButton.IconOnly
                    focusPolicy: Qt.NoFocus
                    visible: tabBar.overflowing
                    enabled: !tabBar.atEnd
                    autoRepeat: true
                    onClicked: tabBar.scrollTabs(1)
                }

                // Right after the last tab: clean modern "+" button. Left-click opens the default
                // profile, right-click opens a drop-down menu to choose any profile.
                AbstractButton {
                    id: newTabButton
                    x: (tabBar.overflowing ? scrollRightButton.x + scrollRightButton.width
                                           : tabBar.x + tabBar.width) + 4
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.max(22, Math.min(parent.height - 6, 28))
                    height: width
                    focusPolicy: Qt.NoFocus
                    hoverEnabled: true
                    text: "New Tab"
                    onClicked: window.newTab()
                    ToolTip.visible: hovered && !newTabMenu.visible
                    ToolTip.delay: 600
                    ToolTip.text: window.tooltipWithShortcut("New tab", "new-tab") + " (right-click for profiles)"

                    background: Rectangle {
                        radius: 7
                        color: newTabButton.down
                               ? Qt.rgba(window.palette.text.r, window.palette.text.g, window.palette.text.b,
                                         window.darkChrome ? 0.18 : 0.13)
                               : newTabButton.hovered
                                 ? Qt.rgba(window.palette.text.r, window.palette.text.g, window.palette.text.b,
                                           window.darkChrome ? 0.10 : 0.07)
                                 : "transparent"
                        Behavior on color { ColorAnimation { duration: 100 } }
                    }

                    contentItem: Item {
                        Rectangle {
                            anchors.centerIn: parent
                            width: 10
                            height: 1.5
                            radius: 0.75
                            antialiasing: true
                            color: window.palette.text
                            opacity: newTabButton.hovered ? 0.95 : 0.72
                        }
                        Rectangle {
                            anchors.centerIn: parent
                            width: 1.5
                            height: 10
                            radius: 0.75
                            antialiasing: true
                            color: window.palette.text
                            opacity: newTabButton.hovered ? 0.95 : 0.72
                        }
                    }

                    TapHandler {
                        acceptedButtons: Qt.RightButton
                        onTapped: {
                            newTabMenu.loaded = true;
                            newTabMenu.popup(newTabButton, 0, newTabButton.height);
                        }
                    }

                    Menu {
                        Component.onCompleted: window.usePlainPopupBackground(this)
                        id: newTabMenu
                        property bool loaded: false
                        onAboutToShow: window.fitMenuWidth(this)
                        onClosed: {
                            if (window.currentView)
                                window.currentView.forceActiveFocus();
                            Qt.callLater(() => { if (!newTabMenu.visible) newTabMenu.loaded = false; });
                        }

                        Repeater {
                            model: newTabMenu.loaded ? window.profiles : []
                            delegate: MenuItem {
                                required property var modelData
                                text: window.profileMenuLabel(modelData)
                                icon.name: "utilities-terminal"
                                onTriggered: {
                                    const profileId = modelData.id;
                                    Qt.callLater(window.newTab, profileId);
                                }
                            }
                        }
                    }
                }
            }

            // Subtle Administrator badge when the window is running elevated on Windows.
            Rectangle {
                visible: window.isElevated
                Layout.alignment: Qt.AlignVCenter
                Layout.rightMargin: 6
                implicitWidth: adminBadgeLabel.implicitWidth + 14
                implicitHeight: Math.min(window.header.contentHeight - 4, 22)
                radius: height / 2
                color: window.darkChrome ? Qt.rgba(0.96, 0.62, 0.04, 0.20) : Qt.rgba(0.85, 0.47, 0.02, 0.14)
                border.width: 1
                border.color: window.darkChrome ? Qt.rgba(0.96, 0.62, 0.04, 0.45) : Qt.rgba(0.75, 0.38, 0.02, 0.32)

                Label {
                    id: adminBadgeLabel
                    anchors.centerIn: parent
                    text: "Admin"
                    font.pixelSize: 11
                    font.weight: Font.Medium
                    color: window.darkChrome ? "#fbbf24" : "#9a3412"
                }

                HoverHandler { id: adminBadgeHover }
                ToolTip.visible: adminBadgeHover.hovered
                ToolTip.delay: 400
                ToolTip.text: "Running as Administrator"
            }

            ToolButton {
                Layout.maximumHeight: window.header.contentHeight
                topPadding: window.isFluentWinUI3 && window.tabHeightChange < 0 ? 2 : undefined
                bottomPadding: window.isFluentWinUI3 && window.tabHeightChange < 0 ? 2 : undefined
                icon.name: "edit-find"
                text: "Find"
                display: AbstractButton.IconOnly
                focusPolicy: Qt.NoFocus
                checkable: true
                checked: window.currentPane ? window.currentPane.searchOpen : false
                onClicked: if (window.currentPane) window.currentPane.toggleSearch()
                ToolTip.visible: hovered
                ToolTip.delay: 600
                ToolTip.text: window.tooltipWithShortcut("Find", "find")
            }

            ToolButton {
                Layout.maximumHeight: window.header.contentHeight
                topPadding: window.isFluentWinUI3 && window.tabHeightChange < 0 ? 2 : undefined
                bottomPadding: window.isFluentWinUI3 && window.tabHeightChange < 0 ? 2 : undefined
                icon.name: "network-server"
                text: "SSH Sessions"
                display: AbstractButton.IconOnly
                focusPolicy: Qt.NoFocus
                checkable: true
                checked: sshPanel.open
                onClicked: sshPanel.toggle()
                ToolTip.visible: hovered
                ToolTip.delay: 600
                ToolTip.text: window.tooltipWithShortcut("SSH sessions", "ssh-panel")
            }

            ToolButton {
                Layout.maximumHeight: window.header.contentHeight
                topPadding: window.isFluentWinUI3 && window.tabHeightChange < 0 ? 2 : undefined
                bottomPadding: window.isFluentWinUI3 && window.tabHeightChange < 0 ? 2 : undefined
                icon.name: "dialog-information"
                text: "About Tenebraetermy"
                display: AbstractButton.IconOnly
                focusPolicy: Qt.NoFocus
                onClicked: window.openAbout()
                ToolTip.visible: hovered
                ToolTip.delay: 600
                ToolTip.text: "About Tenebraetermy"
            }
        }
    }

    // A terminal pane: the terminal with its scroll bar, and a search bar below. A tab holds one or
    // more panes, split side by side or stacked (see the tab page below and splitPane()).
    component TerminalPane: ColumnLayout {
        id: pane

        // The tab page this pane belongs to, and the split view holding it (null at the tab's root).
        required property Item tabPage
        property Item ownerSplit: null
        property string directory: ""
        // The profile this terminal uses (see window.profiles).
        property string profileId: ""
        // A running session moved from another window, shown instead of starting a new shell.
        property var movedSession: null
        // Run instead of the profile's command (an SSH connection from the SSH panel).
        property string startCommand: ""
        // SSH metadata ({ name, host, isWsl, startedAt }) for failure diagnosis on exit/spawn error.
        property var sshInfo: null
        property bool sshErrorHandled: false
        property bool sshWarningChecked: false
        property bool sshWarningPending: false
        // Watch initial SSH output for non-fatal OpenSSH warnings (e.g. non-PQ KEX) that print
        // without terminating ssh. Disabled on normal tabs and once handled or after startup.
        readonly property bool sshWarningWatching: sshInfo !== null
                                                   && sshInfo.allowWarnings !== "allow"
                                                   && !sshWarningChecked
                                                   && !sshErrorHandled
        // Background presentation state (zero extra GPU/RAM cost unless bgImageUrl is non-empty).
        property color bgColor: "#0d0c0e"
        property real bgOpacity: 1.0
        property bool bgBlur: false
        property string bgImageUrl: ""
        property int bgImageWidth: 0
        property int bgImageHeight: 0
        property real bgImageOpacity: 0.35
        property string bgImageFill: "cover"
        readonly property bool isTerminalPane: true
        readonly property alias view: view

        Component.onDestruction: Qt.callLater(window.syncWindowBlur)

        function promptSshWarning(warning) {
            if (!pane.sshInfo)
                return;
            const target = pane.sshInfo.name || pane.sshInfo.host || "Server";
            pane.sshWarningChecked = true;
            if (pane.tabPage && pane.tabPage.index >= 0 && pane.tabPage.index < tabs.count)
                tabBar.currentIndex = pane.tabPage.index;
            if (pane.sshInfo.allowWarnings === "deny") {
                pane.sshErrorHandled = true;
                if (pane.view && pane.view.session && !pane.view.session.hasExited())
                    pane.view.session.terminate();
                confirmDialog.showAlert(
                    "SSH Connection Warning — " + target,
                    "Connection to “" + target + "” was cancelled because SSH reported a "
                    + "warning (remembered choice).\n\n"
                    + "To continue anyway or be asked again, change “SSH warnings” in Edit Server.",
                    "Close", "dialog-close",
                    () => { if (pane && pane.tabPage) window.closePane(pane); });
                return;
            }
            pane.sshWarningPending = true;
            confirmDialog.askWithRemember(
                "SSH Connection Warning — " + target,
                warning,
                "Remember my answer for this server",
                "Continue Anyway", "dialog-warning",
                remember => {
                    pane.sshWarningPending = false;
                    if (remember && pane && pane.sshInfo && pane.sshInfo.id)
                        sshPanel.saveWarningChoice(pane.sshInfo.id, "allow");
                    if (!pane || !pane.view || !pane.sshInfo)
                        return;
                    const updatedHost = Object.assign({}, pane.sshInfo.hostObj || {
                        name: pane.sshInfo.name,
                        host: pane.sshInfo.host
                    }, { allowWarnings: "allow" });
                    const retryCmd = window.helperSession.sshCommandForProfile(
                        JSON.stringify(updatedHost), pane.sshInfo.profileCmd || "");
                    if (retryCmd !== "")
                        pane.startCommand = retryCmd;
                    // If ssh kept the connection open (standard on Linux/OpenSSH 10+), keep it
                    // running seamlessly without resetting startedAt; if ssh exited, reconnect.
                    if (!pane.view.session.hasExited()) {
                        pane.sshInfo = Object.assign({}, pane.sshInfo, {
                            allowWarnings: "allow",
                            hostObj: updatedHost
                        });
                        pane.view.forceActiveFocus();
                        return;
                    }
                    pane.sshInfo = Object.assign({}, pane.sshInfo, {
                        allowWarnings: "allow",
                        hostObj: updatedHost,
                        startedAt: Date.now()
                    });
                    if (retryCmd === "") {
                        window.closePane(pane);
                        return;
                    }
                    pane.sshErrorHandled = false;
                    const profile = window.profileById(pane.profileId);
                    const dir = window.startupDirectory(pane.directory, retryCmd, profile);
                    pane.view.session.restart(retryCmd, dir);
                    pane.view.forceActiveFocus();
                },
                remember => {
                    pane.sshWarningPending = false;
                    pane.sshErrorHandled = true;
                    if (remember && pane && pane.sshInfo && pane.sshInfo.id)
                        sshPanel.saveWarningChoice(pane.sshInfo.id, "deny");
                    if (pane && pane.tabPage)
                        window.closePane(pane);
                });
        }

        function checkLiveSshWarning() {
            if (!pane.sshWarningWatching || !pane.sshInfo || !pane.view)
                return;
            if (pane.view.session.hasExited())
                return;
            const output = pane.view.session.recentOutput(30);
            if (output === "")
                return;
            const warning = window.helperSession.sshLiveWarningPrompt(
                output, pane.sshInfo.name || "", pane.sshInfo.host || "");
            if (warning !== "")
                pane.promptSshWarning(warning);
        }

        function handleTermination(spawnErr) {
            if (pane.sshErrorHandled || pane.sshWarningPending)
                return;
            if (pane.sshInfo) {
                const elapsed = Date.now() - (pane.sshInfo.startedAt || 0);
                const code = view.session.exitCode();
                const output = view.session.recentOutput(40);
                const err = spawnErr || view.session.spawnError();
                const target = pane.sshInfo.name || pane.sshInfo.host || "Server";

                if (pane.sshInfo.allowWarnings !== "allow" && !pane.sshWarningChecked) {
                    const warning = window.helperSession.sshWarningPrompt(
                        code, output, err,
                        pane.sshInfo.name || "", pane.sshInfo.host || "",
                        elapsed);
                    if (warning !== "") {
                        pane.promptSshWarning(warning);
                        return;
                    }
                }

                const diagnosis = window.helperSession.diagnoseSshFailure(
                    code, output, err,
                    pane.sshInfo.name || "", pane.sshInfo.host || "",
                    !!pane.sshInfo.isWsl, elapsed);
                if (diagnosis !== "") {
                    pane.sshErrorHandled = true;
                    if (pane.tabPage && pane.tabPage.index >= 0 && pane.tabPage.index < tabs.count)
                        tabBar.currentIndex = pane.tabPage.index;
                    confirmDialog.showAlert("SSH Connection Failed — " + target, diagnosis,
                                            "Close", "dialog-close",
                                            () => { if (pane && pane.tabPage) window.closePane(pane); });
                    return;
                }
            }
            Qt.callLater(window.closePane, pane);
        }

        // Visual bell.
        function flash() {
            bellFlash.restart();
        }

        // Something dropped on the terminal: files and links become their paths/addresses, quoted
        // for the shell where needed; text is pasted as it is.
        function pasteDropped(urls, text) {
            let paste = "";
            if (urls && urls.length > 0) {
                const words = urls.map(url => {
                    const address = url.toString();
                    return address.startsWith("file://") ? window.urlToPath(address) : address;
                });
                paste = view.session.quoteForShell(words);
            } else if (text) {
                paste = text;
            }
            if (paste !== "") {
                view.session.pasteText(paste);
                view.forceActiveFocus();
            }
        }

        property bool searchOpen: false
        // Result of the last search call: 1 found, 0 no match, -1 invalid, -2 empty.
        property int searchStatus: -2

        function openSearch() {
            searchOpen = true;
            searchField.forceActiveFocus();
            searchField.selectAll();
            if (searchField.text !== "")
                searchStatus = view.session.setSearch(searchField.text);
        }

        function closeSearch() {
            searchOpen = false;
            view.session.clearSearch();
            view.forceActiveFocus();
        }

        function toggleSearch() {
            if (searchOpen) closeSearch(); else openSearch();
        }

        function findNext(up) {
            if (searchStatus === 1 || searchStatus === 0)
                searchStatus = view.session.searchNext(up) ? 1 : 0;
        }

        spacing: 0

        Item {
            id: terminalStage
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true

            // Lazy custom background image layer: stays completely unloaded (0 bytes RAM/VRAM)
            // unless the profile sets a validated local background image.
            Loader {
                id: bgImageLoader
                anchors.fill: parent
                active: pane.bgImageUrl !== ""
                sourceComponent: Item {
                    anchors.fill: parent

                    Rectangle {
                        anchors.fill: parent
                        color: pane.bgColor
                        opacity: pane.bgOpacity
                    }

                    Image {
                        anchors.fill: parent
                        source: pane.bgImageUrl
                        asynchronous: true
                        cache: true
                        smooth: true
                        mipmap: true
                        opacity: pane.bgImageOpacity * pane.bgOpacity
                        fillMode: pane.bgImageFill === "contain" ? Image.PreserveAspectFit
                                : pane.bgImageFill === "stretch" ? Image.Stretch
                                : pane.bgImageFill === "tile" ? Image.Tile
                                : Image.PreserveAspectCrop
                        // Bound decoded texture size so large photos never waste VRAM, without
                        // reloading on every window resize pixel.
                        sourceSize: {
                            const maxEdge = pane.bgImageFill === "tile" ? 1024 : 2560;
                            const dpr = window.screen ? window.screen.devicePixelRatio : 1;
                            const capW = pane.bgImageFill === "tile"
                                ? (pane.bgImageWidth > 0 ? Math.min(pane.bgImageWidth, maxEdge) : maxEdge)
                                : Math.min(maxEdge, Math.round((window.screen ? window.screen.width : 1920) * dpr));
                            const capH = pane.bgImageFill === "tile"
                                ? (pane.bgImageHeight > 0 ? Math.min(pane.bgImageHeight, maxEdge) : maxEdge)
                                : Math.min(maxEdge, Math.round((window.screen ? window.screen.height : 1080) * dpr));
                            return Qt.size(Math.max(1, capW), Math.max(1, capH));
                        }
                    }
                }
            }

            TerminalView {
                id: view

                anchors.fill: parent

                onContextMenuRequested: position => contextMenu.openFor(pane, position)
                onActiveFocusChanged: if (activeFocus) pane.tabPage.activePane = pane

                Component.onCompleted: {
                    if (pane.movedSession) {
                        // Already running: take it over (its settings are applied again, as
                        // the other window may have older ones).
                        view.adoptSession(pane.movedSession);
                        pane.movedSession = null;
                        window.initialize(session);
                        const profile = window.profileById(pane.profileId);
                        pane.profileId = profile.id;
                        window.applySettingsTo(view, profile, pane);
                        if (session.hasExited())
                            pane.handleTermination("");
                        return;
                    }
                    if (pane.sshInfo)
                        pane.sshInfo = Object.assign({}, pane.sshInfo, { startedAt: Date.now() });
                    window.initialize(session);
                    const profile = window.profileById(pane.profileId);
                    pane.profileId = profile.id;
                    window.applySettingsTo(view, profile, pane);
                    // Settings first, so the shell starts with the final size and options.
                    const command = pane.startCommand !== "" ? pane.startCommand : profile.command;
                    session.setStartup(command,
                                       window.startupDirectory(pane.directory, command, profile));
                }

                Connections {
                    target: view.session
                    function onTitleChanged() { pane.tabPage.updateTitle() }
                    function onExited() { pane.handleTermination("") }
                    function onSpawnFailed(error) { pane.handleTermination(error) }
                    function onActionRequested(action) { window.runAction(action, pane) }
                    function onBell() { window.ringBell(pane) }
                    function onCommandFinished(status, seconds) {
                        if (!settings.notifyCommands || seconds < settings.notifyCommandSeconds || !window.paneHidden(pane))
                            return;
                        const title = status > 0 ? "Command failed (exit status " + status + ")" : "Command finished";
                        window.notifyFrom(pane, title, "It ran for " + window.durationText(seconds) + ".");
                    }
                    function onScreenLinesChanged() { window.applyFixedSize(pane) }
                    function onPasteConfirmationRequested(lines) {
                        confirmDialog.ask("Paste " + lines + " Lines?",
                                          "The text has " + lines + " lines. Pasting it into a shell "
                                          + "may run several commands at once.",
                                          "Paste", "edit-paste",
                                          () => view.session.confirmPaste(true),
                                          () => view.session.confirmPaste(false));
                    }
                }

                // Watch initial SSH connection output for non-fatal warnings (zero cost on normal tabs
                // and disabled automatically after startup or once handled).
                Timer {
                    id: sshWarningCheckTimer
                    interval: 150
                    onTriggered: pane.checkLiveSshWarning()
                }
                Timer {
                    id: sshWarningWindowTimer
                    interval: 15000
                    running: pane.sshWarningWatching
                    onTriggered: pane.sshWarningChecked = true
                }
                Connections {
                    target: view.session
                    enabled: pane.sshWarningWatching
                    function onOutputReceived() {
                        if (!sshWarningCheckTimer.running)
                            sshWarningCheckTimer.start();
                    }
                }

                // Output, for activity and silence monitoring: only listened to while the tab
                // monitors one of them (no script runs per update otherwise).
                Connections {
                    target: view.session
                    enabled: pane.tabPage.monitorActivity || pane.tabPage.monitorSilence
                    function onOutputReceived() {
                        const page = pane.tabPage;
                        page.lastOutput = Date.now();
                        page.silenceArmed = true;
                        if (page.monitorActivity && !page.activityNotified && window.paneHidden(pane)) {
                            page.activityNotified = true;
                            window.notifyFrom(pane, "Activity", "New output.");
                        }
                    }
                }

                // Cursor blinking (runs only while focused, active, and enabled in the profile).
                Timer {
                    interval: 530
                    repeat: true
                    running: view.activeFocus && window.active && window.profileById(pane.profileId).cursorBlink
                    onTriggered: view.session.blinkTick()
                }

                // Images (Sixel, kitty graphics), over the text where programs placed them; they
                // scroll with it. Updated in place so scrolling doesn't destroy/recreate delegates.
                Item {
                    id: imageLayer
                    anchors.fill: parent
                    clip: true

                    ListModel { id: imageModel }

                    function syncImages() {
                        const list = window.parseJson(view.session.images, []);
                        while (imageModel.count > list.length)
                            imageModel.remove(imageModel.count - 1);
                        for (let i = 0; i < list.length; ++i) {
                            const item = {
                                imageId: Number(list[i].id),
                                xPos: Number(list[i].x),
                                yPos: Number(list[i].y),
                                wSize: Number(list[i].w),
                                hSize: Number(list[i].h)
                            };
                            if (i < imageModel.count)
                                imageModel.set(i, item);
                            else
                                imageModel.append(item);
                        }
                    }

                    Component.onCompleted: syncImages()
                    Connections {
                        target: view.session
                        function onImagesChanged() { imageLayer.syncImages() }
                    }

                    Repeater {
                        model: imageModel
                        delegate: Image {
                            required property int imageId
                            required property real xPos
                            required property real yPos
                            required property real wSize
                            required property real hSize
                            readonly property real dpr: window.screen ? window.screen.devicePixelRatio : 1
                            x: xPos
                            y: yPos
                            width: wSize
                            height: hSize
                            source: "image://terminal/" + imageId
                            sourceSize: Qt.size(Math.max(1, Math.round(wSize * dpr)),
                                                Math.max(1, Math.round(hSize * dpr)))
                            cache: false
                            fillMode: Image.Stretch
                            smooth: true
                        }
                    }
                }

                // Active IME composition (preedit) text positioned at the terminal cursor.
                Rectangle {
                    visible: view.preeditText !== ""
                    x: Math.max(0, Math.min(view.cursorRect.x, view.width - width))
                    y: Math.max(0, Math.min(view.cursorRect.y, view.height - height))
                    width: preeditLabel.implicitWidth + 8
                    height: Math.max(view.cursorRect.height, preeditLabel.implicitHeight + 4)
                    radius: 3
                    color: window.palette.base
                    border.width: 1
                    border.color: window.palette.highlight
                    z: 2

                    Label {
                        id: preeditLabel
                        anchors.centerIn: parent
                        text: view.preeditText
                        color: window.palette.text
                        font.underline: true
                    }
                }

                // With several panes in a tab, the inactive ones are slightly dimmed.
                Rectangle {
                    anchors.fill: parent
                    color: "black"
                    opacity: 0.18
                    visible: pane.tabPage.paneCount > 1 && pane.tabPage.activePane !== pane
                }

                // Drag and drop: files, links and text from other applications.
                DropArea {
                    id: dropArea
                    anchors.fill: parent
                    onEntered: drag => drag.accept(Qt.CopyAction)
                    onDropped: drop => {
                        pane.pasteDropped(drop.hasUrls ? drop.urls : [], drop.hasText ? drop.text : "");
                        drop.accept(Qt.CopyAction);
                    }
                }
                // While something is dragged over the terminal.
                Rectangle {
                    anchors.fill: parent
                    color: "transparent"
                    border.width: 2
                    border.color: view.palette.highlight
                    visible: dropArea.containsDrag
                }

                // Visual bell: a line around the terminal (the desktop's highlight color) that
                // shows for a moment, then fades out. The text inside is left alone.
                Rectangle {
                    id: bellFlashRect
                    anchors.fill: parent
                    color: "transparent"
                    border.width: 2
                    border.color: view.palette.highlight
                    opacity: 0
                    visible: opacity > 0

                    SequentialAnimation {
                        id: bellFlash
                        PropertyAction { target: bellFlashRect; property: "opacity"; value: 1 }
                        PauseAnimation { duration: 150 }
                        NumberAnimation {
                            target: bellFlashRect
                            property: "opacity"
                            to: 0
                            duration: 250
                            easing.type: Easing.InQuad
                        }
                    }
                }

                // The pointer near the right edge shows the scroll bar.
                Item {
                    anchors.top: parent.top
                    anchors.bottom: parent.bottom
                    anchors.right: parent.right
                    width: scrollBar.implicitWidth + 8
                    HoverHandler { id: edgeHover }
                }

                // The scroll bar floats over the right edge, so the terminal's width never changes.
                // Its backdrop is the window color: the window is transparent (for the background
                // opacity), and the style leaves parts of the bar unpainted.
                Rectangle {
                    id: scrollStrip
                    anchors.top: parent.top
                    anchors.bottom: parent.bottom
                    anchors.right: parent.right
                    width: scrollBar.implicitWidth
                    color: scrollBar.palette.window
                    // Only with scrollback, and while it's being used: scrolled up, just scrolled,
                    // pointer at the right edge, or dragging. Hidden, it doesn't take clicks.
                    readonly property bool wanted: view.session.historySize > 0
                        && (view.session.displayOffset > 0 || recentScroll.running || edgeHover.hovered
                            || scrollBar.hovered || scrollBar.pressed)
                    opacity: wanted ? 1 : 0
                    visible: opacity > 0
                    Behavior on opacity { NumberAnimation { duration: 150 } }

                    // Shown for a moment after each scroll.
                    Timer { id: recentScroll; interval: 1200 }
                    Connections {
                        target: view.session
                        function onDisplayOffsetChanged() { recentScroll.restart() }
                    }

                    ScrollBar {
                        id: scrollBar

                        // Total scrollable lines: history above the screen plus the screen itself.
                        readonly property int totalLines: view.session.historySize + view.session.screenLines

                        anchors.fill: parent
                        orientation: Qt.Vertical
                        policy: ScrollBar.AlwaysOn
                        minimumSize: 0.04

                        // `position` and `size` are set imperatively rather than bound: styles (e.g.
                        // KDE's arrow buttons and page clicks) assign `position` from JavaScript, which
                        // would silently break a binding, and a size change can clamp `position`.
                        // Any position change not made by syncFromSession() is user input.
                        property bool syncing: false

                        function syncFromSession() {
                            syncing = true;
                            size = totalLines > 0 ? view.session.screenLines / totalLines : 1;
                            stepSize = totalLines > 0 ? 1 / totalLines : 0;
                            position = totalLines > 0
                                       ? (view.session.historySize - view.session.displayOffset) / totalLines : 0;
                            syncing = false;
                        }

                        // Handle drag, track clicks, arrow buttons, middle-click jumps...
                        onPositionChanged: {
                            if (syncing)
                                return;
                            view.session.scrollToOffset(view.session.historySize - Math.round(position * totalLines));
                        }

                        Component.onCompleted: syncFromSession()

                        Connections {
                            target: view.session
                            function onHistorySizeChanged() { scrollBar.syncFromSession() }
                            function onScreenLinesChanged() { scrollBar.syncFromSession() }
                            function onDisplayOffsetChanged() { scrollBar.syncFromSession() }
                        }

                        // The wheel over the bar scrolls like over the terminal: notches times the
                        // profile's lines per step, or pixel-precise on touchpads.
                        WheelHandler {
                            acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
                            property real pending: 0
                            onWheel: event => {
                                // Touchpads scroll in phases; mouse wheels (even when reported as
                                // a touchpad) don't.
                                const precise = event.phase !== Qt.NoScrollPhase;
                                pending += precise && event.pixelDelta.y !== 0
                                           ? event.pixelDelta.y / 8
                                           : event.angleDelta.y / 120 * window.profileById(pane.profileId).wheelLines;
                                const lines = Math.trunc(pending);
                                pending -= lines;
                                if (lines !== 0)
                                    view.session.scrollToOffset(view.session.displayOffset + lines);
                            }
                        }
                    }
                }
            }

        }

        // Search bar (Ctrl+Shift+F). Up/Down or Shift+Enter/Enter move between matches.
        ToolBar {
            id: searchBar
            Layout.fillWidth: true
            position: ToolBar.Footer
            visible: pane.searchOpen

            // FluentWinUI3's footer ToolBar has no background image, and the window is transparent.
            Rectangle {
                parent: searchBar
                anchors.fill: parent
                z: -2
                color: window.palette.window
                visible: window.isFluentWinUI3
            }

            RowLayout {
                anchors.fill: parent
                spacing: 4

                TextField {
                    id: searchField
                    Layout.fillWidth: true
                    placeholderText: "Search — regular expression; lowercase ignores case"
                    font.family: "monospace"
                    onTextEdited: pane.searchStatus = view.session.setSearch(text)
                    Keys.onUpPressed: pane.findNext(true)
                    Keys.onDownPressed: pane.findNext(false)
                    Keys.onReturnPressed: event => pane.findNext((event.modifiers & Qt.ShiftModifier) !== 0)
                    Keys.onEnterPressed: event => pane.findNext((event.modifiers & Qt.ShiftModifier) !== 0)
                    Keys.onEscapePressed: pane.closeSearch()
                }

                ToolButton {
                    icon.name: "go-up"
                    text: "Previous Match"
                    display: AbstractButton.IconOnly
                    focusPolicy: Qt.NoFocus
                    enabled: pane.searchStatus === 1
                    onClicked: pane.findNext(true)
                    ToolTip.visible: hovered
                    ToolTip.delay: 600
                    ToolTip.text: "Previous match (Up, Shift+Enter)"
                }
                ToolButton {
                    icon.name: "go-down"
                    text: "Next Match"
                    display: AbstractButton.IconOnly
                    focusPolicy: Qt.NoFocus
                    enabled: pane.searchStatus === 1
                    onClicked: pane.findNext(false)
                    ToolTip.visible: hovered
                    ToolTip.delay: 600
                    ToolTip.text: "Next match (Down, Enter)"
                }

                Label {
                    Layout.minimumWidth: implicitWidth
                    opacity: 0.8
                    text: pane.searchStatus === 0 ? "No matches"
                        : pane.searchStatus === -1 ? "Invalid regular expression"
                        : ""
                }

                ToolButton {
                    icon.name: "dialog-close"
                    text: "Close Search"
                    display: AbstractButton.IconOnly
                    focusPolicy: Qt.NoFocus
                    onClicked: pane.closeSearch()
                    ToolTip.visible: hovered
                    ToolTip.delay: 600
                    ToolTip.text: "Close (Esc)"
                }
            }
        }
    }

    // --- SSH session manager: a panel beside the terminals, on the left or the right ----------
    // It slides in from its side (left to right on the left, right to left on the right) at the
    // speed set in Settings, or appears at once. The servers come from Tenebraetermy's own
    // ssh/config file (inside the application configuration directory) and from the list kept
    // here (src/ssh_hosts.rs).
    Item {
        id: sshPanel

        property bool open: false
        property bool resizing: false
        readonly property bool onRight: settings.sshPanelSide === "right"
        readonly property int fullWidth: Math.max(200, Math.min(settings.sshPanelWidth, window.width / 2))
        // The part on screen: the panel moves in from its side as this grows.
        property real shownWidth: open ? fullWidth : 0
        property var hosts: []
        property var folders: []
        property var savedUsers: []
        property var savedDomains: []
        property var collapsedFolders: ({})
        property bool dragActive: false
        property string dragKind: ""      // "host" | "folder"
        property string dragId: ""        // host.id or folderName
        property string dragLabel: ""
        property real dragY: 0
        property string dropMode: ""      // "into-folder" | "before" | "after" | "folder-slot"
        property string dropFolder: ""
        property int dropIndex: -1
        property int dropTargetRow: -1
        property real dropLineY: -1
        property int dropFolderSlot: -1
        property bool dropOnUngroupedBar: false
        property int dragScrollDir: 0
        readonly property string configPath: window.helperSession ? window.helperSession.sshConfigPath() : ""
        readonly property var searchBox: sshContentLoader.item ? sshContentLoader.item.searchBox : null
        readonly property var hostList: sshContentLoader.item ? sshContentLoader.item.hostList : null
        readonly property var ungroupedDropBar: sshContentLoader.item ? sshContentLoader.item.ungroupedDropBar : null

        // TerminalView handles shortcuts while a terminal has focus; when focus is inside the SSH
        // panel (e.g. searchBox or hostList) or elsewhere in the window, handle the toggle here.
        Shortcut {
            sequences: (window.shortcutMap["ssh-panel"] || []).filter(s => s)
            enabled: (!window.currentView || !window.currentView.activeFocus)
                     && !hostEditor.visible && !sshFolderDialog.visible && !confirmDialog.visible
                     && !renameDialog.visible && !window.settingsOpen
                     && !aboutDialogLoader.active
            context: Qt.WindowShortcut
            onActivated: sshPanel.toggle()
        }

        Behavior on shownWidth {
            enabled: settings.sshPanelAnimate && !sshPanel.resizing
            NumberAnimation { duration: settings.sshPanelDuration; easing.type: Easing.OutCubic }
        }

        // Placed with x rather than switching anchors: changing sides would briefly anchor both
        // edges, which stretches the panel and breaks its width.
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        x: onRight ? parent.width - width : 0
        width: Math.round(shownWidth)
        visible: shownWidth > 0
        clip: true

        function toggle() {
            open = !open;
            if (open) {
                sshContentLoader.active = true;
                load();
                if (searchBox)
                    searchBox.forceActiveFocus();
            } else if (window.currentView) {
                window.currentView.forceActiveFocus();
            }
        }

        function cleanDomain(domain) {
            const s = String(domain || "").trim().replace(/^\.+|\.+$/g, "");
            if (s === "" || s.startsWith("-") || /\s/.test(s))
                return "";
            return s;
        }

        function effectiveHost(host, domain) {
            const h = String(host || "").trim();
            const d = cleanDomain(domain);
            if (h === "" || d === "")
                return h;
            if (h.endsWith(".") || h.startsWith("[") || h.includes(":") || /^\d+(?:\.\d+){3}$/.test(h))
                return h;
            const hl = h.toLowerCase();
            const dl = d.toLowerCase();
            if (hl === dl || hl.endsWith("." + dl))
                return h;
            return h + "." + d;
        }

        function load() {
            const data = window.parseJson(window.helperSession.loadSshHosts(),
                                          { hosts: [], folders: [], savedUsers: [], savedDomains: [] });
            hosts = data.hosts || [];
            folders = data.folders || [];
            savedUsers = data.savedUsers || [];
            savedDomains = data.savedDomains || [];
            refresh();
        }

        property var filteredHosts: []

        function save(list, users, domains, folderList) {
            const payload = {
                hosts: list,
                folders: folderList !== undefined ? folderList : folders,
                savedUsers: users !== undefined ? users : savedUsers,
                savedDomains: domains !== undefined ? domains : savedDomains
            };
            const error = window.helperSession.saveSshHosts(JSON.stringify(payload));
            if (error !== "")
                confirmDialog.ask("Couldn't Save the Servers", error, "OK", "dialog-ok", null, null);
            load();
            WindowHub.announceSshHostsChanged(window);
        }

        function addSavedUser(user) {
            const u = String(user || "").trim();
            if (u === "" || u.startsWith("-") || savedUsers.includes(u))
                return;
            save(hosts, savedUsers.concat([u]), savedDomains, folders);
        }

        function removeSavedUser(user) {
            const u = String(user || "").trim();
            save(hosts, savedUsers.filter(x => x !== u), savedDomains, folders);
        }

        function addSavedDomain(domain) {
            const d = cleanDomain(domain);
            if (d === "" || savedDomains.some(x => x.toLowerCase() === d.toLowerCase()))
                return;
            save(hosts, savedUsers, savedDomains.concat([d]), folders);
        }

        function removeSavedDomain(domain) {
            const d = cleanDomain(domain).toLowerCase();
            save(hosts, savedUsers, savedDomains.filter(x => x.toLowerCase() !== d), folders);
        }

        function canonicalFolder(name) {
            const trimmed = String(name || "").trim();
            if (trimmed === "")
                return "";
            const found = folders.find(f => f.toLowerCase() === trimmed.toLowerCase());
            return found !== undefined ? found : trimmed;
        }

        function createFolder(name) {
            const trimmed = String(name || "").trim();
            if (trimmed === "" || folders.some(f => f.toLowerCase() === trimmed.toLowerCase()))
                return;
            save(hosts, savedUsers, savedDomains, folders.concat([trimmed]));
        }

        function renameFolder(oldName, newName) {
            const oldClean = String(oldName || "").trim();
            const newClean = String(newName || "").trim();
            if (oldClean === "" || newClean === "" || oldClean === newClean)
                return;
            const oldLow = oldClean.toLowerCase();
            const newLow = newClean.toLowerCase();
            const updatedHosts = hosts.map(h => {
                if (String(h.group || "").trim().toLowerCase() === oldLow)
                    return Object.assign({}, h, { group: newClean });
                return h;
            });
            const updatedFolders = [];
            for (let i = 0; i < folders.length; ++i) {
                const f = folders[i];
                const replaced = f.toLowerCase() === oldLow ? newClean : f;
                if (!updatedFolders.some(x => x.toLowerCase() === replaced.toLowerCase()))
                    updatedFolders.push(replaced);
            }
            if (!updatedFolders.some(x => x.toLowerCase() === newLow))
                updatedFolders.push(newClean);
            const nextCollapsed = Object.assign({}, collapsedFolders);
            if (nextCollapsed[oldClean]) {
                nextCollapsed[newClean] = true;
                delete nextCollapsed[oldClean];
                collapsedFolders = nextCollapsed;
            }
            save(updatedHosts, savedUsers, savedDomains, updatedFolders);
        }

        function deleteFolder(name) {
            const target = String(name || "").trim();
            if (target === "")
                return;
            const low = target.toLowerCase();
            const count = hosts.filter(h => String(h.group || "").trim().toLowerCase() === low).length;
            const msg = count > 0
                ? "Delete folder “" + target + "”? Its " + count + " server" + (count === 1 ? "" : "s") + " will be moved to Ungrouped."
                : "Delete empty folder “" + target + "”?";
            confirmDialog.ask("Delete Folder?", msg, "Delete", "edit-delete", () => {
                const updatedHosts = hosts.map(h => {
                    if (String(h.group || "").trim().toLowerCase() === low)
                        return Object.assign({}, h, { group: "" });
                    return h;
                });
                const updatedFolders = folders.filter(f => f.toLowerCase() !== low);
                const nextCollapsed = Object.assign({}, collapsedFolders);
                delete nextCollapsed[target];
                collapsedFolders = nextCollapsed;
                save(updatedHosts, savedUsers, savedDomains, updatedFolders);
            }, null);
        }

        function toggleFolder(folderName) {
            const next = Object.assign({}, collapsedFolders);
            next[folderName] = !next[folderName];
            collapsedFolders = next;
            refresh();
        }

        function sortHosts(arr) {
            return arr.slice().sort((a, b) => {
                const oa = (typeof a.order === "number" && isFinite(a.order)) ? a.order : 1e9;
                const ob = (typeof b.order === "number" && isFinite(b.order)) ? b.order : 1e9;
                if (oa !== ob)
                    return oa - ob;
                const na = String(a.name || "").toLowerCase();
                const nb = String(b.name || "").toLowerCase();
                return na < nb ? -1 : na > nb ? 1 : 0;
            });
        }

        // The list shown: ordered folders (collapsible) with ordered servers inside, then ungrouped.
        function refresh() {
            const words = (searchBox ? searchBox.text : "").toLowerCase().split(/\s+/).filter(w => w !== "");
            const searching = words.length > 0;
            const matching = hosts.filter(h => {
                const fullHost = effectiveHost(h.host, h.domain);
                const text = [h.name, h.host, h.domain, fullHost, h.user, h.description, h.group].join(" ").toLowerCase();
                return words.every(w => text.includes(w));
            });

            // Collect ordered folder names (explicit folders plus any referenced by matching hosts).
            const orderedFolders = folders.slice();
            for (let i = 0; i < matching.length; ++i) {
                const g = String(matching[i].group || "").trim();
                if (g !== "" && !orderedFolders.some(f => f.toLowerCase() === g.toLowerCase()))
                    orderedFolders.push(g);
            }

            const buckets = {};
            const ungrouped = [];
            for (let i = 0; i < matching.length; ++i) {
                const h = matching[i];
                const g = String(h.group || "").trim();
                if (g === "") {
                    ungrouped.push(h);
                } else {
                    const canon = orderedFolders.find(f => f.toLowerCase() === g.toLowerCase()) || g;
                    if (!buckets[canon])
                        buckets[canon] = [];
                    buckets[canon].push(h);
                }
            }

            const flatHosts = [];
            hostModel.clear();
            for (let fi = 0; fi < orderedFolders.length; ++fi) {
                const folder = orderedFolders[fi];
                const items = sortHosts(buckets[folder] || []);
                if (searching && items.length === 0)
                    continue;
                const collapsed = !searching && !!collapsedFolders[folder];
                hostModel.append({
                    rowKind: "folder",
                    folderName: folder,
                    hostIndex: -1,
                    name: folder,
                    itemCount: items.length,
                    collapsed: collapsed
                });
                if (!collapsed) {
                    for (let j = 0; j < items.length; ++j) {
                        const idx = flatHosts.length;
                        flatHosts.push(items[j]);
                        hostModel.append({
                            rowKind: "host",
                            folderName: folder,
                            hostIndex: idx,
                            name: String(items[j].name || ""),
                            itemCount: 0,
                            collapsed: false
                        });
                    }
                }
            }

            const sortedUngrouped = sortHosts(ungrouped);
            if (orderedFolders.length > 0 && sortedUngrouped.length > 0) {
                const collapsed = !searching && !!collapsedFolders[""];
                hostModel.append({
                    rowKind: "ungrouped",
                    folderName: "",
                    hostIndex: -1,
                    name: "Ungrouped",
                    itemCount: sortedUngrouped.length,
                    collapsed: collapsed
                });
                if (!collapsed) {
                    for (let j = 0; j < sortedUngrouped.length; ++j) {
                        const idx = flatHosts.length;
                        flatHosts.push(sortedUngrouped[j]);
                        hostModel.append({
                            rowKind: "host",
                            folderName: "",
                            hostIndex: idx,
                            name: String(sortedUngrouped[j].name || ""),
                            itemCount: 0,
                            collapsed: false
                        });
                    }
                }
            } else {
                for (let j = 0; j < sortedUngrouped.length; ++j) {
                    const idx = flatHosts.length;
                    flatHosts.push(sortedUngrouped[j]);
                    hostModel.append({
                        rowKind: "host",
                        folderName: "",
                        hostIndex: idx,
                        name: String(sortedUngrouped[j].name || ""),
                        itemCount: 0,
                        collapsed: false
                    });
                }
            }
            filteredHosts = flatHosts;
        }

        function beginDrag(kind, id, label, listY) {
            dragKind = kind;
            dragId = id;
            dragLabel = label;
            dragActive = true;
            updateDrag(listY);
        }

        function cancelDrag() {
            dragScrollTimer.stop();
            dragScrollDir = 0;
            dragActive = false;
            dragKind = "";
            dragId = "";
            dragLabel = "";
            dropMode = "";
            dropFolder = "";
            dropIndex = -1;
            dropTargetRow = -1;
            dropLineY = -1;
            dropFolderSlot = -1;
            dropOnUngroupedBar = false;
        }

        function updateDrag(listY) {
            if (!dragActive || !hostList)
                return;
            dragY = listY;
            if (listY < 28 && hostList.contentY > 0) {
                dragScrollDir = -1;
                if (!dragScrollTimer.running)
                    dragScrollTimer.start();
            } else if (listY > hostList.height - 28 && hostList.contentY + hostList.height < hostList.contentHeight) {
                dragScrollDir = 1;
                if (!dragScrollTimer.running)
                    dragScrollTimer.start();
            } else {
                dragScrollDir = 0;
                dragScrollTimer.stop();
            }

            dropMode = "";
            dropFolder = "";
            dropIndex = -1;
            dropTargetRow = -1;
            dropLineY = -1;
            dropFolderSlot = -1;
            dropOnUngroupedBar = false;

            // Dropping a server onto the bottom "Move to Ungrouped" bar.
            if (dragKind === "host" && ungroupedDropBar && ungroupedDropBar.visible && listY >= hostList.height) {
                dropMode = "into-folder";
                dropFolder = "";
                dropOnUngroupedBar = true;
                return;
            }

            const cy = Math.max(0, listY + hostList.contentY);

            if (dragKind === "folder") {
                // Collect folder header positions and snap to the nearest slot between folders.
                const slots = [];
                for (let i = 0; i < hostModel.count; ++i) {
                    const row = hostModel.get(i);
                    if (row.rowKind !== "folder")
                        continue;
                    const item = hostList.itemAtIndex(i);
                    if (!item)
                        continue;
                    slots.push({
                        folderIdx: folders.findIndex(f => f.toLowerCase() === row.folderName.toLowerCase()),
                        y: item.y,
                        mid: item.y + item.height / 2,
                        bottom: item.y + item.height
                    });
                }
                if (slots.length === 0)
                    return;
                let targetSlot = folders.length;
                let lineY = slots[slots.length - 1].bottom - hostList.contentY;
                for (let s = 0; s < slots.length; ++s) {
                    if (cy < slots[s].mid) {
                        targetSlot = slots[s].folderIdx;
                        lineY = slots[s].y - hostList.contentY;
                        break;
                    }
                }
                dropMode = "folder-slot";
                dropFolderSlot = targetSlot;
                dropLineY = Math.max(0, Math.min(hostList.height - 2, lineY));
                return;
            }

            // Dragging a host entry: drop onto a folder/ungrouped header or before/after a host row.
            const idx = hostList.indexAt(hostList.width / 2, cy);
            if (idx < 0) {
                if (hostModel.count === 0)
                    return;
                const lastIdx = hostModel.count - 1;
                const lastRow = hostModel.get(lastIdx);
                const lastItem = hostList.itemAtIndex(lastIdx);
                if (lastRow.rowKind === "folder" || lastRow.rowKind === "ungrouped") {
                    dropMode = "into-folder";
                    dropFolder = lastRow.folderName;
                    dropTargetRow = lastIdx;
                } else {
                    dropMode = "after";
                    dropIndex = lastIdx;
                    dropFolder = lastRow.folderName;
                    dropLineY = lastItem ? Math.min(hostList.height - 2, lastItem.y + lastItem.height - hostList.contentY) : -1;
                }
                return;
            }

            const row = hostModel.get(idx);
            const item = hostList.itemAtIndex(idx);
            if (!item)
                return;

            if (row.rowKind === "folder" || row.rowKind === "ungrouped") {
                dropMode = "into-folder";
                dropFolder = row.folderName;
                dropTargetRow = idx;
                return;
            }

            const relY = (cy - item.y) / Math.max(1, item.height);
            dropFolder = row.folderName;
            dropIndex = idx;
            if (relY < 0.5) {
                dropMode = "before";
                dropLineY = Math.max(0, item.y - hostList.contentY);
            } else {
                dropMode = "after";
                dropLineY = Math.min(hostList.height - 2, item.y + item.height - hostList.contentY);
            }
        }

        function finishDrag() {
            const kind = dragKind;
            const id = dragId;
            const mode = dropMode;
            const targetFolder = dropFolder;
            const targetIndex = dropIndex;
            const folderSlot = dropFolderSlot;
            cancelDrag();

            if (kind === "folder" && mode === "folder-slot" && folderSlot >= 0) {
                const from = folders.findIndex(f => f.toLowerCase() === id.toLowerCase());
                if (from < 0)
                    return;
                let to = folderSlot;
                if (to === from || to === from + 1)
                    return;
                const nextFolders = folders.slice();
                const moved = nextFolders.splice(from, 1)[0];
                if (to > from)
                    to -= 1;
                nextFolders.splice(to, 0, moved);
                save(hosts, savedUsers, savedDomains, nextFolders);
                return;
            }

            if (kind !== "host" || mode === "")
                return;

            const dragged = hosts.find(h => h.id === id);
            if (!dragged)
                return;
            const oldFolder = canonicalFolder(dragged.group || "");
            const destFolder = canonicalFolder(targetFolder);

            let refId = "";
            if ((mode === "before" || mode === "after") && targetIndex >= 0 && targetIndex < hostModel.count) {
                const refRow = hostModel.get(targetIndex);
                if (refRow.rowKind === "host" && refRow.hostIndex >= 0 && refRow.hostIndex < filteredHosts.length)
                    refId = filteredHosts[refRow.hostIndex].id;
            }
            if (refId === id && oldFolder.toLowerCase() === destFolder.toLowerCase())
                return;

            const destLow = destFolder.toLowerCase();
            const oldLow = oldFolder.toLowerCase();
            const destList = sortHosts(hosts.filter(h =>
                h.id !== id && canonicalFolder(h.group || "").toLowerCase() === destLow
            ));

            let insertPos = destList.length;
            if (refId !== "") {
                const refPos = destList.findIndex(h => h.id === refId);
                if (refPos >= 0)
                    insertPos = mode === "before" ? refPos : refPos + 1;
            }

            const movedHost = Object.assign({}, dragged, { group: destFolder });
            destList.splice(insertPos, 0, movedHost);

            const orderById = {};
            const groupById = {};
            for (let i = 0; i < destList.length; ++i) {
                orderById[destList[i].id] = i;
                groupById[destList[i].id] = destFolder;
            }
            if (oldLow !== destLow) {
                const srcList = sortHosts(hosts.filter(h =>
                    h.id !== id && canonicalFolder(h.group || "").toLowerCase() === oldLow
                ));
                for (let i = 0; i < srcList.length; ++i)
                    orderById[srcList[i].id] = i;
            }

            const updatedHosts = hosts.map(h => {
                if (orderById[h.id] === undefined)
                    return h;
                const patch = { order: orderById[h.id] };
                if (groupById[h.id] !== undefined)
                    patch.group = groupById[h.id];
                return Object.assign({}, h, patch);
            });

            // Auto-expand the destination folder when dropping into a collapsed folder.
            if (mode === "into-folder" && collapsedFolders[destFolder]) {
                const nextCollapsed = Object.assign({}, collapsedFolders);
                nextCollapsed[destFolder] = false;
                collapsedFolders = nextCollapsed;
            }

            save(updatedHosts, savedUsers, savedDomains, folders);
        }

        Timer {
            id: dragScrollTimer
            interval: 30
            repeat: true
            onTriggered: {
                if (!sshPanel.dragActive || sshPanel.dragScrollDir === 0 || !sshPanel.hostList) {
                    stop();
                    return;
                }
                const list = sshPanel.hostList;
                const maxY = Math.max(0, list.contentHeight - list.height);
                const nextY = Math.max(0, Math.min(maxY, list.contentY + sshPanel.dragScrollDir * 8));
                if (nextY === list.contentY) {
                    stop();
                    return;
                }
                list.contentY = nextY;
                sshPanel.updateDrag(sshPanel.dragY);
            }
        }

        function subtitle(h) {
            const addr = h.fromSshConfig ? h.host : effectiveHost(h.host, h.domain);
            let text = (h.user ? h.user + "@" : "") + addr + (h.port && h.port !== 22 ? ":" + h.port : "");
            return h.fromSshConfig ? text + " · ssh config" : text;
        }

        function commandForHost(h) {
            const profileId = window.profiles.some(p => p.id === h.profile) ? h.profile : "";
            const profile = window.profileById(profileId || window.defaultProfileId);
            const profileCmd = profile ? (profile.command || "") : "";
            return {
                command: window.helperSession.sshCommandForProfile(JSON.stringify(h), profileCmd),
                profileId: profileId,
                profileCmd: profileCmd,
                isWsl: window.helperSession.isWslProfile(profileCmd)
            };
        }

        function saveWarningChoice(hostId, choice) {
            if (!hostId)
                return;
            const list = window.parseJson(window.helperSession.loadSshHosts(), { hosts: [] }).hosts || [];
            let changed = false;
            for (let i = 0; i < list.length; ++i) {
                if (list[i].id === hostId) {
                    list[i].allowWarnings = choice;
                    delete list[i].allowNonPostQuantum;
                    changed = true;
                    break;
                }
            }
            if (!changed)
                return;
            const error = window.helperSession.saveSshHosts(JSON.stringify({ hosts: list }));
            if (error !== "")
                confirmDialog.showAlert("Couldn't Save the Servers", error, "OK", "dialog-ok", null);
            if (open)
                load();
            WindowHub.announceSshHostsChanged(window);
        }

        // Open a server: "tab", "split" (beside the focused pane) or "window".
        function connect(h, where) {
            const info = commandForHost(h);
            if (info.command === "") {
                confirmDialog.showAlert(
                    "SSH Connection Failed",
                    "Could not build an SSH command for “" + (h.name || h.host || "server")
                    + "”. Check that the host address is valid.",
                    "Close", "dialog-close", null);
                return;
            }
            const resolvedHost = h.fromSshConfig ? (h.host || h.name || "") : effectiveHost(h.host, h.domain);
            const sshInfo = {
                id: h.id || "",
                name: h.name || resolvedHost || "",
                host: resolvedHost || h.name || "",
                isWsl: info.isWsl,
                profileCmd: info.profileCmd,
                allowWarnings: h.allowWarnings || h.allowNonPostQuantum || "",
                hostObj: Object.assign({}, h),
                startedAt: Date.now()
            };
            if (where === "split" && window.currentPane) {
                window.splitPane(window.currentPane, Qt.Horizontal, "", info.profileId, null, info.command, sshInfo);
            } else if (where === "window") {
                const targetProfile = window.profileById(info.profileId);
                if (Qt.platform.os === "windows" && targetProfile.runAsAdmin && !window.isElevated) {
                    WindowHub.launchElevated(targetProfile.id, "", info.command, window);
                    return;
                }
                WindowHub.openWindow({
                    startTabs: [{
                        tree: { directory: "", profile: info.profileId, command: info.command, sshInfo: sshInfo }
                    }],
                    startWidth: window.width, startHeight: window.height
                });
            } else {
                window.newTab(info.profileId, "", null, info.command, sshInfo);
            }
        }

        function remove(h) {
            confirmDialog.ask("Remove Server?", "Remove “" + h.name + "” from the list?", "Remove", "edit-delete",
                              () => sshPanel.save(sshPanel.hosts.filter(x => x.id !== h.id)), null);
        }

        ListModel { id: hostModel }

        // The panel's content keeps its full width and moves with the visible part. Loaded lazily
        // the first time the SSH panel opens so startup skips constructing its ListView/controls.
        Loader {
            id: sshContentLoader
            anchors.fill: parent
            active: sshPanel.open || sshPanel.shownWidth > 0
            sourceComponent: Pane {
                id: sshContent
                readonly property alias searchBox: searchBoxField
                readonly property alias hostList: hostListView
                readonly property alias ungroupedDropBar: ungroupedDropBarItem
                x: sshPanel.onRight ? 0 : sshPanel.shownWidth - sshPanel.fullWidth
                width: sshPanel.fullWidth
                height: parent ? parent.height : sshPanel.height
                padding: 6

            ColumnLayout {
                anchors.fill: parent
                spacing: 6

                RowLayout {
                    Layout.fillWidth: true
                    Label {
                        Layout.fillWidth: true
                        text: "SSH Sessions"
                        font.bold: true
                        elide: Text.ElideRight
                    }
                    ToolButton {
                        icon.name: "list-add"
                        text: "Add Server…"
                        display: AbstractButton.IconOnly
                        focusPolicy: Qt.NoFocus
                        onClicked: hostEditor.edit(null)
                        ToolTip.visible: hovered
                        ToolTip.delay: 600
                        ToolTip.text: text
                    }
                    ToolButton {
                        icon.name: "document-open-folder"
                        text: "New Folder…"
                        display: AbstractButton.IconOnly
                        focusPolicy: Qt.NoFocus
                        onClicked: sshFolderDialog.askCreate()
                        ToolTip.visible: hovered
                        ToolTip.delay: 600
                        ToolTip.text: text
                    }
                    ToolButton {
                        icon.name: "view-refresh"
                        text: "Reload"
                        display: AbstractButton.IconOnly
                        focusPolicy: Qt.NoFocus
                        onClicked: sshPanel.load()
                        ToolTip.visible: hovered
                        ToolTip.delay: 600
                        ToolTip.text: "Reload (also Tenebraetermy's ssh/config)"
                    }
                    ToolButton {
                        icon.name: "dialog-close"
                        text: "Close Panel"
                        display: AbstractButton.IconOnly
                        focusPolicy: Qt.NoFocus
                        onClicked: sshPanel.toggle()
                        ToolTip.visible: hovered
                        ToolTip.delay: 600
                        ToolTip.text: window.tooltipWithShortcut("Close", "ssh-panel")
                    }
                }

                TextField {
                    id: searchBoxField
                    Layout.fillWidth: true
                    placeholderText: "Search servers…"
                    onTextChanged: sshPanel.refresh()
                    Keys.onDownPressed: { hostListView.forceActiveFocus(); hostListView.currentIndex = Math.max(0, hostListView.currentIndex); }
                    Keys.onReturnPressed: if (sshPanel.filteredHosts.length > 0) sshPanel.connect(sshPanel.filteredHosts[0], "tab")
                    Keys.onEnterPressed: if (sshPanel.filteredHosts.length > 0) sshPanel.connect(sshPanel.filteredHosts[0], "tab")
                    Keys.onEscapePressed: sshPanel.toggle()
                }

                ListView {
                    id: hostListView
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true
                    model: hostModel
                    keyNavigationEnabled: true
                    interactive: !sshPanel.dragActive
                    ScrollBar.vertical: ScrollBar {}
                    Keys.onReturnPressed: {
                        if (currentIndex >= 0 && currentIndex < hostModel.count) {
                            const row = hostModel.get(currentIndex);
                            if (row.rowKind === "host" && row.hostIndex >= 0)
                                sshPanel.connect(sshPanel.filteredHosts[row.hostIndex], "tab");
                            else
                                sshPanel.toggleFolder(row.folderName);
                        }
                    }
                    Keys.onEnterPressed: {
                        if (currentIndex >= 0 && currentIndex < hostModel.count) {
                            const row = hostModel.get(currentIndex);
                            if (row.rowKind === "host" && row.hostIndex >= 0)
                                sshPanel.connect(sshPanel.filteredHosts[row.hostIndex], "tab");
                            else
                                sshPanel.toggleFolder(row.folderName);
                        }
                    }
                    Keys.onEscapePressed: {
                        if (sshPanel.dragActive)
                            sshPanel.cancelDrag();
                        else
                            sshPanel.toggle();
                    }

                    delegate: ItemDelegate {
                        id: hostRow
                        required property int index
                        required property string rowKind
                        required property string folderName
                        required property int hostIndex
                        required property string name
                        required property int itemCount
                        required property bool collapsed
                        readonly property bool isFolderHeader: rowKind === "folder" || rowKind === "ungrouped"
                        readonly property var server: (rowKind === "host" && hostIndex >= 0)
                            ? (sshPanel.filteredHosts[hostIndex] || ({ name: "", host: "", description: "" }))
                            : ({ name: "", host: "", description: "" })
                        readonly property bool isDraggedItem: sshPanel.dragActive && (
                            (sshPanel.dragKind === "host" && rowKind === "host" && server.id === sshPanel.dragId)
                            || (sshPanel.dragKind === "folder" && rowKind === "folder" && folderName === sshPanel.dragId)
                        )
                        readonly property bool isFolderDropTarget: sshPanel.dragActive
                            && sshPanel.dropMode === "into-folder"
                            && sshPanel.dropTargetRow === index

                        width: ListView.view.width
                        highlighted: ListView.isCurrentItem && !isFolderHeader
                        focusPolicy: Qt.NoFocus
                        opacity: isDraggedItem ? 0.35 : 1.0
                        leftPadding: (!isFolderHeader && folderName !== "") ? 22 : 8
                        rightPadding: 8
                        topPadding: isFolderHeader ? 6 : 5
                        bottomPadding: isFolderHeader ? 6 : 5

                        Rectangle {
                            anchors.fill: parent
                            radius: 4
                            visible: hostRow.isFolderDropTarget
                            color: Qt.rgba(palette.highlight.r, palette.highlight.g, palette.highlight.b, 0.22)
                            border.width: 1
                            border.color: palette.highlight
                        }

                        contentItem: Loader {
                            sourceComponent: hostRow.isFolderHeader ? folderRowContent : hostRowContent
                        }

                        Component {
                            id: folderRowContent
                            RowLayout {
                                spacing: 6
                                Label {
                                    text: hostRow.collapsed ? "▸" : "▾"
                                    opacity: 0.75
                                    font.bold: true
                                }
                                Label {
                                    Layout.fillWidth: true
                                    text: hostRow.name
                                    font.bold: true
                                    elide: Text.ElideRight
                                    opacity: hostRow.rowKind === "ungrouped" ? 0.72 : 0.92
                                }
                                Label {
                                    text: String(hostRow.itemCount)
                                    opacity: 0.55
                                    font.pointSize: Math.max(6, Qt.application.font.pointSize - 1)
                                }
                            }
                        }

                        Component {
                            id: hostRowContent
                            ColumnLayout {
                                spacing: 0
                                Label {
                                    Layout.fillWidth: true
                                    text: hostRow.server.name
                                    elide: Text.ElideRight
                                }
                                Label {
                                    Layout.fillWidth: true
                                    text: sshPanel.subtitle(hostRow.server)
                                    elide: Text.ElideRight
                                    opacity: 0.7
                                    font.pointSize: Math.max(6, Qt.application.font.pointSize - 1)
                                }
                            }
                        }

                        ToolTip.visible: !sshPanel.dragActive && hovered && !isFolderHeader
                                         && hostRow.server.description !== undefined
                                         && hostRow.server.description !== ""
                        ToolTip.delay: 600
                        ToolTip.text: hostRow.server.description || ""

                        MouseArea {
                            anchors.fill: parent
                            acceptedButtons: Qt.LeftButton | Qt.RightButton
                            cursorShape: sshPanel.dragActive ? Qt.ClosedHandCursor : Qt.ArrowCursor
                            property real pressX: 0
                            property real pressY: 0
                            property bool canDrag: false

                            onPressed: mouse => {
                                if (mouse.button === Qt.RightButton) {
                                    hostListView.currentIndex = hostRow.index;
                                    if (hostRow.rowKind === "host") {
                                        hostMenu.host = hostRow.server;
                                        hostMenu.popup(hostRow, mouse.x, mouse.y);
                                    } else if (hostRow.rowKind === "folder") {
                                        folderMenu.folderName = hostRow.folderName;
                                        folderMenu.popup(hostRow, mouse.x, mouse.y);
                                    }
                                    return;
                                }
                                const pt = mapToItem(hostListView, mouse.x, mouse.y);
                                pressX = pt.x;
                                pressY = pt.y;
                                canDrag = searchBoxField.text.trim() === ""
                                          && (hostRow.rowKind === "host" || hostRow.rowKind === "folder");
                            }

                            onPositionChanged: mouse => {
                                if (!canDrag || !(mouse.buttons & Qt.LeftButton))
                                    return;
                                const pt = mapToItem(hostListView, mouse.x, mouse.y);
                                if (!sshPanel.dragActive) {
                                    if (Math.hypot(pt.x - pressX, pt.y - pressY) >= 6) {
                                        const id = hostRow.rowKind === "host" ? hostRow.server.id : hostRow.folderName;
                                        sshPanel.beginDrag(hostRow.rowKind, id, hostRow.name, pt.y);
                                    }
                                } else {
                                    sshPanel.updateDrag(pt.y);
                                }
                            }

                            onReleased: mouse => {
                                canDrag = false;
                                if (sshPanel.dragActive) {
                                    sshPanel.finishDrag();
                                    return;
                                }
                                if (mouse.button !== Qt.LeftButton)
                                    return;
                                if (hostRow.isFolderHeader) {
                                    sshPanel.toggleFolder(hostRow.folderName);
                                } else {
                                    hostListView.currentIndex = hostRow.index;
                                }
                            }

                            onDoubleClicked: mouse => {
                                if (mouse.button === Qt.LeftButton && hostRow.rowKind === "host" && !sshPanel.dragActive)
                                    sshPanel.connect(hostRow.server, "tab");
                            }

                            onCanceled: {
                                canDrag = false;
                                if (sshPanel.dragActive)
                                    sshPanel.cancelDrag();
                            }
                        }
                    }

                    // Crisp 2 px insertion line during drag-and-drop reordering.
                    Rectangle {
                        z: 10
                        visible: sshPanel.dragActive && sshPanel.dropLineY >= 0
                        x: 6
                        y: Math.max(0, sshPanel.dropLineY - 1)
                        width: parent.width - 12
                        height: 2
                        radius: 1
                        color: palette.highlight
                    }

                    // Floating preview pill tracking the dragged server or folder.
                    Rectangle {
                        z: 11
                        visible: sshPanel.dragActive
                        x: 10
                        y: Math.max(4, Math.min(parent.height - height - 4, sshPanel.dragY - height / 2))
                        width: Math.min(parent.width - 20, dragGhostLabel.implicitWidth + 24)
                        height: dragGhostLabel.implicitHeight + 10
                        radius: 4
                        color: palette.window
                        border.width: 1
                        border.color: palette.highlight
                        opacity: 0.92
                        Label {
                            id: dragGhostLabel
                            anchors.centerIn: parent
                            text: (sshPanel.dragKind === "folder" ? "Folder: " : "") + sshPanel.dragLabel
                            font.bold: sshPanel.dragKind === "folder"
                            elide: Text.ElideRight
                        }
                    }

                    Label {
                        anchors.fill: parent
                        anchors.margins: 12
                        visible: hostModel.count === 0
                        horizontalAlignment: Text.AlignHCenter
                        verticalAlignment: Text.AlignVCenter
                        wrapMode: Text.Wrap
                        opacity: 0.7
                        text: (sshPanel.hosts.length === 0 && sshPanel.folders.length === 0)
                              ? "No servers yet. Add one with +, create a folder, or edit " + sshPanel.configPath + "."
                              : "No servers match."
                    }
                }

                // Shown only while dragging a server out of a folder when folders exist.
                Rectangle {
                    id: ungroupedDropBarItem
                    Layout.fillWidth: true
                    Layout.preferredHeight: visible ? 28 : 0
                    visible: sshPanel.dragActive && sshPanel.dragKind === "host" && sshPanel.folders.length > 0
                    radius: 4
                    color: sshPanel.dropOnUngroupedBar
                           ? Qt.rgba(palette.highlight.r, palette.highlight.g, palette.highlight.b, 0.25)
                           : Qt.rgba(palette.mid.r, palette.mid.g, palette.mid.b, 0.12)
                    border.width: 1
                    border.color: sshPanel.dropOnUngroupedBar ? palette.highlight : palette.mid
                    Label {
                        anchors.centerIn: parent
                        text: "Drop here to move to Ungrouped"
                        opacity: sshPanel.dropOnUngroupedBar ? 1.0 : 0.75
                        font.pointSize: Math.max(6, Qt.application.font.pointSize - 1)
                    }
                }

                Label {
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    opacity: 0.6
                    font.pointSize: Math.max(6, Qt.application.font.pointSize - 1)
                    text: "Double-click or Enter opens; drag to reorder or move between folders; right-click for more."
                }
            }
        }
        }

        // The border toward the terminals; drag it to resize the panel.
        Rectangle {
            x: sshPanel.onRight ? 0 : parent.width - 1
            width: 1
            height: parent.height
            color: palette.mid
        }
        MouseArea {
            x: sshPanel.onRight ? 0 : parent.width - 5
            width: 5
            height: parent.height
            cursorShape: Qt.SplitHCursor
            property real startX: 0
            onPressed: mouse => { startX = mapToItem(window.contentItem, mouse.x, 0).x; sshPanel.resizing = true; }
            onReleased: sshPanel.resizing = false
            onPositionChanged: mouse => {
                const x = mapToItem(window.contentItem, mouse.x, 0).x;
                const delta = sshPanel.onRight ? startX - x : x - startX;
                startX = x;
                settings.sshPanelWidth = Math.round(Math.max(200, Math.min(window.width / 2, sshPanel.fullWidth + delta)));
            }
        }
    }

    Menu {
        Component.onCompleted: window.usePlainPopupBackground(this)
        id: hostMenu
        property var host: ({})
        onAboutToShow: window.fitMenuWidth(this)
        MenuItem {
            text: "Open in New &Tab"
            icon.name: "tab-new"
            onTriggered: sshPanel.connect(hostMenu.host, "tab")
        }
        MenuItem {
            text: "Open in &Split"
            icon.name: "view-split-left-right"
            enabled: window.currentPane !== null
            onTriggered: sshPanel.connect(hostMenu.host, "split")
        }
        MenuItem {
            text: "Open in New &Window"
            icon.name: "window-new"
            onTriggered: sshPanel.connect(hostMenu.host, "window")
        }
        MenuSeparator {}
        MenuItem {
            text: "&Edit…"
            icon.name: "document-edit"
            onTriggered: hostEditor.edit(hostMenu.host)
        }
        MenuItem {
            text: "&Duplicate…"
            icon.name: "edit-copy"
            onTriggered: {
                const copy = Object.assign({}, hostMenu.host, { name: hostMenu.host.name + " (copy)" });
                delete copy.id;
                delete copy.fromSshConfig;
                hostEditor.edit(copy, true);
            }
        }
        MenuItem {
            text: "&Copy SSH Command"
            icon.name: "edit-copy"
            onTriggered: window.helperSession.copyText(sshPanel.commandForHost(hostMenu.host).command)
        }
        MenuSeparator {}
        MenuItem {
            text: "&Remove"
            icon.name: "edit-delete"
            // Tenebraetermy ssh/config entries are changed in that file.
            enabled: !hostMenu.host.fromSshConfig
            onTriggered: sshPanel.remove(hostMenu.host)
        }
    }

    Menu {
        Component.onCompleted: window.usePlainPopupBackground(this)
        id: folderMenu
        property string folderName: ""
        onAboutToShow: window.fitMenuWidth(this)
        MenuItem {
            text: "&Add Server Here…"
            icon.name: "list-add"
            onTriggered: hostEditor.edit({ group: folderMenu.folderName }, true)
        }
        MenuItem {
            text: "&Rename Folder…"
            icon.name: "edit-rename"
            onTriggered: sshFolderDialog.askRename(folderMenu.folderName)
        }
        MenuSeparator {}
        MenuItem {
            text: "&Delete Folder"
            icon.name: "edit-delete"
            onTriggered: sshPanel.deleteFolder(folderMenu.folderName)
        }
    }

    // Lazy SSH folder create/rename dialog.
    QtObject {
        id: sshFolderDialog
        readonly property bool visible: sshFolderDialogLoader.item ? sshFolderDialogLoader.item.visible : false
        function askCreate() {
            sshFolderDialogLoader.active = true;
            sshFolderDialogLoader.item.askCreate();
        }
        function askRename(name) {
            sshFolderDialogLoader.active = true;
            sshFolderDialogLoader.item.askRename(name);
        }
    }
    Loader {
        id: sshFolderDialogLoader
        active: false
        sourceComponent: Dialog {
            id: folderDialogItem
            property string renamingFolder: ""

            function askCreate() {
                renamingFolder = "";
                folderNameField.text = "";
                open();
                folderNameField.forceActiveFocus();
            }

            function askRename(name) {
                renamingFolder = name;
                folderNameField.text = name;
                open();
                folderNameField.forceActiveFocus();
                folderNameField.selectAll();
            }

            title: renamingFolder === "" ? "New Folder" : "Rename Folder"
            parent: Overlay.overlay
            anchors.centerIn: parent
            width: Math.min(400, window.width - 40)
            modal: true
            standardButtons: Dialog.Ok | Dialog.Cancel

            onOpened: standardButton(Dialog.Ok).enabled = Qt.binding(() => folderNameField.text.trim() !== "")
            onAccepted: {
                const name = folderNameField.text.trim();
                if (name === "")
                    return;
                if (renamingFolder === "")
                    sshPanel.createFolder(name);
                else
                    sshPanel.renameFolder(renamingFolder, name);
            }
            onClosed: if (sshPanel.open && sshPanel.searchBox) sshPanel.searchBox.forceActiveFocus()

            ColumnLayout {
                anchors.fill: parent
                spacing: 6
                Label {
                    text: "Folder name:"
                }
                TextField {
                    id: folderNameField
                    Layout.fillWidth: true
                    placeholderText: "e.g. Production, Home Lab"
                    onAccepted: if (text.trim() !== "") folderDialogItem.accept()
                }
            }
        }
    }

    // Add or edit a server (loaded lazily on first use). Servers from Tenebraetermy's ssh/config
    // only get their notes edited here.
    QtObject {
        id: hostEditor
        readonly property bool visible: hostEditorLoader.item ? hostEditorLoader.item.visible : false
        function edit(h, copy) {
            hostEditorLoader.active = true;
            hostEditorLoader.item.edit(h, copy);
        }
    }
    Loader {
        id: hostEditorLoader
        active: false
        sourceComponent: Dialog {
            id: editorDialog
            property var original: null
            property bool isNew: true
            property var sshProfiles: []
            readonly property bool fromConfig: original !== null && original.fromSshConfig === true

            title: isNew ? "Add Server" : "Edit Server"
            parent: Overlay.overlay
            modal: true
            anchors.centerIn: parent
            width: Math.min(520, window.width - 40)
            height: Math.min(implicitHeight, Math.max(200, window.height - 40))
            standardButtons: Dialog.Save | Dialog.Cancel

            function edit(h, copy) {
                original = h;
                isNew = h === null || copy === true;
                const v = h || {};
                hostNameField.text = v.name || "";
                hostField.text = v.host || "";
                domainField.text = v.domain || "";
                userField.text = v.user || "";
                portBox.value = v.port || 22;
                keyField.text = v.identityFile || "";
                jumpField.text = v.jump || "";
                groupField.text = v.group || "";
                descriptionField.text = v.description || "";
                sshProfiles = window.profiles.filter(p => window.helperSession.profileSupportsSsh(p.command || ""));
                const profileIndex = sshProfiles.findIndex(p => p.id === v.profile);
                profileBox.currentIndex = profileIndex + 1;
                const warnPolicy = v.allowWarnings || v.allowNonPostQuantum || "";
                warningPolicyBox.currentIndex = warnPolicy === "allow" ? 1
                                              : warnPolicy === "deny" ? 2 : 0;
                open();
                (fromConfig ? groupField : hostNameField).forceActiveFocus();
            }

            onOpened: standardButton(Dialog.Save).enabled = Qt.binding(() => hostField.text.trim() !== "")
            onAccepted: {
                const warnPolicies = ["", "allow", "deny"];
                const entry = Object.assign({}, isNew ? {} : original, {
                    name: hostNameField.text.trim() || hostField.text.trim(),
                    host: hostField.text.trim(),
                    domain: sshPanel.cleanDomain(domainField.text),
                    user: userField.text.trim(),
                    port: portBox.value,
                    identityFile: keyField.text.trim(),
                    jump: jumpField.text.trim(),
                    group: sshPanel.canonicalFolder(groupField.text),
                    description: descriptionField.text.trim(),
                    profile: profileBox.currentIndex > 0 ? editorDialog.sshProfiles[profileBox.currentIndex - 1].id : "",
                    allowWarnings: warnPolicies[warningPolicyBox.currentIndex] || ""
                });
                delete entry.allowNonPostQuantum;
                if (isNew) {
                    entry.id = "host-" + Date.now().toString(36);
                    delete entry.fromSshConfig;
                }
                const list = sshPanel.hosts.filter(x => isNew || x.id !== entry.id);
                list.push(entry);
                sshPanel.save(list);
            }
            onClosed: if (sshPanel.open && sshPanel.searchBox) sshPanel.searchBox.forceActiveFocus()

            ScrollView {
                id: hostEditorScroll
                anchors.fill: parent
                clip: true
                contentWidth: availableWidth
                implicitHeight: hostEditorGrid.implicitHeight

                GridLayout {
                    id: hostEditorGrid
                    width: hostEditorScroll.availableWidth
                           - (hostEditorScroll.ScrollBar.vertical.visible ? hostEditorScroll.ScrollBar.vertical.width + 4 : 0)
                    columns: 2
                    columnSpacing: 8
                    rowSpacing: 6

                    Label { text: "Name:" }
                    TextField {
                        id: hostNameField; Layout.fillWidth: true; readOnly: editorDialog.fromConfig
                        placeholderText: "Same as the host"
                        onAccepted: if (hostField.text.trim() !== "") editorDialog.accept()
                    }
                    Label { text: "Host:" }
                    TextField {
                        id: hostField; Layout.fillWidth: true; readOnly: editorDialog.fromConfig
                        placeholderText: "myserver, server.example.com, or an IP address"
                        onAccepted: if (hostField.text.trim() !== "") editorDialog.accept()
                    }
                    Label { text: "Domain:" }
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 4

                            TextField {
                                id: domainField; Layout.fillWidth: true; readOnly: editorDialog.fromConfig
                                placeholderText: "Optional: e.g. example.com"
                                onAccepted: if (hostField.text.trim() !== "") editorDialog.accept()
                            }
                            ToolButton {
                                id: savedDomainsButton
                                icon.name: "go-down"
                                text: "Saved Domains"
                                display: AbstractButton.IconOnly
                                enabled: !editorDialog.fromConfig && sshPanel.savedDomains.length > 0
                                onClicked: savedDomainsMenu.popup(savedDomainsButton, 0, savedDomainsButton.height)
                                ToolTip.visible: hovered
                                ToolTip.delay: 600
                                ToolTip.text: sshPanel.savedDomains.length > 0
                                              ? "Choose a saved domain"
                                              : "No saved domains yet"
                            }
                            Button {
                                readonly property string value: sshPanel.cleanDomain(domainField.text)
                                readonly property bool isSaved: value !== "" && sshPanel.savedDomains.some(d => d.toLowerCase() === value.toLowerCase())
                                text: isSaved ? "Remove" : "Save"
                                enabled: !editorDialog.fromConfig && value !== ""
                                onClicked: isSaved ? sshPanel.removeSavedDomain(value) : sshPanel.addSavedDomain(value)
                                ToolTip.visible: hovered
                                ToolTip.delay: 600
                                ToolTip.text: isSaved ? "Remove from saved domains" : "Save domain for reuse"
                            }
                        }

                        Label {
                            readonly property string resolved: sshPanel.effectiveHost(hostField.text, domainField.text)
                            visible: !editorDialog.fromConfig && resolved !== "" && resolved !== hostField.text.trim()
                            Layout.fillWidth: true
                            text: "Connects to: " + resolved
                            opacity: 0.7
                            elide: Text.ElideMiddle
                            font.pointSize: Math.max(6, Qt.application.font.pointSize - 1)
                        }
                    }
                    Label { text: "User:" }
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 4

                        TextField {
                            id: userField; Layout.fillWidth: true; readOnly: editorDialog.fromConfig
                            placeholderText: "Your local user name"
                            onAccepted: if (hostField.text.trim() !== "") editorDialog.accept()
                        }
                        ToolButton {
                            id: savedUsersButton
                            icon.name: "go-down"
                            text: "Saved Usernames"
                            display: AbstractButton.IconOnly
                            enabled: !editorDialog.fromConfig && sshPanel.savedUsers.length > 0
                            onClicked: savedUsersMenu.popup(savedUsersButton, 0, savedUsersButton.height)
                            ToolTip.visible: hovered
                            ToolTip.delay: 600
                            ToolTip.text: sshPanel.savedUsers.length > 0
                                          ? "Choose a saved username"
                                          : "No saved usernames yet"
                        }
                        Button {
                            readonly property string value: userField.text.trim()
                            readonly property bool isSaved: value !== "" && sshPanel.savedUsers.includes(value)
                            text: isSaved ? "Remove" : "Save"
                            enabled: !editorDialog.fromConfig && value !== "" && !value.startsWith("-")
                            onClicked: isSaved ? sshPanel.removeSavedUser(value) : sshPanel.addSavedUser(value)
                            ToolTip.visible: hovered
                            ToolTip.delay: 600
                            ToolTip.text: isSaved ? "Remove from saved usernames" : "Save username for reuse"
                        }
                    }
                    Label { text: "Port:" }
                    SpinBox { id: portBox; from: 1; to: 65535; editable: true; enabled: !editorDialog.fromConfig
                              textFromValue: (value, locale) => String(value)
                              valueFromText: (text, locale) => parseInt(text) || 22 }
                    Label { text: "Key file:" }
                    RowLayout {
                        Layout.fillWidth: true
                        TextField {
                            id: keyField; Layout.fillWidth: true; readOnly: editorDialog.fromConfig
                            placeholderText: "Default keys or ssh-agent"
                            onAccepted: if (hostField.text.trim() !== "") editorDialog.accept()
                        }
                        Button {
                            text: "Browse…"
                            enabled: !editorDialog.fromConfig
                            onClicked: keyDialog.open()
                        }
                    }
                    Label { text: "Jump host:" }
                    TextField {
                        id: jumpField; Layout.fillWidth: true; readOnly: editorDialog.fromConfig
                        placeholderText: "Optional: user@gateway"
                        onAccepted: if (hostField.text.trim() !== "") editorDialog.accept()
                    }
                    Label { text: "Folder:" }
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 4
                        TextField {
                            id: groupField; Layout.fillWidth: true
                            placeholderText: "Optional: e.g. Production"
                            onAccepted: if (hostField.text.trim() !== "") editorDialog.accept()
                        }
                        ToolButton {
                            id: savedFoldersButton
                            icon.name: "go-down"
                            text: "Choose Folder"
                            display: AbstractButton.IconOnly
                            enabled: sshPanel.folders.length > 0
                            onClicked: savedFoldersMenu.popup(savedFoldersButton, 0, savedFoldersButton.height)
                            ToolTip.visible: hovered
                            ToolTip.delay: 600
                            ToolTip.text: sshPanel.folders.length > 0
                                          ? "Choose an existing folder"
                                          : "No folders yet"
                        }
                    }
                    Label { text: "Profile:" }
                    ComboBox {
                        Component.onCompleted: window.usePlainPopupBackground(popup)
                        id: profileBox
                        Layout.fillWidth: true
                        model: ["Default profile"].concat(editorDialog.sshProfiles.map(p => p.name))
                    }
                    Label { text: "SSH warnings:" }
                    ComboBox {
                        Component.onCompleted: window.usePlainPopupBackground(popup)
                        id: warningPolicyBox
                        Layout.fillWidth: true
                        model: ["Ask every time", "Continue anyway", "Cancel connection"]
                    }
                    Label { text: "Description:"; Layout.alignment: Qt.AlignTop }
                    ScrollView {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 70
                        clip: true
                        TextArea {
                            id: descriptionField
                            wrapMode: TextEdit.Wrap
                            verticalAlignment: TextEdit.AlignTop
                        }
                    }
                    Label {
                        Layout.columnSpan: 2
                        Layout.fillWidth: true
                        Layout.preferredWidth: 1
                        wrapMode: Text.Wrap
                        opacity: 0.7
                        text: editorDialog.fromConfig
                              ? "From " + sshPanel.configPath + ": change the connection there. The folder, profile and description are kept here."
                              : "Passwords and passphrases are never stored: ssh asks for them, or uses your ssh-agent."
                    }
                }
            }

            FileDialog {
                id: keyDialog
                title: "Choose a Private Key"
                currentFolder: StandardPaths.writableLocation(StandardPaths.HomeLocation) + "/.ssh"
                onAccepted: keyField.text = window.urlToPath(selectedFile.toString())
            }

            Menu {
                Component.onCompleted: window.usePlainPopupBackground(this)
                id: savedDomainsMenu
                onAboutToShow: window.fitMenuWidth(this)
                Repeater {
                    model: editorDialog.visible ? sshPanel.savedDomains : []
                    delegate: MenuItem {
                        required property string modelData
                        text: window.escapeAmpersand(modelData)
                        onTriggered: domainField.text = modelData
                    }
                }
            }

            Menu {
                Component.onCompleted: window.usePlainPopupBackground(this)
                id: savedUsersMenu
                onAboutToShow: window.fitMenuWidth(this)
                Repeater {
                    model: editorDialog.visible ? sshPanel.savedUsers : []
                    delegate: MenuItem {
                        required property string modelData
                        text: window.escapeAmpersand(modelData)
                        onTriggered: userField.text = modelData
                    }
                }
            }

            Menu {
                Component.onCompleted: window.usePlainPopupBackground(this)
                id: savedFoldersMenu
                onAboutToShow: window.fitMenuWidth(this)
                Repeater {
                    model: editorDialog.visible ? sshPanel.folders : []
                    delegate: MenuItem {
                        required property string modelData
                        text: window.escapeAmpersand(modelData)
                        onTriggered: groupField.text = modelData
                    }
                }
            }
        }
    }

    StackLayout {
        // Beside the SSH panel (when it's open).
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        x: sshPanel.onRight ? 0 : sshPanel.width
        width: parent.width - sshPanel.width
        currentIndex: tabBar.currentIndex

        Repeater {
            id: views
            model: tabs

            // One tab: a tree of panes. The root is a TerminalPane or a SplitView of panes and splits.
            delegate: Item {
                id: page

                required property int index
                required property int uid
                required property string directory
                required property string profile

                property Item root: null
                // The pane with keyboard focus in this tab (its title is the tab's title).
                property Item activePane: null
                property int paneCount: 1
                // The pane filling the tab while zoomed (Ctrl+Shift+Z), or null.
                property Item zoomedPane: null
                // Sizes of the panes and splits before zooming in.
                property var zoomSizes: []

                // Activity / silence monitoring (tab menu), as in Konsole.
                property bool monitorActivity: false
                property bool monitorSilence: false
                property bool activityNotified: false
                property real lastOutput: 0
                property bool silenceArmed: false
                Timer {
                    interval: 1000
                    repeat: true
                    running: page.monitorSilence
                    onTriggered: {
                        if (page.silenceArmed && Date.now() - page.lastOutput >= settings.silenceSeconds * 1000) {
                            page.silenceArmed = false;
                            if (page.activePane && window.paneHidden(page.activePane))
                                window.notifyFrom(page.activePane, "Silence",
                                                  "No output for " + window.durationText(settings.silenceSeconds) + ".");
                        }
                    }
                }

                function panes() {
                    const found = [];
                    const collect = item => {
                        if (!item)
                            return;
                        if (item.isTerminalPane) {
                            found.push(item);
                        } else {
                            for (let i = 0; i < item.count; ++i)
                                collect(item.itemAt(i));
                        }
                    };
                    collect(root);
                    return found;
                }

                // The title shown on the tab and in the window title.
                property string displayTitle: ""

                function updateTitle() {
                    // A tab being closed (its index is then -1) needs no title.
                    if (!activePane || index < 0 || index >= tabs.count)
                        return;
                    const custom = tabs.get(index).customTitle;
                    const template = custom !== "" ? custom : settings.tabTitleFormat;
                    // The full title, and shorter ones (with the folder path abbreviated) for the
                    // tab when the full one doesn't fit.
                    const lookups = {};
                    const full = window.tabTitle(template, activePane, index + 1, 0, lookups);
                    const titles = /%[dD]/.test(template)
                        ? [full, window.tabTitle(template, activePane, index + 1, 1, lookups),
                           window.tabTitle(template, activePane, index + 1, 2, lookups)]
                        : [full, full, full];
                    // Hover tooltip shows the unabbreviated full path when %d is abbreviated.
                    const tooltipText = /%d/.test(template)
                        ? window.tabTitle(template.replace(/%d/g, "%D"), activePane, index + 1, 0, lookups)
                        : titles[0];
                    if (titles[0] !== displayTitle)
                        displayTitle = titles[0];
                    const roles = ["title", "titleShort", "titleShortest", "tooltip"];
                    const values = [titles[0], titles[1], titles[2], tooltipText];
                    roles.forEach((role, i) => {
                        if (tabs.get(index)[role] !== values[i])
                            tabs.setProperty(index, role, values[i]);
                    });
                }

                // %n follows the tab's position.
                onIndexChanged: updateTitle()

                onActivePaneChanged: updateTitle()

                Component.onCompleted: {
                    const start = window.pendingSessions[uid] || {};
                    delete window.pendingSessions[uid];
                    root = window.createPane(page, page.directory, true, page.profile, start.session, start.command, start.sshInfo);
                    activePane = root;
                }
            }
        }
    }

    Component {
        id: paneComponent
        TerminalPane {}
    }

    Component {
        id: splitComponent
        SplitView {
            id: split

            property Item ownerSplit: null

            // A solid divider in the theme's window color (the window has an alpha channel, so a
            // style handle without a background would let the desktop show through), highlighted
            // while hovered or dragged.
            handle: Rectangle {
                implicitWidth: 4
                implicitHeight: 4
                color: SplitHandle.pressed || SplitHandle.hovered ? split.palette.highlight
                                                                  : split.palette.window
            }
        }
    }

    // Yes/no questions: closing with running programs, multi-line paste (loaded lazily).
    QtObject {
        id: confirmDialog
        readonly property bool visible: confirmDialogLoader.item ? confirmDialogLoader.item.visible : false
        function ask(heading, text, buttonText, buttonIcon, onAccept, onReject) {
            confirmDialogLoader.active = true;
            confirmDialogLoader.item.ask(heading, text, buttonText, buttonIcon, onAccept, onReject);
        }
        function askWithRemember(heading, text, rememberLabel, buttonText, buttonIcon, onAccept, onReject) {
            confirmDialogLoader.active = true;
            confirmDialogLoader.item.askWithRemember(heading, text, rememberLabel, buttonText, buttonIcon, onAccept, onReject);
        }
        function showAlert(heading, text, buttonText, buttonIcon, onDismiss) {
            confirmDialogLoader.active = true;
            confirmDialogLoader.item.showAlert(heading, text, buttonText, buttonIcon, onDismiss);
        }
    }
    Loader {
        id: confirmDialogLoader
        active: false
        sourceComponent: Dialog {
            id: confirmDialogItem

            property string message: ""
            property string acceptText: ""
            property string acceptIcon: ""
            property string rememberText: ""
            property bool rememberChecked: false
            property var acceptAction: null
            property var rejectAction: null
            property var dismissAction: null
            property var pendingAlerts: []
            property bool showCancel: true

            function ask(heading, text, buttonText, buttonIcon, onAccept, onReject) {
                title = heading;
                message = text;
                rememberText = "";
                rememberChecked = false;
                acceptText = buttonText;
                acceptIcon = buttonIcon;
                acceptAction = onAccept;
                rejectAction = onReject;
                dismissAction = null;
                showCancel = onAccept !== null || onReject !== null;
                confirmButtonBox.syncCancelButton(showCancel);
                open();
            }

            function askWithRemember(heading, text, rememberLabel, buttonText, buttonIcon, onAccept, onReject) {
                if (visible) {
                    pendingAlerts.push({ kind: "remember", heading: heading, text: text,
                                         rememberLabel: rememberLabel, buttonText: buttonText,
                                         buttonIcon: buttonIcon, onAccept: onAccept, onReject: onReject });
                    return;
                }
                title = heading;
                message = text;
                rememberText = rememberLabel || "";
                rememberChecked = false;
                acceptText = buttonText;
                acceptIcon = buttonIcon;
                acceptAction = onAccept;
                rejectAction = onReject;
                dismissAction = null;
                showCancel = true;
                confirmButtonBox.syncCancelButton(true);
                open();
            }

            function showAlert(heading, text, buttonText, buttonIcon, onDismiss) {
                if (visible) {
                    pendingAlerts.push({ kind: "alert", heading: heading, text: text, buttonText: buttonText,
                                         buttonIcon: buttonIcon, onDismiss: onDismiss });
                    return;
                }
                title = heading;
                message = text;
                rememberText = "";
                rememberChecked = false;
                acceptText = buttonText;
                acceptIcon = buttonIcon;
                acceptAction = null;
                rejectAction = null;
                dismissAction = onDismiss || null;
                showCancel = false;
                confirmButtonBox.syncCancelButton(false);
                open();
            }

            parent: Overlay.overlay
            anchors.centerIn: parent
            width: Math.min(520, window.width - 40)
            height: Math.min(implicitHeight, Math.max(180, window.height - 40))
            modal: true
            focus: true

            onOpened: confirmAcceptButton.forceActiveFocus()
            onAccepted: {
                const action = acceptAction;
                const remembered = rememberChecked;
                acceptAction = rejectAction = null;
                if (action) action(remembered);
            }
            onRejected: {
                const action = rejectAction;
                const remembered = rememberChecked;
                acceptAction = rejectAction = null;
                if (action) action(remembered);
            }
            onClosed: {
                const fallbackReject = rejectAction;
                acceptAction = rejectAction = null;
                if (fallbackReject)
                    Qt.callLater(() => fallbackReject(false));
                const dismiss = dismissAction;
                dismissAction = null;
                if (dismiss)
                    Qt.callLater(dismiss);
                if (pendingAlerts.length > 0) {
                    const next = pendingAlerts.shift();
                    if (next.kind === "remember") {
                        Qt.callLater(() => confirmDialogItem.askWithRemember(
                            next.heading, next.text, next.rememberLabel,
                            next.buttonText, next.buttonIcon, next.onAccept, next.onReject));
                    } else {
                        Qt.callLater(() => confirmDialogItem.showAlert(
                            next.heading, next.text, next.buttonText,
                            next.buttonIcon, next.onDismiss));
                    }
                } else if (window.currentView && !window.settingsOpen) {
                    window.currentView.forceActiveFocus();
                }
            }

            ColumnLayout {
                id: confirmContent
                anchors.fill: parent
                spacing: 10
                implicitHeight: confirmLabel.implicitHeight
                                + (confirmRememberBox.visible ? confirmRememberBox.implicitHeight + spacing : 0)

                ScrollView {
                    id: confirmScroll
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true
                    contentWidth: availableWidth
                    implicitHeight: confirmLabel.implicitHeight

                    Label {
                        id: confirmLabel
                        width: confirmScroll.availableWidth
                               - (confirmScroll.ScrollBar.vertical.visible ? confirmScroll.ScrollBar.vertical.width + 4 : 0)
                        wrapMode: Text.WordWrap
                        text: confirmDialogItem.message
                    }
                }

                CheckBox {
                    id: confirmRememberBox
                    Layout.fillWidth: true
                    visible: confirmDialogItem.rememberText !== ""
                    text: confirmDialogItem.rememberText
                    checked: confirmDialogItem.rememberChecked
                    onToggled: confirmDialogItem.rememberChecked = checked
                }
            }

            footer: DialogButtonBox {
                id: confirmButtonBox
                property bool cancelAttached: true
                // Keep a JS reference so takeItem() doesn't leave the button unreferenced while hidden.
                readonly property var _keepCancel: confirmCancelButton

                // Add/remove Cancel from the button box rather than binding its width (an explicit
                // width prevents QQuickDialogButtonBox from sizing the button's width and height).
                function syncCancelButton(show) {
                    if (show === cancelAttached)
                        return;
                    if (show) {
                        addItem(confirmCancelButton);
                        confirmCancelButton.visible = true;
                    } else {
                        for (let i = 0; i < count; ++i) {
                            if (itemAt(i) === confirmCancelButton) {
                                takeItem(i);
                                break;
                            }
                        }
                        confirmCancelButton.visible = false;
                    }
                    cancelAttached = show;
                }

                Button {
                    id: confirmAcceptButton
                    text: confirmDialogItem.acceptText
                    icon.name: confirmDialogItem.acceptIcon
                    highlighted: window.isFluentWinUI3
                    DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole
                    Keys.onReturnPressed: confirmDialogItem.accept()
                    Keys.onEnterPressed: confirmDialogItem.accept()
                    Keys.onLeftPressed: if (confirmDialogItem.showCancel) confirmCancelButton.forceActiveFocus()
                    Keys.onRightPressed: if (confirmDialogItem.showCancel) confirmCancelButton.forceActiveFocus()
                }
                Button {
                    id: confirmCancelButton
                    text: "Cancel"
                    icon.name: "dialog-cancel"
                    DialogButtonBox.buttonRole: DialogButtonBox.RejectRole
                    Keys.onReturnPressed: confirmDialogItem.reject()
                    Keys.onEnterPressed: confirmDialogItem.reject()
                    Keys.onLeftPressed: confirmAcceptButton.forceActiveFocus()
                    Keys.onRightPressed: confirmAcceptButton.forceActiveFocus()
                }
            }
        }
    }

    // Right-click menu of a tab.
    Menu {
        Component.onCompleted: window.usePlainPopupBackground(this)
        id: tabMenu
        onAboutToShow: window.fitMenuWidth(this)

        property int tabUid: -1
        property bool renamed: false
        property bool canMoveLeft: false
        property bool canMoveRight: false
        property bool monitoringActivity: false
        property bool monitoringSilence: false

        function openFor(uid, item, position) {
            const idx = window.tabIndexByUid(uid);
            if (idx < 0)
                return;
            const page = views.itemAt(idx);
            tabUid = uid;
            renamed = tabs.get(idx).customTitle !== "";
            canMoveLeft = idx > 0;
            canMoveRight = idx < tabs.count - 1;
            monitoringActivity = page ? page.monitorActivity : false;
            monitoringSilence = page ? page.monitorSilence : false;
            popup(item, position.x, position.y);
        }

        onClosed: if (window.currentView && !renameDialog.visible) window.currentView.forceActiveFocus()

        MenuItem {
            text: "&Rename Tab…"
            icon.name: "edit-rename"
            onTriggered: Qt.callLater(window.renameTab, tabMenu.tabUid)
        }
        MenuItem {
            text: "R&eset Title"
            icon.name: "edit-undo"
            enabled: tabMenu.renamed
            onTriggered: {
                const idx = window.tabIndexByUid(tabMenu.tabUid);
                if (idx >= 0)
                    window.setCustomTitle(idx, "");
            }
        }
        MenuSeparator {}
        MenuItem {
            text: "Monitor for &Activity"
            icon.name: "dialog-information"
            checkable: true
            checked: tabMenu.monitoringActivity
            onTriggered: {
                const page = window.pageForUid(tabMenu.tabUid);
                if (!page)
                    return;
                page.monitorActivity = !page.monitorActivity;
                page.activityNotified = false;
            }
        }
        MenuItem {
            text: "Monitor for &Silence"
            icon.name: "player-volume-muted"
            checkable: true
            checked: tabMenu.monitoringSilence
            onTriggered: {
                const page = window.pageForUid(tabMenu.tabUid);
                if (!page)
                    return;
                page.monitorSilence = !page.monitorSilence;
                page.silenceArmed = false;
            }
        }
        MenuSeparator {}
        MenuItem {
            text: "Move Tab &Left"
            icon.name: "go-previous"
            enabled: tabMenu.canMoveLeft
            onTriggered: {
                const idx = window.tabIndexByUid(tabMenu.tabUid);
                if (idx > 0)
                    window.moveTab(idx, idx - 1);
            }
        }
        MenuItem {
            text: "Move Tab &Right"
            icon.name: "go-next"
            enabled: tabMenu.canMoveRight
            onTriggered: {
                const idx = window.tabIndexByUid(tabMenu.tabUid);
                if (idx >= 0 && idx < tabs.count - 1)
                    window.moveTab(idx, idx + 1);
            }
        }
        MenuItem {
            text: "Move Tab to New &Window"
            icon.name: "window-new"
            enabled: tabs.count > 1
            onTriggered: Qt.callLater(window.moveTabToNewWindow, tabMenu.tabUid)
        }
        MenuSeparator {}
        MenuItem {
            text: "New Wi&ndow"
            icon.name: "window-new"
            onTriggered: window.openNewWindow()
        }
        MenuSeparator {}
        MenuItem {
            text: "&Close Tab"
            icon.name: "tab-close"
            onTriggered: Qt.callLater(window.requestCloseTab, tabMenu.tabUid)
        }
    }

    // Rename Tab: a fixed text or a template with placeholders; empty uses the automatic title (loaded lazily).
    QtObject {
        id: renameDialog
        readonly property bool visible: renameDialogLoader.item ? renameDialogLoader.item.visible : false
        function ask(uid) {
            renameDialogLoader.active = true;
            renameDialogLoader.item.ask(uid);
        }
    }
    Loader {
        id: renameDialogLoader
        active: false
        sourceComponent: Dialog {
            id: renameDialogItem

            property int tabUid: -1

            function ask(uid) {
                const idx = window.tabIndexByUid(uid);
                if (idx < 0)
                    return;
                renameDialogItem.tabUid = uid;
                const custom = tabs.get(idx).customTitle;
                titleField.text = custom !== "" ? custom : tabs.get(idx).title;
                open();
                titleField.forceActiveFocus();
                titleField.selectAll();
            }

            title: "Rename Tab"
            parent: Overlay.overlay
            anchors.centerIn: parent
            width: Math.min(480, window.width - 40)
            modal: true
            focus: true

            onAccepted: {
                const idx = window.tabIndexByUid(tabUid);
                if (idx < 0)
                    return;
                // Unchanged automatic title: keep it automatic.
                const text = titleField.text.trim();
                const unchanged = tabs.get(idx).customTitle === "" && text === tabs.get(idx).title;
                if (!unchanged)
                    window.setCustomTitle(idx, text);
            }
            onClosed: if (window.currentView) window.currentView.forceActiveFocus()

            ColumnLayout {
                width: parent.width
                spacing: 8

                TextField {
                    id: titleField
                    Layout.fillWidth: true
                    placeholderText: "Automatic title"
                    onAccepted: renameDialogItem.accept()
                }
                Label {
                    Layout.fillWidth: true
                    Layout.preferredWidth: 1
                    wrapMode: Text.WordWrap
                    opacity: 0.7
                    text: "Leave empty for the automatic title. You can use %t (title set by the shell), "
                          + "%p (program), %d (folder name), %D (folder path) and %n (tab number)."
                }
            }

            footer: DialogButtonBox {
                standardButtons: DialogButtonBox.Ok | DialogButtonBox.Cancel | DialogButtonBox.Reset
                onReset: {
                    const idx = window.tabIndexByUid(renameDialogItem.tabUid);
                    if (idx >= 0)
                        window.setCustomTitle(idx, "");
                    renameDialogItem.close();
                }
            }
        }
    }

    // "Save Output As…": all the text of a terminal (scrollback and screen) to a file (loaded lazily).
    QtObject {
        id: saveOutputDialog
        function saveFor(target) {
            saveOutputDialogLoader.active = true;
            saveOutputDialogLoader.item.saveFor(target);
        }
    }
    Loader {
        id: saveOutputDialogLoader
        active: false
        sourceComponent: FileDialog {
            id: saveOutputFileDialog

            property Item pane: null

            function saveFor(target) {
                if (!target)
                    return;
                pane = target;
                const folder = (currentFolder && currentFolder.toString() !== "")
                    ? currentFolder.toString()
                    : StandardPaths.writableLocation(StandardPaths.HomeLocation).toString();
                const name = "terminal-output-" + Qt.formatDateTime(new Date(), "yyyy-MM-dd-HHmm") + ".txt";
                selectedFile = folder.replace(/\/$/, "") + "/" + name;
                open();
            }

            title: "Save Output As"
            fileMode: FileDialog.SaveFile
            nameFilters: ["Text files (*.txt)", "All files (*)"]
            defaultSuffix: "txt"
            currentFolder: StandardPaths.writableLocation(StandardPaths.DocumentsLocation)
            onAccepted: {
                const error = pane && pane.view ? pane.view.session.saveOutput(window.urlToPath(selectedFile)) : "";
                if (error !== "")
                    confirmDialog.ask("Couldn't Save the Output", error, "OK", "dialog-ok", null, null);
                else if (pane && pane.view)
                    pane.view.forceActiveFocus();
            }
            onRejected: if (pane && pane.view) pane.view.forceActiveFocus()
        }
    }

    Menu {
        Component.onCompleted: window.usePlainPopupBackground(this)
        id: contextMenu
        onAboutToShow: window.fitMenuWidth(this)

        // The pane the menu was opened on.
        property Item target: null
        property point clickPos: Qt.point(0, 0)
        property bool hasSelection: false
        property bool hasSelectionStart: false
        // The link under the pointer when the menu opened ("" if none).
        property string link: ""
        // Whether the shell marks its prompts (shell integration).
        property bool promptMarks: false
        // Populate the New Tab profile submenu only while the context menu is open.
        property bool loaded: false
        // Keep link items out of contentModel when not over a link so FluentWinUI3's ListView
        // spacing doesn't leave a 12 px dead gap at the top of the menu.
        property bool linkItemsAttached: true
        readonly property var _linkItems: [openLinkItem, copyLinkItem, linkSeparator]
        property bool selectionEndItemsAttached: true
        readonly property var _selectionEndItems: [endSelectionItem, cancelSelectionItem]

        function indexOfMenuItem(item) {
            for (let i = 0; i < count; ++i) {
                if (itemAt(i) === item)
                    return i;
            }
            return -1;
        }

        function setLinkItemsAttached(show) {
            if (show === linkItemsAttached)
                return;
            if (show) {
                insertItem(0, linkSeparator);
                insertItem(0, copyLinkItem);
                insertItem(0, openLinkItem);
            } else {
                takeItem(0);
                takeItem(0);
                takeItem(0);
            }
            linkItemsAttached = show;
        }

        function setSelectionEndItemsAttached(show) {
            if (show === selectionEndItemsAttached)
                return;
            if (show) {
                const startIdx = indexOfMenuItem(startSelectionItem);
                if (startIdx >= 0) {
                    insertItem(startIdx + 1, cancelSelectionItem);
                    insertItem(startIdx, endSelectionItem);
                }
            } else {
                const cancelIdx = indexOfMenuItem(cancelSelectionItem);
                if (cancelIdx >= 0)
                    takeItem(cancelIdx);
                const endIdx = indexOfMenuItem(endSelectionItem);
                if (endIdx >= 0)
                    takeItem(endIdx);
            }
            selectionEndItemsAttached = show;
        }

        function openFor(pane, position) {
            target = pane;
            clickPos = position;
            hasSelection = pane.view.session.hasSelection();
            hasSelectionStart = pane.view.session.hasSelectionStart();
            link = pane.view.session.linkAt(position.x, position.y);
            promptMarks = pane.view.session.hasPromptMarks();
            setLinkItemsAttached(link !== "");
            setSelectionEndItemsAttached(hasSelectionStart);
            loaded = true;
            popup(pane.view, position.x, position.y);
        }

        onClosed: {
            if (target && target.view && target.tabPage === window.currentPage
                    && !window.settingsOpen && !confirmDialog.visible
                    && !aboutDialogLoader.active && !target.searchOpen)
                target.view.forceActiveFocus();
            Qt.callLater(() => { if (!contextMenu.visible) contextMenu.loaded = false; });
        }

        // Right-clicked on a link: open or copy it.
        MenuItem {
            id: openLinkItem
            text: "&Open Link"
            icon.name: "internet-services"
            onTriggered: if (contextMenu.target && contextMenu.target.view) contextMenu.target.view.session.openLink(contextMenu.link)
        }
        MenuItem {
            id: copyLinkItem
            text: "Copy &Link Address"
            icon.name: "edit-copy"
            onTriggered: if (contextMenu.target && contextMenu.target.view) contextMenu.target.view.session.copyText(contextMenu.link)
        }
        MenuSeparator {
            id: linkSeparator
        }

        // The shortcuts are shown in the menu. The actions are only enabled while the menu is open:
        // otherwise their window-wide shortcuts would steal keys from text fields (search, dialog).
        // The terminal handles these keys itself.
        Action {
            text: "&Copy"
            icon.name: "edit-copy"
            shortcut: window.shortcutFor("copy")
            enabled: contextMenu.visible && contextMenu.hasSelection
            onTriggered: if (contextMenu.target && contextMenu.target.view) contextMenu.target.view.session.copy()
        }
        Action {
            text: "&Paste"
            icon.name: "edit-paste"
            shortcut: window.shortcutFor("paste")
            enabled: contextMenu.visible
            onTriggered: if (contextMenu.target && contextMenu.target.view) contextMenu.target.view.session.paste()
        }
        MenuItem {
            id: endSelectionItem
            text: "&End Selection Here"
            icon.name: "dialog-ok"
            onTriggered: if (contextMenu.target && contextMenu.target.view) contextMenu.target.view.session.endSelectionAt(contextMenu.clickPos.x, contextMenu.clickPos.y)
        }
        MenuItem {
            id: startSelectionItem
            text: "St&art Selection Here"
            icon.name: "input-mouse"
            onTriggered: if (contextMenu.target && contextMenu.target.view) contextMenu.target.view.session.startSelectionAt(contextMenu.clickPos.x, contextMenu.clickPos.y)
        }
        MenuItem {
            id: cancelSelectionItem
            text: "Ca&ncel Selection Start"
            icon.name: "dialog-cancel"
            onTriggered: if (contextMenu.target && contextMenu.target.view) contextMenu.target.view.session.cancelSelectionStart()
        }
        MenuSeparator {}
        // Open a new tab with any profile (following this pane's folder when configured).
        Menu {
            Component.onCompleted: window.usePlainPopupBackground(this)
            id: newTabContextMenu
            title: "&New Tab"
            icon.name: "tab-new"
            onAboutToShow: window.fitMenuWidth(this)

            Repeater {
                model: contextMenu.loaded ? window.profiles : []
                delegate: MenuItem {
                    required property var modelData
                    text: window.profileMenuLabel(modelData)
                    icon.name: "utilities-terminal"
                    onTriggered: {
                        const profileId = modelData.id;
                        const pane = contextMenu.target;
                        const dir = settings.newTabsInCurrentDirectory && pane && pane.view
                                    ? pane.view.session.currentDirectory() : "";
                        Qt.callLater(window.newTab, profileId, dir);
                    }
                }
            }
        }
        Action {
            text: "Split &Left / Right"
            icon.name: "view-split-left-right"
            shortcut: window.shortcutFor("split-left-right")
            enabled: contextMenu.visible
            onTriggered: if (contextMenu.target && contextMenu.target.tabPage) window.splitPane(contextMenu.target, Qt.Horizontal)
        }
        Action {
            text: "Split &Top / Bottom"
            icon.name: "view-split-top-bottom"
            shortcut: window.shortcutFor("split-top-bottom")
            enabled: contextMenu.visible
            onTriggered: if (contextMenu.target && contextMenu.target.tabPage) window.splitPane(contextMenu.target, Qt.Vertical)
        }
        Action {
            text: "&Zoom Pane"
            icon.name: "zoom-fit-best"
            shortcut: window.shortcutFor("zoom-pane")
            checkable: true
            checked: contextMenu.target !== null && contextMenu.target.tabPage !== null && contextMenu.target.tabPage.zoomedPane === contextMenu.target
            enabled: contextMenu.visible && contextMenu.target !== null && contextMenu.target.tabPage !== null && contextMenu.target.tabPage.paneCount > 1
            onTriggered: if (contextMenu.target && contextMenu.target.tabPage) window.toggleZoom(contextMenu.target)
        }
        Action {
            text: "Close P&ane"
            icon.name: "view-close"
            shortcut: window.shortcutFor("close-pane")
            enabled: contextMenu.visible && contextMenu.target !== null && contextMenu.target.tabPage !== null && contextMenu.target.tabPage.paneCount > 1
            onTriggered: {
                const t = contextMenu.target;
                if (t && t.tabPage)
                    Qt.callLater(window.requestClosePane, t);
            }
        }
        MenuSeparator {}
        Action {
            text: "&Rename Tab…"
            icon.name: "edit-rename"
            shortcut: window.shortcutFor("rename-tab")
            enabled: contextMenu.visible
            onTriggered: {
                if (contextMenu.target && contextMenu.target.tabPage)
                    Qt.callLater(window.renameTab, contextMenu.target.tabPage.uid);
            }
        }
        Action {
            text: "&Find…"
            icon.name: "edit-find"
            shortcut: window.shortcutFor("find")
            enabled: contextMenu.visible
            // Open after the menu has closed, so its focus handling doesn't take focus back.
            onTriggered: {
                const t = contextMenu.target;
                if (t)
                    Qt.callLater(() => { if (t) t.openSearch(); });
            }
        }
        Action {
            text: "Copy Last Command &Output"
            icon.name: "edit-copy"
            shortcut: window.shortcutFor("copy-last-output")
            enabled: contextMenu.visible && contextMenu.promptMarks
            onTriggered: if (contextMenu.target && contextMenu.target.view) contextMenu.target.view.session.copyLastOutput()
        }
        Action {
            text: "Clear Scroll&back"
            icon.name: "edit-clear-history"
            shortcut: window.shortcutFor("clear-scrollback")
            enabled: contextMenu.visible
            onTriggered: if (contextMenu.target && contextMenu.target.view) contextMenu.target.view.session.clearScrollback()
        }
        Action {
            text: "Sa&ve Output As…"
            icon.name: "document-save-as"
            shortcut: window.shortcutFor("save-output")
            enabled: contextMenu.visible
            onTriggered: {
                const t = contextMenu.target;
                if (t)
                    Qt.callLater(saveOutputDialog.saveFor, t);
            }
        }
        MenuSeparator {}
        Action {
            text: "&Edit Current Profile…"
            icon.name: "document-edit"
            enabled: contextMenu.visible
            // Opens Settings directly on this terminal's profile pages.
            onTriggered: window.openSettings(contextMenu.target ? contextMenu.target.profileId : "", 4)
        }
        Action {
            text: "&Settings…"
            icon.name: "configure"
            enabled: contextMenu.visible
            // Opens with this terminal's profile ready to edit.
            onTriggered: window.openSettings(contextMenu.target ? contextMenu.target.profileId : "")
        }
        Action {
            text: "Abo&ut Tenebraetermy"
            icon.name: "dialog-information"
            enabled: contextMenu.visible
            onTriggered: window.openAbout()
        }
    }

    function openAbout() {
        aboutDialogLoader.active = true;
        if (aboutDialogLoader.item)
            aboutDialogLoader.item.openAbout();
    }

    // About dialog: loaded lazily on demand and destroyed after closing so idle windows keep zero
    // memory for its layout, icon texture, and diagnostic strings.
    Loader {
        id: aboutDialogLoader
        active: false
        sourceComponent: Dialog {
            id: aboutDialog

            property var info: ({})
            property bool copied: false

            function openAbout() {
                info = WindowHub.aboutInfo(window);
                copied = false;
                open();
            }

            function systemInfoText() {
                let text = "Tenebraetermy " + (info.version || "")
                    + "\nOS: " + (info.os || "") + " (" + (info.arch || "") + ")"
                    + "\nQt: " + (info.qtVersion || "") + " (" + (info.platform || "") + ", " + (info.style || "") + ")";
                if (info.kf6Version)
                    text += "\nKDE Frameworks: " + info.kf6Version + (info.kf6Modules ? " (" + info.kf6Modules + ")" : "");
                text += "\nGraphics: " + (info.graphicsApi || "");
                return text;
            }

            title: "About Tenebraetermy"
            parent: Overlay.overlay
            anchors.centerIn: parent
            width: Math.min(480, window.width - 40)
            modal: true
            focus: true

            onOpened: aboutCloseButton.forceActiveFocus()
            onClosed: {
                if (window.currentView && !window.settingsOpen && !confirmDialog.visible)
                    window.currentView.forceActiveFocus();
                Qt.callLater(() => { aboutDialogLoader.active = false; });
            }

            Timer {
                id: copyFeedbackTimer
                interval: 1800
                onTriggered: aboutDialog.copied = false
            }

            ColumnLayout {
                width: parent.width
                spacing: 12

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 14

                    Image {
                        readonly property int px: Math.round(56 * (window.screen ? window.screen.devicePixelRatio : 1))
                        source: "qrc:/icons/tenebraetermy.svg"
                        sourceSize: Qt.size(px, px)
                        cache: false
                        Layout.preferredWidth: 56
                        Layout.preferredHeight: 56
                        fillMode: Image.PreserveAspectFit
                        smooth: true
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2

                        Label {
                            text: "Tenebraetermy"
                            font.bold: true
                            font.pointSize: Qt.application.font.pointSize + 4
                        }
                        Label {
                            text: "Version " + (aboutDialog.info.version || "")
                            opacity: 0.75
                        }
                        Label {
                            Layout.fillWidth: true
                            wrapMode: Text.WordWrap
                            text: "GPU-accelerated terminal emulator"
                            opacity: 0.85
                        }
                    }
                }

                Frame {
                    Layout.fillWidth: true
                    topPadding: 10
                    bottomPadding: 10
                    leftPadding: 10
                    rightPadding: 10

                    GridLayout {
                        anchors.fill: parent
                        columns: 2
                        columnSpacing: 12
                        rowSpacing: 4

                        Label { text: "Graphics:"; opacity: 0.7 }
                        Label { Layout.fillWidth: true; elide: Text.ElideRight; text: aboutDialog.info.graphicsApi || "" }

                        Label { text: "Qt:"; opacity: 0.7 }
                        Label {
                            Layout.fillWidth: true
                            elide: Text.ElideRight
                            text: (aboutDialog.info.qtVersion || "") + " (" + (aboutDialog.info.platform || "")
                                  + ", " + (aboutDialog.info.style || "") + ")"
                        }

                        Label {
                            text: "KDE Frameworks:"
                            opacity: 0.7
                            visible: !!aboutDialog.info.kf6Version
                        }
                        Label {
                            Layout.fillWidth: true
                            elide: Text.ElideRight
                            visible: !!aboutDialog.info.kf6Version
                            text: (aboutDialog.info.kf6Version || "")
                                  + (aboutDialog.info.kf6Modules ? " (" + aboutDialog.info.kf6Modules + ")" : "")
                            ToolTip.visible: kf6Hover.hovered && truncated
                            ToolTip.text: text
                            HoverHandler { id: kf6Hover }
                        }

                        Label { text: "System:"; opacity: 0.7 }
                        Label {
                            Layout.fillWidth: true
                            elide: Text.ElideRight
                            text: (aboutDialog.info.os || "") + " (" + (aboutDialog.info.arch || "") + ")"
                        }

                        Label { text: "Config:"; opacity: 0.7 }
                        Label {
                            Layout.fillWidth: true
                            elide: Text.ElideMiddle
                            text: aboutDialog.info.configDir || ""
                            ToolTip.visible: configHover.hovered && truncated
                            ToolTip.text: text
                            HoverHandler { id: configHover }
                        }
                    }
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 16

                    Label {
                        text: "<a href='https://github.com/tenebraemiles/tenebraetermy'>Source Code</a>"
                        textFormat: Text.StyledText
                        linkColor: palette.link
                        onLinkActivated: url => window.helperSession.openLink(url)
                        HoverHandler { cursorShape: Qt.PointingHandCursor }
                    }
                    Label {
                        text: "<a href='https://github.com/tenebraemiles/tenebraetermy/releases'>Releases</a>"
                        textFormat: Text.StyledText
                        linkColor: palette.link
                        onLinkActivated: url => window.helperSession.openLink(url)
                        HoverHandler { cursorShape: Qt.PointingHandCursor }
                    }
                    Label {
                        text: "<a href='https://github.com/tenebraemiles/tenebraetermy/issues'>Report an Issue</a>"
                        textFormat: Text.StyledText
                        linkColor: palette.link
                        onLinkActivated: url => window.helperSession.openLink(url)
                        HoverHandler { cursorShape: Qt.PointingHandCursor }
                    }
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 4

                    Label {
                        Layout.fillWidth: true
                        wrapMode: Text.WordWrap
                        opacity: 0.75
                        font.pointSize: Math.max(7, Qt.application.font.pointSize - 1)
                        text: aboutDialog.info.kf6Version
                              ? "Built with Rust, alacritty_terminal, cosmic-text, Qt 6, KDE Frameworks 6, CXX-Qt, and Breeze Icons."
                              : "Built with Rust, alacritty_terminal, cosmic-text, Qt 6, CXX-Qt, and Breeze Icons."
                    }
                    Label {
                        Layout.fillWidth: true
                        wrapMode: Text.WordWrap
                        opacity: 0.75
                        font.pointSize: Math.max(7, Qt.application.font.pointSize - 1)
                        text: "Copyright © 2026 The Tenebraetermy contributors · Licensed under GPL-3.0-or-later."
                    }
                }
            }

            footer: DialogButtonBox {
                Button {
                    id: aboutCopyButton
                    text: aboutDialog.copied ? "Copied" : "Copy System Info"
                    icon.name: "edit-copy"
                    DialogButtonBox.buttonRole: DialogButtonBox.ActionRole
                    onClicked: {
                        window.helperSession.copyText(aboutDialog.systemInfoText());
                        aboutDialog.copied = true;
                        copyFeedbackTimer.restart();
                    }
                    Keys.onReturnPressed: clicked()
                    Keys.onEnterPressed: clicked()
                    Keys.onRightPressed: aboutCloseButton.forceActiveFocus()
                }
                Button {
                    id: aboutCloseButton
                    text: "Close"
                    icon.name: "dialog-close"
                    DialogButtonBox.buttonRole: DialogButtonBox.RejectRole
                    Keys.onReturnPressed: aboutDialog.close()
                    Keys.onEnterPressed: aboutDialog.close()
                    Keys.onLeftPressed: aboutCopyButton.forceActiveFocus()
                }
            }
        }
    }

    readonly property bool settingsOpen: settingsDialogLoader.active
                                         && settingsDialogLoader.item !== null
                                         && settingsDialogLoader.item.visible

    function openSettings(profileId, page) {
        settingsDialogLoader.active = true;
        if (settingsDialogLoader.item)
            settingsDialogLoader.item.openDialog(profileId, page);
    }

    // Settings: categories on the left, one page per category on the right. Loaded lazily on
    // demand and destroyed on close so idle windows keep zero memory for its two ApplicationWindows
    // (Settings + Theme Editor) and nine settings pages.
    Loader {
        id: settingsDialogLoader
        active: false
        sourceComponent: ApplicationWindow {
        id: settingsDialog

        signal accepted()
        signal rejected()

        // Set while closing through OK, so closing doesn't count as Cancel.
        property bool closingAccepted: false

        function open() {
            closingAccepted = false;
            show();
            raise();
            requestActivate();
        }

        function accept() {
            closingAccepted = true;
            accepted();
            close();
        }

        function reject() {
            close(); // onClosing reports the rejection
        }

        onClosing: {
            if (!closingAccepted)
                rejected();
            closingAccepted = false;
            Qt.callLater(() => { if (!settingsDialog.visible) settingsDialogLoader.active = false; });
        }

        function closeOpenComboPopup() {
            for (const box of [tabBarBox, tabSizeBox, tabHeightBox, tabTitlePresets,
                               sshSideBox, fontBox, bellBox, shellBox]) {
                if (box && box.popup && box.popup.visible) {
                    box.popup.close();
                    return true;
                }
            }
            return false;
        }

        function openThemeEditor(id, isNew) {
            themeEditorLoader.active = true;
            if (themeEditorLoader.item)
                themeEditorLoader.item.edit(id, isNew);
        }

        // Esc cancels (while recording a shortcut, the shortcut button takes Esc instead; if a
        // ComboBox popup is open, close only the popup).
        Shortcut {
            sequence: "Escape"
            enabled: settingsDialog.recordingId === "" && !resetConfirm.visible && !themeMessage.visible
            onActivated: {
                if (!settingsDialog.closeOpenComboPopup())
                    settingsDialog.reject();
            }
        }

        FolderDialog {
            id: folderDialog
            parentWindow: settingsDialog
            title: "Start in Folder"
            onAccepted: customDirField.text = window.urlToPath(selectedFolder)
        }

        property var families: []
        readonly property TerminalSession session: window.helperSession
        // Working copy of the shortcuts while the dialog is open.
        property var editShortcuts: ({})
        // The shortcut slot being recorded ("" when not recording).
        property string recordingId: ""
        property int recordingSlot: -1
        property string shortcutMessage: ""
        // Themes [{id, name, colors}] and the one picked in the dialog.
        // Working copies of the themes while the dialog is open (saved on OK), and the selected one.
        property var themeList: []
        property string selectedTheme: ""

        // KDE's "clear field" icon (as in its own shortcut editor), mirrored for the text direction.
        readonly property string clearIcon: Qt.application.layoutDirection === Qt.RightToLeft
                                            ? "edit-clear-locationbar-ltr" : "edit-clear-locationbar-rtl"

        // Sidebar entries, grouped as in other terminals: settings for the application, the
        // profiles, and the settings of one profile (what runs inside a terminal). `page` is the index in the StackLayout below; `keywords`
        // let the search field find a page by the settings on it.
        readonly property var categories: [
            { group: "Application", name: "Startup", icon: "system-run", page: 0,
              keywords: "window size maximized remember columns rows launch restore session reopen tabs last time "
                        + "drop-down dropdown quake yakuake guake global shortcut hotkey" },
            { group: "Application", name: "Interaction", icon: "input-mouse", page: 1,
              keywords: "mouse clipboard copy paste selection select word separators double click "
                        + "swap middle right button pointer hide close confirm ask notify notification "
                        + "finished command activity silence monitor" },
            { group: "Application", name: "Tabs & Panes", icon: "view-split-left-right", page: 2,
              keywords: "tab bar title name rename format width height size narrow wide short tall split pane new folder directory current "
                        + "ssh session manager servers hosts panel side left right animation slide speed" },
            { group: "Application", name: "Keyboard Shortcuts", icon: "preferences-desktop-keyboard-shortcut",
              page: 3, keywords: "keys keyboard hotkeys bindings accelerators" },
            { group: "Profiles", name: "Profiles", icon: "utilities-terminal", page: 8,
              keywords: "profile profiles default new copy rename delete" },
            { group: "Terminal", name: "Appearance", icon: "preferences-desktop-font", page: 4,
              keywords: "text font size family bold bright ligatures line spacing padding preview "
                        + "cursor shape block beam underline blink caret" },
            { group: "Terminal", name: "Colors", icon: "preferences-desktop-color", page: 5,
              keywords: "theme themes palette color colour background foreground transparency "
                        + "opacity translucent import export itermcolors alacritty base16 konsole" },
            { group: "Terminal", name: "Behavior", icon: "preferences-system", page: 6,
              keywords: "scrolling scrollback history lines unlimited memory output wheel "
                        + "bell beep sound flash visual attention notification" },
            { group: "Terminal", name: "Command", icon: "run-build", page: 7,
              keywords: "shell program command login folder directory start working home administrator admin elevate elevated uac" }
        ]
        // The page shown on the right.
        property int currentPage: 0
        onCurrentPageChanged: if (currentPage === 8) storeProfileControls()
        property string categoryFilter: ""

        // Sidebar rows: group headers plus the categories that match the search.
        readonly property var categoryRows: {
            const words = categoryFilter.toLowerCase().split(/\s+/).filter(w => w !== "");
            const rows = [];
            let group = "";
            for (const c of categories) {
                const haystack = (c.name + " " + c.group + " " + c.keywords).toLowerCase();
                if (!words.every(w => haystack.includes(w)))
                    continue;
                if (c.group !== group) {
                    group = c.group;
                    // The Terminal pages belong to the profile being edited (the delegate binds
                    // editProfileName directly so typing in Name doesn't recreate sidebar rows).
                    rows.push({ header: true, name: group, isProfileGroup: group === "Terminal" });
                }
                rows.push(c);
            }
            return rows;
        }
        // While searching, keep a matching page on screen.
        onCategoryRowsChanged: {
            const pages = categoryRows.filter(r => !r.header).map(r => r.page);
            if (pages.length > 0 && !pages.includes(currentPage))
                currentPage = pages[0];
        }

        readonly property var bellModes: ["sound", "visual", "both", "off"]

        // Opens Settings; the Terminal pages edit `profileId` (a terminal's profile), or the
        // default profile. If `page` is given, jumps directly to that settings page.
        function openDialog(profileId, page) {
            categorySearch.text = "";
            families = session ? session.monospaceFamilies() : [];
            swapBox.checked = settings.swapMouseButtons;
            rememberRadio.checked = settings.windowStartup === "remember";
            restoreSessionBox.checked = settings.restoreSession;
            dropDownBox.checked = settings.dropDown;
            dropDownShortcutField.text = settings.dropDownShortcut;
            dropDownHeightBox.value = settings.dropDownHeight;
            dropDownAutoHideBox.checked = settings.dropDownAutoHide;
            maximizedRadio.checked = settings.windowStartup === "maximized";
            fixedRadio.checked = settings.windowStartup === "fixed";
            columnsBox.value = settings.initialColumns;
            rowsBox.value = settings.initialRows;
            tabBarBox.currentIndex = settings.tabBar === "multiple" ? 1 : 0;
            tabSizeBox.currentIndex = Math.max(0, window.tabSizes.findIndex(size => size.id === settings.tabSize));
            tabHeightBox.currentIndex = Math.max(0, window.tabHeights.findIndex(size => size.id === settings.tabHeight));
            tabTitleField.text = settings.tabTitleFormat;
            newTabsDirBox.checked = settings.newTabsInCurrentDirectory;
            sshSideBox.currentIndex = settings.sshPanelSide === "right" ? 1 : 0;
            sshAnimateBox.checked = settings.sshPanelAnimate;
            sshDurationBox.value = settings.sshPanelDuration;
            confirmCloseBox.checked = settings.confirmClose;
            notifyCommandsBox.checked = settings.notifyCommands;
            notifySecondsBox.value = settings.notifyCommandSeconds;
            silenceSecondsBox.value = settings.silenceSeconds;
            copyOnSelectBox.checked = settings.copyOnSelect;
            warnPasteBox.checked = settings.warnMultilinePaste;
            hidePointerBox.checked = settings.hidePointerWhileTyping;
            wordSeparatorsField.text = settings.wordSeparators !== ""
                                       ? settings.wordSeparators : (session ? session.defaultWordSeparators() : "");
            resetPending = false;
            resetProfileName = "";
            themeList = window.savedThemes();
            // Working copies of the profiles, and the one the Terminal pages show.
            profileList = window.profiles.length > 0 ? JSON.parse(JSON.stringify(window.profiles))
                                                     : [window.completeProfile({ id: "new", name: "Default" })];
            defaultProfileEdit = profileList.some(p => p.id === window.defaultProfileId)
                                 ? window.defaultProfileId : profileList[0].id;
            editProfileId = profileList.some(p => p.id === profileId) ? profileId : defaultProfileEdit;
            loadProfileControls(profileOf(editProfileId));
            editShortcuts = JSON.parse(JSON.stringify(window.shortcutMap));
            stopRecording();
            shortcutMessage = "";
            if (page !== undefined)
                currentPage = page;
            savedState = state();
            changed = false;
            open();
        }

        // --- Profiles in the dialog ----------------------------------------------------------
        // Working copy of the profiles (saved on OK/Apply), the default one, and the one being
        // edited. The edited profile's values live in the page controls until another profile is
        // picked (storeProfileControls puts them back into the list).
        property var profileList: []
        property string defaultProfileEdit: ""
        property string editProfileId: ""
        property string editProfileName: ""
        readonly property var bgFillModes: ["cover", "contain", "stretch", "tile"]
        property string bgImageError: ""

        function previewCurrentBackground() {
            const path = bgImageField.text.trim();
            if (path === "") {
                bgImageError = "";
            } else {
                const check = window.resolveBackgroundImage(path, true);
                bgImageError = check.valid ? "" : (check.error || "Invalid image file.");
            }
            window.previewBackground(
                Math.round(opacitySlider.value),
                blurBackgroundBox.checked,
                path,
                Math.round(bgImageOpacitySlider.value),
                bgFillModes[Math.max(0, bgImageFillBox.currentIndex)],
                editProfileId);
        }

        function profileOf(id) {
            return profileList.find(p => p.id === id) || profileList[0];
        }

        // Show a profile's settings in the Terminal pages.
        function loadProfileControls(profile) {
            editProfileName = profile.name || "";
            const defaultFamily = session ? session.defaultFontFamily() : "";
            const family = profile.fontFamily !== "" ? profile.fontFamily : defaultFamily;
            let fontIdx = families.indexOf(family);
            if (fontIdx < 0 && defaultFamily !== "")
                fontIdx = families.indexOf(defaultFamily);
            fontBox.currentIndex = Math.max(0, fontIdx);
            sizeBox.value = profile.fontSize;
            lineSpacingBox.value = profile.lineSpacing;
            paddingBox.value = profile.padding;
            boldBrightBox.checked = profile.boldIsBright;
            ligaturesBox.checked = profile.ligatures;
            opacitySlider.value = profile.backgroundOpacity;
            blurBackgroundBox.checked = !!profile.backgroundBlur;
            bgImageField.text = profile.backgroundImage || "";
            bgImageOpacitySlider.value = profile.backgroundImageOpacity !== undefined ? profile.backgroundImageOpacity : 35;
            bgImageFillBox.currentIndex = Math.max(0, bgFillModes.indexOf(profile.backgroundImageFill || "cover"));
            if (bgImageField.text.trim() !== "") {
                const check = window.resolveBackgroundImage(bgImageField.text.trim(), false);
                bgImageError = check.valid ? "" : (check.error || "Invalid image file.");
            } else {
                bgImageError = "";
            }
            selectedTheme = themeList.some(t => t.id === profile.theme) ? profile.theme : "tenebrae";
            revealSelectedTheme();
            cursorBlockRadio.checked = profile.cursorShape === 0;
            cursorBeamRadio.checked = profile.cursorShape === 1;
            cursorUnderlineRadio.checked = profile.cursorShape === 2;
            cursorBlinkBox.checked = profile.cursorBlink;
            historyBox.value = profile.historyLines;
            unlimitedBox.checked = profile.unlimitedHistory;
            scrollOnOutputBox.checked = profile.scrollOnOutput;
            wheelLinesBox.value = profile.wheelLines;
            commandField.text = profile.command;
            runAsAdminBox.checked = !!profile.runAsAdmin;
            dirLaunchRadio.checked = profile.startDirectory === "launch";
            dirHomeRadio.checked = profile.startDirectory === "home";
            dirCustomRadio.checked = profile.startDirectory === "custom";
            customDirField.text = profile.customDirectory;
            bellBox.currentIndex = Math.max(0, bellModes.indexOf(profile.bellMode));
            bellAttentionBox.checked = profile.bellAttention;
        }

        // The Terminal pages' values, as profile settings (`profile` is the one they show).
        function readProfileControls(profile) {
            const automaticFont = session ? session.defaultFontFamily() : "";
            return {
                name: editProfileName,
                // A profile using the automatic font keeps doing so while that font is shown.
                fontFamily: profile.fontFamily === "" && fontBox.currentText === automaticFont
                            ? "" : fontBox.currentText,
                fontSize: sizeBox.value,
                lineSpacing: lineSpacingBox.value,
                padding: paddingBox.value,
                boldIsBright: boldBrightBox.checked,
                ligatures: ligaturesBox.checked,
                theme: selectedTheme,
                backgroundOpacity: Math.round(opacitySlider.value),
                backgroundBlur: blurBackgroundBox.checked,
                backgroundImage: bgImageField.text.trim(),
                backgroundImageOpacity: Math.round(bgImageOpacitySlider.value),
                backgroundImageFill: bgFillModes[Math.max(0, bgImageFillBox.currentIndex)],
                cursorShape: cursorBeamRadio.checked ? 1 : cursorUnderlineRadio.checked ? 2 : 0,
                cursorBlink: cursorBlinkBox.checked,
                historyLines: historyBox.value,
                unlimitedHistory: unlimitedBox.checked,
                scrollOnOutput: scrollOnOutputBox.checked,
                wheelLines: wheelLinesBox.value,
                command: commandField.text.trim(),
                runAsAdmin: runAsAdminBox.checked,
                startDirectory: dirHomeRadio.checked ? "home" : dirCustomRadio.checked ? "custom" : "launch",
                customDirectory: customDirField.text.trim(),
                bellMode: bellModes[bellBox.currentIndex],
                bellAttention: bellAttentionBox.checked
            };
        }

        // The working copy with the edited profile's current page values.
        function currentProfiles() {
            return profileList.map(p => p.id === editProfileId
                                        ? Object.assign({}, p, readProfileControls(p)) : p);
        }

        function storeProfileControls() {
            profileList = currentProfiles();
        }

        // Edit another profile in the Terminal pages.
        function switchProfile(id) {
            if (id === editProfileId)
                return;
            storeProfileControls();
            editProfileId = id;
            loadProfileControls(profileOf(id));
        }

        function uniqueProfileName(base) {
            let name = base, n = 2;
            while (profileList.some(p => p.name === name))
                name = base + " " + n++;
            return name;
        }

        function addProfile(settingsFrom, name) {
            storeProfileControls();
            const id = "new-" + Date.now().toString(36) + "-" + Math.floor(Math.random() * 1e6).toString(36);
            const profile = Object.assign({}, settingsFrom, { id: id, name: uniqueProfileName(name) });
            profileList = profileList.concat([profile]);
            editProfileId = id;
            loadProfileControls(profile);
            Qt.callLater(() => { profileNameField.forceActiveFocus(); profileNameField.selectAll(); });
        }

        function newProfile() {
            addProfile(window.completeProfile({}), "New Profile");
        }

        function copyProfile() {
            const current = currentProfiles().find(p => p.id === editProfileId);
            addProfile(current, current.name + " (copy)");
        }

        // The last profile can't be deleted; a deleted default hands that role to another one.
        function deleteProfile() {
            if (profileList.length <= 1)
                return;
            const id = editProfileId;
            profileList = profileList.filter(p => p.id !== id);
            if (defaultProfileEdit === id)
                defaultProfileEdit = profileList[0].id;
            editProfileId = defaultProfileEdit;
            loadProfileControls(profileOf(editProfileId));
        }

        function renameProfile(name) {
            editProfileName = name;
        }

        // One line about a profile, for the list: font, size, theme and command.
        function profileSummary(profile) {
            const theme = themeList.find(t => t.id === profile.theme);
            const font = profile.fontFamily !== "" ? profile.fontFamily
                                                   : (session ? session.defaultFontFamily() : "Default font");
            return font + " " + profile.fontSize + " pt  ·  " + (theme ? theme.name : profile.theme)
                   + "  ·  " + (profile.command !== "" ? profile.command
                                                       : Qt.platform.os === "windows" ? "PowerShell" : "login shell")
                   + (Qt.platform.os === "windows" && profile.runAsAdmin ? "  ·  Administrator" : "");
        }

        // "Defaults": put every application setting and the edited profile back to the defaults
        // (previewed live; other profiles stay as they are). OK applies, Cancel keeps the current
        // settings.
        property bool resetPending: false
        property string resetProfileName: ""

        function loadDefaults() {
            stopRecording();
            rememberRadio.checked = true;
            restoreSessionBox.checked = false;
            dropDownBox.checked = false;
            dropDownShortcutField.text = window.defaultDropDownShortcut;
            dropDownHeightBox.value = 50;
            dropDownAutoHideBox.checked = true;
            columnsBox.value = 80;
            rowsBox.value = 24;
            tabBarBox.currentIndex = 0;
            tabSizeBox.currentIndex = 2;
            tabHeightBox.currentIndex = 2;
            tabTitleField.text = "%d : %p";
            newTabsDirBox.checked = true;
            sshSideBox.currentIndex = 0;
            sshAnimateBox.checked = true;
            sshDurationBox.value = 250;
            confirmCloseBox.checked = true;
            notifyCommandsBox.checked = true;
            notifySecondsBox.value = 10;
            silenceSecondsBox.value = 10;
            swapBox.checked = false;
            copyOnSelectBox.checked = false;
            warnPasteBox.checked = true;
            hidePointerBox.checked = true;
            wordSeparatorsField.text = session ? session.defaultWordSeparators() : "";
            profileList = profileList.map(p => p.id === editProfileId
                                          ? Object.assign(window.completeProfile({}), { id: p.id, name: p.name })
                                          : p);
            loadProfileControls(profileOf(editProfileId));
            previewCurrentBackground();
            selectTheme(selectedTheme);
            if (session)
                editShortcuts = window.defaultShortcutMap(session);
            shortcutMessage = "";
            resetProfileName = editProfileName;
            resetPending = true;
            updateChanged();
        }

        function selectTheme(id) {
            selectedTheme = id;
            window.previewThemeColors(themeColors(id), editProfileId);
            revealSelectedTheme();
        }

        // Keep the selected card in view (e.g. a new theme at the end of the list).
        function revealSelectedTheme() {
            Qt.callLater(() => {
                const index = themeList.findIndex(t => t.id === selectedTheme);
                if (index < 0)
                    return;
                // Lay out the (possibly just changed) model first, or the view can't reach new items.
                themeGrid.forceLayout();
                themeGrid.positionViewAtIndex(index, GridView.Contain);
            });
        }

        function themeById(id) {
            return themeList.find(t => t.id === id) || null;
        }

        function themeColors(id) {
            return window.themeColorsFor(id, themeList);
        }

        // Theme list edits work on copies (OK saves them, Cancel throws them away).
        function updateThemes(change) {
            const list = themeList.map(t => Object.assign({}, t, { colors: t.colors.slice() }));
            change(list);
            themeList = list;
        }

        function uniqueThemeName(base) {
            let name = base, n = 2;
            while (themeList.some(t => t.name === name))
                name = base + " " + n++;
            return name;
        }

        // The theme selected before New/Copy, to go back to if the new theme is cancelled.
        property string selectionBeforeNew: ""

        // A new user theme with these colors; it becomes the selected theme and opens in the editor.
        function addTheme(name, colors) {
            selectionBeforeNew = selectedTheme;
            const id = "custom-" + Date.now().toString(36) + "-" + Math.floor(Math.random() * 1e6).toString(36);
            updateThemes(list => list.push({ id: id, name: uniqueThemeName(name), colors: colors.slice(),
                                            builtin: false }));
            selectTheme(id);
            openThemeEditor(id, true);
        }

        function newTheme() {
            addTheme("New Theme", (themeById("tenebrae") || themeList[0]).colors);
        }

        // A theme file from another terminal (or exported from this one) becomes a user theme,
        // selected and previewed; OK or Apply saves it.
        function importThemeFile(path) {
            const reply = window.parseJson(session.importTheme(path), {});
            if (!Array.isArray(reply.colors)) {
                themeMessage.show("Couldn't Import the Theme", reply.error || "Unknown error.");
                return;
            }
            const id = "custom-" + Date.now().toString(36) + "-" + Math.floor(Math.random() * 1e6).toString(36);
            updateThemes(list => list.push({ id: id, name: uniqueThemeName(reply.name), colors: reply.colors,
                                            builtin: false }));
            selectTheme(id);
        }

        function exportSelectedTheme() {
            const theme = themeById(selectedTheme);
            if (!theme)
                return;
            const file = theme.name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "theme";
            themeExportDialog.selectedFile = themeExportDialog.currentFolder.toString().replace(/\/$/, "")
                                             + "/" + file + ".json";
            themeExportDialog.open();
        }

        FileDialog {
            id: themeImportDialog
            parentWindow: settingsDialog
            title: "Import Theme"
            fileMode: FileDialog.OpenFile
            nameFilters: ["Color themes (*.itermcolors *.toml *.yaml *.yml *.colorscheme *.json)", "All files (*)"]
            onAccepted: settingsDialog.importThemeFile(window.urlToPath(selectedFile))
        }

        FileDialog {
            id: bgImageDialog
            parentWindow: settingsDialog
            title: "Choose Background Image"
            fileMode: FileDialog.OpenFile
            nameFilters: ["Images (*.png *.jpg *.jpeg *.webp *.bmp *.avif *.svg)", "All files (*)"]
            onAccepted: {
                const chosen = window.urlToPath(selectedFile);
                const check = window.resolveBackgroundImage(chosen, true);
                bgImageField.text = check.valid ? check.path : chosen;
                settingsDialog.bgImageError = check.valid ? "" : (check.error || "Invalid image file.");
                settingsDialog.previewCurrentBackground();
            }
        }

        FileDialog {
            id: themeExportDialog
            parentWindow: settingsDialog
            title: "Export Theme"
            fileMode: FileDialog.SaveFile
            nameFilters: ["Tenebraetermy themes (*.json)"]
            defaultSuffix: "json"
            currentFolder: StandardPaths.writableLocation(StandardPaths.DocumentsLocation)
            onAccepted: {
                const theme = settingsDialog.themeById(settingsDialog.selectedTheme);
                const error = settingsDialog.session.exportTheme(window.urlToPath(selectedFile), theme.name, theme.colors);
                if (error !== "")
                    themeMessage.show("Couldn't Export the Theme", error);
            }
        }

        function copyTheme(id) {
            const theme = themeById(id);
            if (theme)
                addTheme(theme.name + " (copy)", theme.colors);
        }

        function deleteTheme(id) {
            const theme = themeById(id);
            if (!theme || theme.builtin)
                return;
            updateThemes(list => list.splice(list.findIndex(t => t.id === id), 1));
            profileList = profileList.map(p => p.theme === id ? Object.assign({}, p, { theme: "tenebrae" }) : p);
            if (selectedTheme === id)
                selectTheme("tenebrae");
        }

        // Called by the theme editor's OK.
        function saveThemeEdit(id, name, colors) {
            updateThemes(list => {
                const theme = list.find(t => t.id === id);
                if (!theme || theme.builtin)
                    return;
                theme.colors = colors.slice();
                if (name !== "")
                    theme.name = name;
            });
        }

        function actionName(id) {
            const action = window.shortcutActions.find(a => a.id === id);
            return action ? action.name : id;
        }

        function startRecording(id, slot) {
            recordingId = id;
            recordingSlot = slot;
            shortcutMessage = "Press the new shortcut for “" + actionName(id) + "” (Esc cancels).";
        }

        function stopRecording() {
            recordingId = "";
            recordingSlot = -1;
        }

        function normalizeShortcuts(map) {
            const out = {};
            for (const id in map) {
                const list = (map[id] || []).slice();
                while (list.length > 0 && list[list.length - 1] === "")
                    list.pop();
                out[id] = list;
            }
            return out;
        }

        function setShortcut(id, slot, sequence) {
            const map = JSON.parse(JSON.stringify(editShortcuts));
            // A key combination can only do one thing: take it away from anything else.
            if (sequence) {
                for (const other in map) {
                    map[other] = map[other].map((s, i) => {
                        if (s !== sequence || (other === id && i === slot))
                            return s;
                        shortcutMessage = displayShortcut(sequence) + " was removed from “" + actionName(other) + "”.";
                        return "";
                    });
                }
            }
            const list = (map[id] || []).slice();
            while (list.length <= slot) list.push("");
            list[slot] = sequence;
            map[id] = list;
            editShortcuts = normalizeShortcuts(map);
        }

        function recordKey(event) {
            const key = event.key, mods = event.modifiers;
            const modifierKeys = [Qt.Key_Shift, Qt.Key_Control, Qt.Key_Alt, Qt.Key_Meta, Qt.Key_AltGr,
                                  Qt.Key_CapsLock, Qt.Key_NumLock, Qt.Key_ScrollLock, Qt.Key_Super_L,
                                  Qt.Key_Super_R, Qt.Key_Hyper_L, Qt.Key_Hyper_R];
            if (modifierKeys.includes(key))
                return; // wait for the actual key
            const strong = mods & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier);
            if (key === Qt.Key_Escape && !strong && !(mods & Qt.ShiftModifier)) {
                stopRecording();
                shortcutMessage = "";
                return;
            }
            // Keys the terminal needs for typing must keep working: require Ctrl/Alt/Meta, except
            // for function keys and Shift with scrolling keys.
            const functionKey = key >= Qt.Key_F1 && key <= Qt.Key_F35;
            const shiftNavigation = (mods & Qt.ShiftModifier)
                && [Qt.Key_PageUp, Qt.Key_PageDown, Qt.Key_Home, Qt.Key_End, Qt.Key_Insert].includes(key);
            if (!strong && !functionKey && !shiftNavigation) {
                shortcutMessage = "Add Ctrl, Alt or Meta (or use a function key), so the key keeps working in the terminal.";
                return;
            }
            const sequence = session.keySequenceText(key, mods);
            shortcutMessage = "";
            setShortcut(recordingId, recordingSlot, sequence);
            stopRecording();
        }

        function displayShortcut(sequence) {
            return sequence && session ? session.keySequenceDisplay(sequence) : "";
        }

        title: "Settings"
        // Windows get an alpha channel (for the terminal's background opacity), so this one needs an
        // opaque background, and it must come from the same place as the controls' text colors (the
        // KDE style uses Kirigami's theme colors, which can differ from Qt's palette): a Pane.
        color: palette.window
        background: Pane {}
        transientParent: window
        modality: Qt.WindowModal
        flags: Qt.Dialog
        width: 900
        height: 720
        minimumWidth: 760
        minimumHeight: 520

        onAccepted: apply()

        // Apply: save and use the settings, keeping the window open. Cancel afterwards keeps what
        // was applied.
        function applyAndStay() {
            stopRecording();
            apply();
            // The working copies follow what was saved (file names may have changed with names).
            themeList = window.savedThemes();
            profileList = JSON.parse(JSON.stringify(window.profiles));
            defaultProfileEdit = window.defaultProfileId;
            if (!profileList.some(p => p.id === editProfileId))
                editProfileId = defaultProfileEdit;
            loadProfileControls(profileOf(editProfileId));
            editShortcuts = JSON.parse(JSON.stringify(window.shortcutMap));
            resetPending = false;
            resetProfileName = "";
            shortcutMessage = "";
            savedState = state();
            changed = false;
        }

        // Everything the pages can change, as text: compared with the state when Settings opened
        // (or after Apply) to know whether there is anything to apply. Polled lightly while open
        // instead of binding every control to a JSON.stringify() call.
        property string savedState: ""
        property bool changed: false

        function updateChanged() {
            changed = visible && state() !== savedState;
        }

        Timer {
            interval: 400
            repeat: true
            running: settingsDialog.visible && settingsDialog.active
            onTriggered: settingsDialog.updateChanged()
        }

        function state() {
            return JSON.stringify([
                rememberRadio.checked, maximizedRadio.checked, fixedRadio.checked, restoreSessionBox.checked,
                dropDownBox.checked, dropDownShortcutField.text, dropDownHeightBox.value, dropDownAutoHideBox.checked,
                columnsBox.value, rowsBox.value, tabBarBox.currentIndex, tabSizeBox.currentIndex, tabHeightBox.currentIndex, tabTitleField.text,
                newTabsDirBox.checked, confirmCloseBox.checked,
                sshSideBox.currentIndex, sshAnimateBox.checked, sshDurationBox.value,
                notifyCommandsBox.checked, notifySecondsBox.value, silenceSecondsBox.value,
                swapBox.checked, copyOnSelectBox.checked, warnPasteBox.checked,
                hidePointerBox.checked, wordSeparatorsField.text,
                // Profiles, with the edited one's values from the pages (picking another profile to
                // edit is not a change).
                currentProfiles(), defaultProfileEdit,
                themeList, editShortcuts, resetPending
            ]);
        }

        // Save every page to the settings and the profiles, and apply them to all terminals.
        function apply() {
            storeProfileControls();
            settings.swapMouseButtons = swapBox.checked;
            settings.restoreSession = restoreSessionBox.checked;
            settings.dropDown = dropDownBox.checked;
            settings.dropDownShortcut = dropDownShortcutField.text.trim() !== "" ? dropDownShortcutField.text.trim() : window.defaultDropDownShortcut;
            settings.dropDownHeight = dropDownHeightBox.value;
            settings.dropDownAutoHide = dropDownAutoHideBox.checked;
            settings.windowStartup = maximizedRadio.checked ? "maximized"
                                   : fixedRadio.checked ? "fixed" : "remember";
            settings.initialColumns = columnsBox.value;
            settings.initialRows = rowsBox.value;
            settings.tabBar = tabBarBox.currentIndex === 1 ? "multiple" : "always";
            settings.tabSize = window.tabSizes[tabSizeBox.currentIndex].id;
            settings.tabHeight = window.tabHeights[tabHeightBox.currentIndex].id;
            settings.tabTitleFormat = tabTitleField.text.trim() !== "" ? tabTitleField.text.trim() : "%d : %p";
            settings.newTabsInCurrentDirectory = newTabsDirBox.checked;
            settings.sshPanelSide = sshSideBox.currentIndex === 1 ? "right" : "left";
            settings.sshPanelAnimate = sshAnimateBox.checked;
            settings.sshPanelDuration = sshDurationBox.value;
            settings.confirmClose = confirmCloseBox.checked;
            settings.notifyCommands = notifyCommandsBox.checked;
            settings.notifyCommandSeconds = notifySecondsBox.value;
            settings.silenceSeconds = silenceSecondsBox.value;
            settings.copyOnSelect = copyOnSelectBox.checked;
            settings.warnMultilinePaste = warnPasteBox.checked;
            settings.hidePointerWhileTyping = hidePointerBox.checked;
            // Store "default" (empty) when unchanged, so it follows future defaults.
            settings.wordSeparators = wordSeparatorsField.text === session.defaultWordSeparators()
                                      ? "" : wordSeparatorsField.text;
            // User themes go to their files; their ids (file names) may change with their names,
            // and the profiles follow.
            const themeIds = window.saveUserThemes(themeList.filter(t => !t.builtin)
                                                   .map(t => ({ id: t.id, name: t.name, colors: t.colors })));
            const list = profileList.map(p => {
                const profile = Object.assign({}, p);
                if (themeIds && themeIds[profile.theme])
                    profile.theme = themeIds[profile.theme];
                return profile;
            });
            // Profiles go to their files too (ids follow names). Terminals keep their profile, or
            // use the default one if theirs was deleted.
            const ids = window.saveProfiles(list) || {};
            const newId = id => ids[id] !== undefined ? ids[id] : id;
            settings.defaultProfile = newId(defaultProfileEdit);
            editProfileId = newId(editProfileId);
            for (const pane of window.allPanes()) {
                const id = newId(pane.profileId);
                pane.profileId = window.profiles.some(p => p.id === id) ? id : window.defaultProfileId;
            }
            // Store "use the defaults" (empty) when nothing was customized, so a reset configuration
            // keeps following the built-in defaults.
            const normalized = normalizeShortcuts(editShortcuts);
            const shortcutsJson = JSON.stringify(normalized);
            settings.shortcuts = shortcutsJson === JSON.stringify(normalizeShortcuts(window.defaultShortcutMap(session)))
                                 ? "" : shortcutsJson;
            window.loadShortcuts(session);
            window.applySettingsToAll();
            window.updateTabTitles();
            // The other windows take the new settings too.
            WindowHub.announceSettingsChanged(window);
        }
        // Cancel: undo the live previews (themes, opacity).
        onRejected: window.applySettingsToAll()
        onVisibleChanged: {
            if (visible) {
                updateChanged();
                return;
            }
            changed = false;
            stopRecording();
            if (window.currentPane) {
                if (window.currentPane.searchOpen) window.currentPane.openSearch();
                else window.currentView.forceActiveFocus();
            }
        }

        // A shortcut slot: click it, then press the key combination.
        component ShortcutButton: Button {
            id: shortcutButton

            required property string actionId
            required property int slot
            readonly property bool recording: settingsDialog.recordingId === actionId
                                              && settingsDialog.recordingSlot === slot
            readonly property string sequence: (settingsDialog.editShortcuts[actionId] || [])[slot] || ""

            readonly property string label: recording ? "Press shortcut…"
                                                      : (sequence ? settingsDialog.displayShortcut(sequence) : "None")

            Layout.preferredWidth: Math.min(180, Math.max(120, Math.floor((settingsDialog.width - 460) / 2)))
            Accessible.name: label
            highlighted: recording

            // Plain label instead of the button text: the KDE style would underline accelerator
            // letters, which is confusing on a button that shows a key combination.
            Label {
                anchors.centerIn: parent
                width: parent.width - 12
                horizontalAlignment: Text.AlignHCenter
                elide: Text.ElideRight
                text: shortcutButton.label
                color: shortcutButton.highlighted
                       ? (window.isFluentWinUI3 && Application.styleHints.colorScheme === Qt.Dark
                          ? "black" : shortcutButton.palette.highlightedText)
                       : shortcutButton.palette.buttonText
                opacity: shortcutButton.sequence || shortcutButton.recording ? 1 : 0.6
            }
            onClicked: {
                settingsDialog.startRecording(actionId, slot);
                forceActiveFocus();
            }
            onActiveFocusChanged: if (!activeFocus && recording) settingsDialog.stopRecording()

            // Claim every key while recording, before shortcuts or the button itself see it.
            Keys.onShortcutOverride: event => event.accepted = recording
            Keys.onPressed: event => {
                if (!recording)
                    return;
                event.accepted = true;
                settingsDialog.recordKey(event);
            }
        }

        component PageTitle: Label {
            Layout.fillWidth: true
            Layout.bottomMargin: 6
            font.pointSize: Qt.application.font.pointSize * 1.35
        }

        component Hint: Label {
            Layout.columnSpan: 2
            Layout.fillWidth: true
            // Wrapped text: let the layout set the width, then size to the wrapped height.
            Layout.preferredWidth: 1
            wrapMode: Text.WordWrap
            opacity: 0.7
        }

        // A settings page: title plus content, scrollable when it doesn't fit.
        component SettingsPage: ScrollView {
            id: pageView

            default property alias content: pageColumn.data
            property string title
            property bool profilePage: false

            clip: true
            contentWidth: availableWidth

            ColumnLayout {
                id: pageColumn
                width: pageView.availableWidth
                       - (pageView.ScrollBar.vertical.visible ? pageView.ScrollBar.vertical.width + 4 : 0)
                spacing: 10

                PageHeader { title: pageView.title; profilePage: pageView.profilePage }
            }
        }

        // A page's title; the pages of a profile also get a chooser for which profile they edit.
        component PageHeader: RowLayout {
            id: pageHeader
            property string title
            property bool profilePage: false
            Layout.fillWidth: true
            Layout.bottomMargin: 6

            PageTitle {
                Layout.bottomMargin: 0
                text: pageHeader.title
            }
            Label {
                visible: pageHeader.profilePage
                text: "Profile:"
            }
            Loader {
                active: pageHeader.profilePage
                visible: active
                Layout.preferredWidth: active ? 200 : 0
                sourceComponent: ComboBox {
                    Component.onCompleted: window.usePlainPopupBackground(popup)
                    model: settingsDialog.profileList.map(p => p.name)
                    currentIndex: settingsDialog.profileList.findIndex(p => p.id === settingsDialog.editProfileId)
                    onActivated: index => {
                        settingsDialog.switchProfile(settingsDialog.profileList[index].id);
                        // Picking an entry replaces the binding; keep following the edited profile.
                        currentIndex = Qt.binding(() => settingsDialog.profileList.findIndex(
                            p => p.id === settingsDialog.editProfileId));
                    }
                }
            }
        }

        component FormGrid: GridLayout {
            Layout.fillWidth: true
            columns: 2
            columnSpacing: 12
            rowSpacing: 10
        }

        // A field label in a FormGrid: right-aligned next to its control, as in KDE's settings.
        component FormLabel: Label {
            Layout.alignment: Qt.AlignRight | Qt.AlignVCenter
            horizontalAlignment: Text.AlignRight
        }

        // An explanation under a control, in the control's column of a FormGrid (put an empty
        // Item before it, for the label column).
        component FieldHint: Label {
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            Layout.topMargin: -4
            wrapMode: Text.WordWrap
            opacity: 0.7
        }

        // Heading of a group of settings, with a line across the page.
        component SectionHeader: ColumnLayout {
            property alias text: headerLabel.text
            Layout.columnSpan: 2
            Layout.fillWidth: true
            Layout.topMargin: 8
            spacing: 4
            Label {
                id: headerLabel
                font.bold: true
            }
            Rectangle {
                Layout.fillWidth: true
                implicitHeight: 1
                color: palette.mid
                opacity: 0.6
            }
        }

        // Shown after "Defaults" until the dialog is closed.
        footer: ColumnLayout {
            spacing: 0
            Rectangle {
                Layout.fillWidth: true
                implicitHeight: 1
                visible: window.isFluentWinUI3
                color: Application.styleHints.colorScheme === Qt.Light ? "#0F000000" : "#15FFFFFF"
            }
            Label {
                Layout.fillWidth: true
                Layout.leftMargin: 12
                Layout.rightMargin: 12
                Layout.topMargin: 6
                visible: settingsDialog.resetPending
                wrapMode: Text.WordWrap
                text: "All application settings and the profile “" + settingsDialog.resetProfileName
                      + "” were reset to their defaults. Press OK or Apply to use them, or Cancel to "
                      + "keep your current settings."
            }
            // Defaults at the far left, away from OK/Apply/Cancel (as in KDE's settings windows),
            // and it asks first.
            RowLayout {
                Layout.fillWidth: true
                Layout.margins: 12
                spacing: 8

                Button {
                    text: "Defaults…"
                    icon.name: "document-revert"
                    onClicked: resetConfirm.open()
                    ToolTip.visible: hovered
                    ToolTip.delay: 600
                    ToolTip.text: "Reset the application settings and this profile to their defaults"
                }

                Item { Layout.fillWidth: true }

                DialogButtonBox {
                    standardButtons: DialogButtonBox.Ok | DialogButtonBox.Apply | DialogButtonBox.Cancel
                    onAccepted: settingsDialog.accept()
                    onApplied: settingsDialog.applyAndStay()
                    // OK and Apply only when something was changed (Cancel closes otherwise).
                    Component.onCompleted: {
                        // FluentWinUI3 styles DialogButtonBox as an 81px ContentDialog footer bar;
                        // inside this RowLayout, drop that redundant panel so both sides align.
                        if (window.isFluentWinUI3) {
                            padding = 0;
                            const previous = background;
                            background = null;
                            if (previous)
                                previous.destroy();
                        }
                        for (const button of [DialogButtonBox.Ok, DialogButtonBox.Apply])
                            standardButton(button).enabled = Qt.binding(() => settingsDialog.changed);
                    }
                    onRejected: settingsDialog.reject()
                }
            }
        }

        // A message inside Settings (a dialog in the main window would be hidden behind it).
        Dialog {
            id: themeMessage
            property alias text: themeMessageLabel.text
            function show(heading, message) {
                title = heading;
                text = message;
                open();
            }
            parent: Overlay.overlay
            anchors.centerIn: parent
            width: Math.min(460, settingsDialog.width - 40)
            modal: true
            focus: true
            onOpened: themeMessageOkButton.forceActiveFocus()
            Label {
                id: themeMessageLabel
                width: parent.width
                wrapMode: Text.WordWrap
            }
            footer: DialogButtonBox {
                Button {
                    id: themeMessageOkButton
                    text: "OK"
                    icon.name: "dialog-ok"
                    highlighted: window.isFluentWinUI3
                    DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole
                    Keys.onReturnPressed: themeMessage.accept()
                    Keys.onEnterPressed: themeMessage.accept()
                }
            }
        }

        // "Defaults…" asks first. Nothing is saved until OK or Apply either way.
        Dialog {
            id: resetConfirm
            title: "Restore Defaults?"
            parent: Overlay.overlay
            anchors.centerIn: parent
            width: Math.min(460, settingsDialog.width - 40)
            modal: true
            focus: true

            onAccepted: settingsDialog.loadDefaults()
            onOpened: keepButton.forceActiveFocus()

            Label {
                width: parent.width
                wrapMode: Text.WordWrap
                text: "This resets all application settings (Startup, Interaction, Tabs & Panes and "
                      + "Keyboard Shortcuts) and the profile “" + settingsDialog.editProfileName
                      + "” to their defaults. Your other profiles and your themes are kept.\n\n"
                      + "Nothing is saved until you press OK or Apply; Cancel in Settings still "
                      + "keeps your current settings."
            }

            footer: DialogButtonBox {
                Button {
                    id: restoreDefaultsButton
                    text: "Restore Defaults"
                    icon.name: "document-revert"
                    highlighted: window.isFluentWinUI3
                    DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole
                    Keys.onReturnPressed: resetConfirm.accept()
                    Keys.onEnterPressed: resetConfirm.accept()
                    Keys.onLeftPressed: keepButton.forceActiveFocus()
                    Keys.onRightPressed: keepButton.forceActiveFocus()
                }
                Button {
                    id: keepButton
                    text: "Cancel"
                    icon.name: "dialog-cancel"
                    DialogButtonBox.buttonRole: DialogButtonBox.RejectRole
                    Keys.onReturnPressed: resetConfirm.reject()
                    Keys.onEnterPressed: resetConfirm.reject()
                    Keys.onLeftPressed: restoreDefaultsButton.forceActiveFocus()
                    Keys.onRightPressed: restoreDefaultsButton.forceActiveFocus()
                }
            }
        }

        RowLayout {
            anchors.fill: parent
            anchors.margins: 12
            spacing: 12

            // Category list: a search field, then the categories under their group headers.
            Frame {
                Layout.fillHeight: true
                Layout.preferredWidth: 220
                topPadding: 1
                bottomPadding: 1
                leftPadding: 1
                rightPadding: 1

                ColumnLayout {
                    anchors.fill: parent
                    spacing: 0

                    TextField {
                        id: categorySearch
                        Layout.fillWidth: true
                        Layout.margins: 6
                        placeholderText: "Search…"
                        onTextChanged: settingsDialog.categoryFilter = text
                        Keys.onDownPressed: categoryList.forceActiveFocus()
                    }

                    ListView {
                        id: categoryList
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        clip: true
                        model: settingsDialog.categoryRows
                        keyNavigationEnabled: false
                        // Arrow keys move between pages, skipping the group headers.
                        Keys.onUpPressed: step(-1)
                        Keys.onDownPressed: step(1)

                        function step(delta) {
                            const pages = settingsDialog.categoryRows.filter(r => !r.header).map(r => r.page);
                            const at = pages.indexOf(settingsDialog.currentPage);
                            const next = at + delta;
                            if (next >= 0 && next < pages.length)
                                settingsDialog.currentPage = pages[next];
                            else if (next < 0)
                                categorySearch.forceActiveFocus();
                        }

                        delegate: Item {
                            id: categoryRow
                            required property var modelData
                            required property int index
                            // Groups are set apart with a line, more room and smaller capitals, and the
                            // entries are indented under them (on every platform). The selected entry
                            // gets a thin accent bar: Qt's Windows 11 style draws one itself, other
                            // styles get it drawn here instead of their filled highlight.
                            readonly property bool fluent: true
                            readonly property bool styleDrawsAccent: window.isFluentWinUI3
                            readonly property bool selected: modelData.page === settingsDialog.currentPage
                            width: ListView.view.width
                            implicitHeight: modelData.header ? categoryGroupLabel.implicitHeight + (fluent ? 22 : 14)
                                                              : categoryItem.implicitHeight

                            Rectangle {
                                visible: categoryRow.fluent && categoryRow.modelData.header === true
                                         && categoryRow.index > 0
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.top: parent.top
                                anchors.leftMargin: 10
                                anchors.rightMargin: 10
                                anchors.topMargin: 6
                                height: 1
                                color: Qt.rgba(categoryGroupLabel.color.r, categoryGroupLabel.color.g, categoryGroupLabel.color.b, 0.15)
                            }
                            Label {
                                id: categoryGroupLabel
                                visible: categoryRow.modelData.header === true
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.bottom: parent.bottom
                                anchors.leftMargin: 10
                                anchors.rightMargin: 10
                                anchors.bottomMargin: categoryRow.fluent ? 4 : 3
                                elide: Text.ElideRight
                                readonly property string headingText: categoryRow.modelData.isProfileGroup
                                    ? "Profile “" + settingsDialog.editProfileName + "”"
                                    : categoryRow.modelData.name
                                text: categoryRow.fluent ? headingText.toUpperCase() : headingText
                                font.bold: true
                                Component.onCompleted: {
                                    if (!categoryRow.fluent)
                                        return;
                                    font.pointSize = font.pointSize * 0.8;
                                    font.letterSpacing = 0.6;
                                }
                                opacity: categoryRow.fluent ? 0.6 : 0.7
                            }
                            ItemDelegate {
                                id: categoryItem
                                visible: categoryRow.modelData.header !== true
                                x: categoryRow.fluent ? 8 : 0
                                width: parent.width - x
                                // "&&": an "&" in a name is shown, not a keyboard accelerator (Fluent,
                                // Fusion). The KDE style shows the text as it is.
                                text: window.escapeAmpersand(categoryRow.modelData.name)
                                // Monochrome icons, as on Windows: there the bundled icons hold them
                                // under these names (assets/icon-themes/README.md); the desktop's
                                // theme has them under their own names.
                                icon.name: {
                                    const name = categoryRow.modelData.icon || "";
                                    if (Qt.platform.os === "windows")
                                        return name;
                                    const monochrome = {
                                        "utilities-terminal": "utilities-terminal-symbolic",
                                        "preferences-desktop-color": "color-picker",
                                        "preferences-desktop-font": "font",
                                        "preferences-desktop-keyboard-shortcut": "input-keyboard",
                                        "preferences-system": "settings-configure"
                                    };
                                    return monochrome[name] || name;
                                }
                                // (Some styles, Fluent on Windows, put the icon right against the text:
                                // the spacing is set in Component.onCompleted below.)
                                focusPolicy: Qt.NoFocus
                                highlighted: categoryRow.selected && categoryRow.styleDrawsAccent
                                onClicked: settingsDialog.currentPage = categoryRow.modelData.page
                                // Other styles: their own entry background (Fusion paints every entry)
                                // gives way to the fill below.
                                Component.onCompleted: {
                                    if (spacing < 6)
                                        spacing = 6;
                                    if (!categoryRow.styleDrawsAccent && background)
                                        background.visible = false;
                                    // Small icons, as Fluent uses on Windows (the KDE style asks for
                                    // bigger, full-color ones).
                                    if (Qt.platform.os !== "windows") {
                                        icon.width = 16;
                                        icon.height = 16;
                                    }
                                }

                                // Other styles: a subtle fill (lighter on hover) and the accent bar on
                                // the left.
                                Rectangle {
                                    z: -1
                                    visible: !categoryRow.styleDrawsAccent && (categoryRow.selected || categoryItem.hovered)
                                    anchors.fill: parent
                                    anchors.margins: 2
                                    radius: 5
                                    color: {
                                        const text = categoryItem.palette.text;
                                        return Qt.tint(categoryItem.palette.window,
                                                       Qt.rgba(text.r, text.g, text.b, categoryRow.selected ? 0.09 : 0.05));
                                    }
                                }
                                Rectangle {
                                    visible: categoryRow.selected && !categoryRow.styleDrawsAccent
                                    x: 4
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: 3
                                    height: parent.height * 0.5
                                    radius: 1.5
                                    color: categoryItem.palette.highlight
                                }
                            }
                        }
                    }

                    Label {
                        Layout.fillWidth: true
                        Layout.margins: 10
                        visible: settingsDialog.categoryRows.length === 0
                        wrapMode: Text.WordWrap
                        horizontalAlignment: Text.AlignHCenter
                        opacity: 0.7
                        text: "No settings match"
                    }
                }
            }

            StackLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                currentIndex: settingsDialog.currentPage

                // Startup.
                SettingsPage {
                    title: "Startup"

                    FormGrid {
                        SectionHeader { text: "Window" }
                        FormLabel { text: "Window size:"; Layout.alignment: Qt.AlignRight | Qt.AlignTop; Layout.topMargin: 6 }
                        ColumnLayout {
                            Layout.fillWidth: true
                            ButtonGroup { id: startupGroup }
                            RadioButton {
                                id: rememberRadio
                                ButtonGroup.group: startupGroup
                                text: "Remember the last window size"
                            }
                            RadioButton {
                                id: maximizedRadio
                                ButtonGroup.group: startupGroup
                                text: "Start maximized"
                            }
                            Flow {
                                Layout.fillWidth: true
                                spacing: 6
                                RadioButton {
                                    id: fixedRadio
                                    ButtonGroup.group: startupGroup
                                    text: "Open with a size of"
                                }
                                RowLayout {
                                    spacing: 6
                                    SpinBox {
                                        id: columnsBox
                                        Layout.preferredWidth: 104
                                        from: 20
                                        to: 500
                                        editable: true
                                        enabled: fixedRadio.checked
                                    }
                                    Label { text: "columns ×" }
                                    SpinBox {
                                        id: rowsBox
                                        Layout.preferredWidth: 104
                                        from: 5
                                        to: 200
                                        editable: true
                                        enabled: fixedRadio.checked
                                    }
                                    Label { text: "rows" }
                                }
                            }
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: maximizedRadio.checked
                                  ? "The window always opens maximized. Takes effect the next time it starts."
                                  : fixedRadio.checked
                                    ? "The window opens just large enough for that many columns and rows "
                                      + "(80 × 24 is the classic terminal size). Takes effect the next time it starts."
                                    : "The window opens with the size it had when you last used it, maximized "
                                      + "if it was maximized."
                        }

                        SectionHeader { text: "Tabs" }
                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: restoreSessionBox
                            text: "Reopen the tabs and panes from last time"
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: "Tabs, split panes (with their sizes), folders, profiles and tab titles "
                                  + "come back; each terminal starts a new shell in its folder (programs "
                                  + "that were running aren't restarted). Closing the last tab yourself "
                                  + "starts fresh next time."
                        }

                        SectionHeader { text: "Drop-down Terminal" }
                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: dropDownBox
                            enabled: dropDown.available
                            text: "Drop down from the top of the screen with a global shortcut (like Yakuake)"
                        }
                        FormLabel { text: "Shortcut:" }
                        TextField {
                            id: dropDownShortcutField
                            enabled: dropDownBox.checked
                            placeholderText: window.defaultDropDownShortcut
                            Layout.preferredWidth: 200
                        }
                        FormLabel { text: "Height:" }
                        RowLayout {
                            enabled: dropDownBox.checked
                            SpinBox {
                                id: dropDownHeightBox
                                from: 10
                                to: 100
                                stepSize: 5
                                editable: true
                            }
                            Label { text: "% of the screen" }
                        }
                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: dropDownAutoHideBox
                            enabled: dropDownBox.checked
                            text: "Hide when another application is used"
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: Qt.platform.os === "windows"
                                  ? "The shortcut shows the terminal, or hides it (e.g. Ctrl+Shift+F12, Alt+F12, Meta+Return "
                                    + "for Win+Enter). It doesn't work if another application uses the same "
                                    + "shortcut. Takes effect the next time Tenebraetermy starts."
                                  : dropDown.available
                                  ? "The shortcut shows the terminal, or hides it (e.g. F12, Meta+Return; it also "
                                    + "appears in KDE's Shortcuts settings). Takes effect the next time "
                                    + "Tenebraetermy starts."
                                  : "Needs a Wayland desktop with layer-shell support (e.g. KDE Plasma), and "
                                    + "Tenebraetermy built with layer-shell-qt and KGlobalAccel."
                        }
                    }
                }

                // Interaction.
                SettingsPage {
                    title: "Interaction"

                    FormGrid {
                        SectionHeader { text: "Selection & Clipboard" }
                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: copyOnSelectBox
                            text: "Copy selected text to the clipboard automatically"
                        }
                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: warnPasteBox
                            text: "Ask before pasting text with several lines"
                        }
                        FormLabel { text: "Word separators:" }
                        RowLayout {
                            Layout.fillWidth: true
                            TextField {
                                id: wordSeparatorsField
                                Layout.fillWidth: true
                                font.family: "monospace"
                            }
                            ToolButton {
                                icon.name: "edit-undo"
                                text: "Default Word Separators"
                                display: AbstractButton.IconOnly
                                onClicked: wordSeparatorsField.text = settingsDialog.session.defaultWordSeparators()
                                ToolTip.visible: hovered
                                ToolTip.delay: 600
                                ToolTip.text: "Restore the default separators"
                            }
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: "Double-click selects a word; these characters end it. Triple-click selects a "
                                  + "whole line. In programs that use the mouse (vim, htop…), hold Shift to "
                                  + "select text or open the menu."
                        }

                        SectionHeader { text: "Mouse" }
                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: swapBox
                            text: "Swap middle and right mouse buttons"
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: swapBox.checked
                                  ? "Middle button opens the context menu, right button pastes from the clipboard."
                                  : "Right button opens the context menu, middle button pastes from the clipboard."
                        }
                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: hidePointerBox
                            text: "Hide the mouse pointer while typing"
                        }

                        SectionHeader { text: "Closing" }
                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: confirmCloseBox
                            text: "Ask before closing a tab, pane or the window while a program is running"
                        }

                        SectionHeader { text: "Notifications" }
                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: notifyCommandsBox
                            text: "Notify when a command finishes in the background"
                        }
                        FormLabel { text: "If it ran at least:" }
                        RowLayout {
                            enabled: notifyCommandsBox.checked
                            SpinBox {
                                id: notifySecondsBox
                                from: 0
                                to: 3600
                                editable: true
                            }
                            Label { text: "seconds" }
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: "Needs shell integration (see the README). “In the background” means "
                                  + "in another tab, or while the window isn't active."
                        }
                        FormLabel { text: "Silence after:" }
                        RowLayout {
                            SpinBox {
                                id: silenceSecondsBox
                                from: 1
                                to: 3600
                                editable: true
                            }
                            Label { text: "seconds without output" }
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: "Right-click a tab → Monitor for Activity / Silence to be told when it "
                                  + "starts printing, or goes quiet, while you're elsewhere."
                        }
                    }
                }

                // Tabs & panes.
                SettingsPage {
                    title: "Tabs & Panes"

                    FormGrid {
                        SectionHeader { text: "Tab Bar" }
                        FormLabel { text: "Show the tab bar:" }
                        ComboBox {
                            Component.onCompleted: window.usePlainPopupBackground(popup)
                            id: tabBarBox
                            implicitContentWidthPolicy: ComboBox.WidestText
                            model: ["Always", "Only with more than one tab"]
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: "When the tab bar is hidden, use the keyboard shortcuts for new tabs and Find."
                        }

                        FormLabel { text: "Tab size:" }
                        RowLayout {
                            Label { text: "Width" }
                            ComboBox {
                                Component.onCompleted: window.usePlainPopupBackground(popup)
                                id: tabSizeBox
                                implicitContentWidthPolicy: ComboBox.WidestText
                                model: window.tabSizes.map(size => size.id === "normal" ? size.name + " (default)" : size.name)
                            }
                            Label {
                                Layout.leftMargin: 8
                                text: "Height"
                            }
                            ComboBox {
                                Component.onCompleted: window.usePlainPopupBackground(popup)
                                id: tabHeightBox
                                implicitContentWidthPolicy: ComboBox.WidestText
                                model: window.tabHeights.map(size => size.id === "normal" ? size.name + " (default)" : size.name)
                            }
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: "Titles that don't fit get a shorter folder path."
                        }

                        FormLabel { text: "Tab title:" }
                        RowLayout {
                            Layout.fillWidth: true
                            TextField {
                                id: tabTitleField
                                Layout.fillWidth: true
                                placeholderText: "%d : %p"
                            }
                            ComboBox {
                                Component.onCompleted: window.usePlainPopupBackground(popup)
                                id: tabTitlePresets
                                // Common formats; picking one fills the field.
                                readonly property var formats: ["%d : %p", "%D : %p", "%p:%D", "%t", "%p", "%d", "%n: %t", "%D"]
                                model: ["Folder : program (Konsole, default)", "Full path : program", "Program:path",
                                        "Title from the shell", "Program", "Folder", "Number: title", "Folder path"]
                                displayText: "Presets"
                                popup.width: Math.max(width, 250)
                                onActivated: index => tabTitleField.text = formats[index]
                            }
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: "%t title set by the shell or program, %p program running, %d current "
                                  + "folder name, %D folder path (~ for home; shortened when a tab is too "
                                  + "narrow), %n tab number. Right-click or double-click a tab to give it its "
                                  + "own title."
                        }

                        SectionHeader { text: "New Tabs & Panes" }
                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: newTabsDirBox
                            text: "Open in the current terminal's folder"
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: "Otherwise they start in the folder set on the Command page."
                        }

                        SectionHeader { text: "SSH Sessions Panel" }
                        FormLabel { text: "Show on the:" }
                        ComboBox {
                            Component.onCompleted: window.usePlainPopupBackground(popup)
                            id: sshSideBox
                            implicitContentWidthPolicy: ComboBox.WidestText
                            model: ["Left side", "Right side"]
                        }
                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: sshAnimateBox
                            text: "Slide in and out"
                        }
                        FormLabel {
                            text: "Animation length:"
                            enabled: sshAnimateBox.checked
                        }
                        RowLayout {
                            enabled: sshAnimateBox.checked
                            SpinBox {
                                id: sshDurationBox
                                from: 50
                                to: 2000
                                stepSize: 50
                                editable: true
                            }
                            Label { text: "ms" }
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: "Lower is faster. The panel lists your servers: open it with "
                                  + (window.displayShortcut(window.shortcutFor("ssh-panel")) || "its shortcut")
                                  + " or the button on the tab bar."
                        }
                    }
                }

                // Keyboard shortcuts.
                ColumnLayout {
                    spacing: 8

                    PageTitle { text: "Keyboard Shortcuts" }

                    Hint {
                        text: "Click a shortcut, then press the new key combination. Esc cancels."
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        Layout.rightMargin: shortcutScrollBar.width
                        Label { text: "Action"; font.bold: true; Layout.fillWidth: true }
                        Label { text: "Shortcut"; font.bold: true; Layout.preferredWidth: 180 + 4 + clearWidth.width }
                        Label { text: "Alternate"; font.bold: true; Layout.preferredWidth: 180 + 4 + clearWidth.width }
                        // Measures the clear buttons, so the headers line up with the columns.
                        ToolButton { id: clearWidth; icon.name: settingsDialog.clearIcon; visible: false }
                    }

                    ListView {
                        id: shortcutList
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        clip: true
                        spacing: 2
                        model: window.shortcutActions
                        ScrollBar.vertical: ScrollBar { id: shortcutScrollBar }

                        delegate: RowLayout {
                            id: row
                            required property var modelData
                            width: ListView.view.width - shortcutScrollBar.width

                            Label {
                                Layout.fillWidth: true
                                text: row.modelData.name
                                elide: Text.ElideRight
                            }

                            Repeater {
                                model: 2
                                delegate: RowLayout {
                                    id: slotRow
                                    required property int index
                                    readonly property bool hasShortcut:
                                        ((settingsDialog.editShortcuts[row.modelData.id] || [])[index] || "") !== ""
                                    spacing: 4

                                    ShortcutButton {
                                        actionId: row.modelData.id
                                        slot: slotRow.index
                                    }
                                    ToolButton {
                                        icon.name: settingsDialog.clearIcon
                                        text: "Remove Shortcut"
                                        display: AbstractButton.IconOnly
                                        focusPolicy: Qt.NoFocus
                                        enabled: slotRow.hasShortcut
                                        opacity: enabled ? 1 : 0.3
                                        onClicked: settingsDialog.setShortcut(row.modelData.id, slotRow.index, "")
                                        ToolTip.visible: hovered
                                        ToolTip.delay: 600
                                        ToolTip.text: "Remove this shortcut"
                                    }
                                }
                            }
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        Label {
                            Layout.fillWidth: true
                            Layout.preferredWidth: 1
                            wrapMode: Text.WordWrap
                            text: settingsDialog.shortcutMessage
                        }
                        Button {
                            text: "Restore Default Shortcuts"
                            icon.name: "edit-undo"
                            onClicked: {
                                settingsDialog.stopRecording();
                                settingsDialog.editShortcuts = window.defaultShortcutMap(settingsDialog.session);
                                settingsDialog.shortcutMessage = "Default shortcuts restored (applied when you press OK).";
                            }
                        }
                    }
                }

                // Appearance: text and cursor.
                SettingsPage {
                    title: "Appearance"
                    profilePage: true

                    FormGrid {
                        // Preview: a real terminal view (no shell) showing sample output, so it is
                        // rendered exactly like the terminal. Follows the controls live.
                        Frame {
                            id: fontPreviewFrame
                            Layout.columnSpan: 2
                            Layout.fillWidth: true
                            Layout.preferredHeight: fontPreviewLoader.height + topPadding + bottomPadding
                            topPadding: 1
                            bottomPadding: 1
                            leftPadding: 1
                            rightPadding: 1

                            function schedulePreview() {
                                if (fontPreviewLoader.item)
                                    fontPreviewLoader.item.scheduleRefresh();
                            }

                            Loader {
                                id: fontPreviewLoader
                                width: parent.width
                                height: item ? item.neededHeight : 90
                                active: settingsDialog.visible && settingsDialog.currentPage === 4

                                sourceComponent: TerminalView {
                                    id: fontPreview
                                    implicitHeight: neededHeight

                                    // Sample text; the height fits all of it (long lines wrap with big
                                    // fonts), following the font and spacing.
                                    readonly property string sampleText:
                                        "\x1b[?25lThe quick brown fox jumps over the lazy dog  0O 1lI {}[] -> != =>\n"
                                        + "\x1b[32muser@host\x1b[0m:\x1b[34m~/projects\x1b[0m$ ls --color\n"
                                        + "\x1b[1;34msrc\x1b[0m  build.sh  \x1b[1mbold\x1b[0m  \x1b[3mitalic\x1b[0m  "
                                        + "\x1b[31merror\x1b[0m  \x1b[33mwarning\x1b[0m  ┌─┬─┐ ░▒▓█\n"
                                        + "\x1b[32muser@host\x1b[0m:\x1b[34m~/projects\x1b[0m$"
                                    property real neededHeight: 90
                                    property bool refreshQueued: false

                                    // Terminal rows the sample takes at the current cell size.
                                    function rowsNeeded() {
                                        const ten = session.gridPixelSize(10, 1);
                                        const cell = (session.gridPixelSize(20, 1).width - ten.width) / 10;
                                        if (!(cell > 0))
                                            return 4;
                                        const columns = Math.max(1, Math.floor((width - (ten.width - 10 * cell)) / cell));
                                        return fontPreview.sampleText.replace(/\x1b\[[0-9;?]*[A-Za-z]/g, "").split("\n")
                                            .reduce((rows, line) => rows + Math.max(1, Math.ceil(Array.from(line).length / columns)), 0);
                                    }

                                    anchors.fill: parent
                                    // Display only: no keyboard focus, no clicks.
                                    enabled: false

                                    function scheduleRefresh() {
                                        if (refreshQueued)
                                            return;
                                        refreshQueued = true;
                                        Qt.callLater(() => {
                                            refreshQueued = false;
                                            refresh();
                                        });
                                    }

                                    function refresh() {
                                        if (!settingsDialog.visible)
                                            return;
                                        session.applySettings(fontBox.currentText, sizeBox.value, false, 100);
                                        session.setTextLayout(lineSpacingBox.value, paddingBox.value, boldBrightBox.checked);
                                        session.setLigatures(ligaturesBox.checked);
                                        session.setThemeColors(settingsDialog.themeColors(settingsDialog.selectedTheme));
                                        // Always opaque: with a see-through background, the Settings window
                                        // behind the preview would tint it (the terminal shows the desktop
                                        // instead) and the text would look different. Opacity is previewed
                                        // on the terminals themselves.
                                        session.setBackgroundOpacity(1);
                                        const size = session.gridPixelSize(10, rowsNeeded());
                                        if (size.height > 0)
                                            neededHeight = Math.ceil(size.height);
                                    }

                                    Component.onCompleted: {
                                        session.setCursorStyle(0, false);
                                        session.setDisplayText(fontPreview.sampleText);
                                        refresh();
                                    }
                                    onWidthChanged: scheduleRefresh()

                                    Connections {
                                        target: fontPreview.session
                                        // Cell size known (or changed): fit the preview's height to the rows.
                                        function onScreenLinesChanged() { fontPreview.scheduleRefresh() }
                                    }
                                }
                            }

                            // Everything the preview depends on.
                            Connections {
                                target: fontBox
                                function onCurrentTextChanged() { fontPreviewFrame.schedulePreview() }
                            }
                            Connections {
                                target: sizeBox
                                function onValueChanged() { fontPreviewFrame.schedulePreview() }
                            }
                            Connections {
                                target: lineSpacingBox
                                function onValueChanged() { fontPreviewFrame.schedulePreview() }
                            }
                            Connections {
                                target: paddingBox
                                function onValueChanged() { fontPreviewFrame.schedulePreview() }
                            }
                            Connections {
                                target: boldBrightBox
                                function onCheckedChanged() { fontPreviewFrame.schedulePreview() }
                            }
                            Connections {
                                target: ligaturesBox
                                function onCheckedChanged() { fontPreviewFrame.schedulePreview() }
                            }
                            Connections {
                                target: settingsDialog
                                function onSelectedThemeChanged() { fontPreviewFrame.schedulePreview() }
                                function onThemeListChanged() { fontPreviewFrame.schedulePreview() }
                                function onVisibleChanged() { fontPreviewFrame.schedulePreview() }
                            }
                        }
                        SectionHeader { text: "Font" }
                        FormLabel { text: "Font:" }
                        ComboBox {
                            Component.onCompleted: window.usePlainPopupBackground(popup)
                            id: fontBox
                            Layout.fillWidth: true
                            model: settingsDialog.families
                        }

                        FormLabel { text: "Size:" }
                        SpinBox {
                            id: sizeBox
                            from: 6
                            to: 48
                            editable: true
                        }

                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: boldBrightBox
                            text: "Show bold text in bright colors"
                        }

                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: ligaturesBox
                            text: "Draw ligatures (->, !=, => as one symbol, in fonts that have them)"
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: "For fonts with programming ligatures, e.g. Fira Code, JetBrains Mono or "
                                  + "Cascadia Code. Each symbol keeps its own cell."
                        }

                        SectionHeader { text: "Spacing" }
                        FormLabel { text: "Line spacing:" }
                        RowLayout {
                            SpinBox {
                                id: lineSpacingBox
                                from: 0
                                to: 20
                                editable: true
                            }
                            Label { text: "pixels" }
                        }

                        FormLabel { text: "Padding:" }
                        RowLayout {
                            SpinBox {
                                id: paddingBox
                                from: 0
                                to: 40
                                editable: true
                            }
                            Label { text: "pixels around the text" }
                        }

                        SectionHeader { text: "Cursor" }
                        FormLabel { text: "Shape:" }
                        RowLayout {
                            spacing: 16
                            RadioButton { id: cursorBlockRadio; text: "█  Block" }
                            RadioButton { id: cursorBeamRadio; text: "▏  I-beam" }
                            RadioButton { id: cursorUnderlineRadio; text: "▁  Underline" }
                        }

                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: cursorBlinkBox
                            text: "Blinking cursor"
                        }

                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: "Programs such as vim can still change the cursor while they run."
                        }
                    }
                }


                // Colors & Background.
                SettingsPage {
                    title: "Colors"
                    profilePage: true

                    Hint {
                        text: "Colors used inside the terminal. Click a theme to preview it. Built-in "
                              + "themes can't be changed: Copy one (or double-click it) to make your own "
                              + "version. Your themes can be edited (double-click), renamed or deleted. "
                              + "Cancel undoes all changes."
                    }

                    GridView {
                        id: themeGrid
                        Layout.fillWidth: true
                        Layout.preferredHeight: 270
                        Layout.minimumHeight: 200
                        clip: true
                        cellWidth: Math.floor((width - themeScrollBar.width) / 2)
                        cellHeight: 132
                        model: settingsDialog.themeList
                        ScrollBar.vertical: ScrollBar { id: themeScrollBar }
                        // Scrolling only works once the page is shown and laid out.
                        onVisibleChanged: if (visible) settingsDialog.revealSelectedTheme()

                        // A card drawn in the theme's own colors.
                        delegate: Item {
                            id: card
                            required property var modelData
                            required property int index
                            readonly property var colors: modelData.colors
                            readonly property bool selected: settingsDialog.selectedTheme === modelData.id

                            width: themeGrid.cellWidth
                            height: themeGrid.cellHeight

                            Rectangle {
                                anchors.fill: parent
                                anchors.margins: 6
                                radius: 6
                                color: card.colors[0]
                                border.width: card.selected ? 3 : 1
                                border.color: card.selected ? settingsDialog.palette.highlight
                                                            : Qt.rgba(0.5, 0.5, 0.5, 0.45)

                                ColumnLayout {
                                    anchors.fill: parent
                                    anchors.margins: 12
                                    spacing: 6

                                    RowLayout {
                                        Layout.fillWidth: true
                                        Label {
                                            Layout.fillWidth: true
                                            text: card.modelData.name + (card.index === 0 ? "  (default)" : "")
                                            color: card.colors[1]
                                            font.bold: true
                                            elide: Text.ElideRight
                                        }
                                        // "custom" marks the user's own themes.
                                        Label {
                                            visible: !card.modelData.builtin
                                            text: "custom"
                                            color: card.colors[1]
                                            opacity: 0.6
                                            font.italic: true
                                        }
                                        Label {
                                            visible: card.selected
                                            text: "✔"
                                            color: settingsDialog.palette.highlight
                                            font.bold: true
                                        }
                                    }

                                    // A sample prompt using the theme's green, blue and cursor colors.
                                    Text {
                                        Layout.fillWidth: true
                                        textFormat: Text.StyledText
                                        font.family: fontBox.currentText
                                        elide: Text.ElideRight
                                        color: card.colors[1]
                                        text: "<font color='" + card.colors[6] + "'>user@host</font>:"
                                              + "<font color='" + card.colors[8] + "'>~/src</font>$ ls "
                                              + "<font color='" + card.colors[2] + "'>█</font>"
                                    }

                                    // The 16 ANSI colors: normal row, then bright row.
                                    Repeater {
                                        model: 2
                                        delegate: Row {
                                            id: swatchRow
                                            required property int index
                                            spacing: 3
                                            Repeater {
                                                model: 8
                                                delegate: Rectangle {
                                                    required property int index
                                                    width: 20
                                                    height: 12
                                                    radius: 2
                                                    color: card.colors[4 + swatchRow.index * 8 + index]
                                                    border.width: 1
                                                    border.color: Qt.rgba(0.5, 0.5, 0.5, 0.35)
                                                }
                                            }
                                        }
                                    }

                                    Item { Layout.fillHeight: true }
                                }

                                TapHandler {
                                    onTapped: settingsDialog.selectTheme(card.modelData.id)
                                    // Built-in themes can't be changed: double-click copies them.
                                    onDoubleTapped: card.modelData.builtin
                                                    ? settingsDialog.copyTheme(card.modelData.id)
                                                    : settingsDialog.openThemeEditor(card.modelData.id)
                                }
                            }
                        }
                    }

                    Flow {
                        id: themeActions
                        Layout.fillWidth: true
                        spacing: 6
                        readonly property var current: settingsDialog.themeById(settingsDialog.selectedTheme)

                        Button {
                            text: "New…"
                            icon.name: "list-add"
                            onClicked: settingsDialog.newTheme()
                        }
                        Button {
                            text: "Copy…"
                            icon.name: "edit-copy"
                            enabled: themeActions.current !== null
                            onClicked: settingsDialog.copyTheme(settingsDialog.selectedTheme)
                        }
                        Button {
                            text: "Edit…"
                            icon.name: "document-edit"
                            enabled: themeActions.current !== null && !themeActions.current.builtin
                            onClicked: settingsDialog.openThemeEditor(settingsDialog.selectedTheme)
                        }
                        Button {
                            text: "Import…"
                            icon.name: "document-import"
                            onClicked: themeImportDialog.open()
                            ToolTip.visible: hovered
                            ToolTip.delay: 600
                            ToolTip.text: "Themes from iTerm2, Alacritty, Base16, Konsole or Windows Terminal"
                        }
                        Button {
                            text: "Export…"
                            icon.name: "document-export"
                            enabled: themeActions.current !== null
                            onClicked: settingsDialog.exportSelectedTheme()
                        }
                        Button {
                            text: "Delete"
                            icon.name: "edit-delete"
                            visible: themeActions.current !== null && !themeActions.current.builtin
                            onClicked: settingsDialog.deleteTheme(settingsDialog.selectedTheme)
                        }
                    }
                    SectionHeader { text: "Background" }
                    FormGrid {
                        FormLabel { text: "Background opacity:" }
                        RowLayout {
                            Slider {
                                id: opacitySlider
                                Layout.fillWidth: true
                                // Below 10% the terminal area becomes hard to find on the desktop.
                                // Avoid stepSize: 1 so FluentWinUI3 doesn't render 182 dense tick bars.
                                from: 10
                                to: 100
                                onMoved: {
                                    const snapped = Math.round(value);
                                    if (value !== snapped)
                                        value = snapped;
                                    settingsDialog.previewCurrentBackground();
                                }
                            }
                            Label {
                                Layout.minimumWidth: fontMetrics.advanceWidth("100 %")
                                horizontalAlignment: Text.AlignRight
                                text: Math.round(opacitySlider.value) + " %"
                                FontMetrics { id: fontMetrics }
                            }
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: "Only the terminal's default background becomes see-through; text and "
                                  + "colored backgrounds stay solid. Changes preview live; Cancel restores "
                                  + "the previous value."
                        }

                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: blurBackgroundBox
                            text: "Blur background behind transparent terminal"
                            onToggled: settingsDialog.previewCurrentBackground()
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: WindowHub.blurSupported()
                                  ? (Math.round(opacitySlider.value) < 100
                                     ? "Blurs desktop windows behind the terminal using KWin (KF6) or Windows DWM. Automatically disabled on opaque tabs to save GPU power."
                                     : "Lower Background opacity below 100 % to see the desktop blur effect.")
                                  : "Background blur requires a compositor with KWin blur (KDE Frameworks 6) or Windows 10/11 DWM."
                        }

                        FormLabel { text: "Background image:" }
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 6
                            TextField {
                                id: bgImageField
                                Layout.fillWidth: true
                                placeholderText: "None (local PNG, JPEG, WebP, SVG or BMP)"
                                onEditingFinished: settingsDialog.previewCurrentBackground()
                            }
                            Button {
                                text: "Browse…"
                                icon.name: "document-open"
                                onClicked: bgImageDialog.open()
                            }
                            Button {
                                text: "Clear"
                                icon.name: "edit-clear"
                                enabled: bgImageField.text.trim() !== ""
                                onClicked: {
                                    bgImageField.text = "";
                                    settingsDialog.bgImageError = "";
                                    settingsDialog.previewCurrentBackground();
                                }
                            }
                        }
                        Item { implicitWidth: 1; visible: settingsDialog.bgImageError !== "" }
                        Label {
                            visible: settingsDialog.bgImageError !== ""
                            Layout.fillWidth: true
                            wrapMode: Text.WordWrap
                            color: "#e06c75"
                            text: settingsDialog.bgImageError
                        }

                        FormLabel { text: "Image fit:" }
                        ComboBox {
                            id: bgImageFillBox
                            Component.onCompleted: window.usePlainPopupBackground(popup)
                            enabled: bgImageField.text.trim() !== ""
                            model: ["Cover (crop to fill)", "Contain (fit inside)", "Stretch", "Tile"]
                            onActivated: settingsDialog.previewCurrentBackground()
                        }

                        FormLabel { text: "Image opacity:" }
                        RowLayout {
                            enabled: bgImageField.text.trim() !== ""
                            Slider {
                                id: bgImageOpacitySlider
                                Layout.fillWidth: true
                                from: 5
                                to: 100
                                onMoved: {
                                    const snapped = Math.round(value);
                                    if (value !== snapped)
                                        value = snapped;
                                    settingsDialog.previewCurrentBackground();
                                }
                            }
                            Label {
                                Layout.minimumWidth: imgOpacityMetrics.advanceWidth("100 %")
                                horizontalAlignment: Text.AlignRight
                                text: Math.round(bgImageOpacitySlider.value) + " %"
                                FontMetrics { id: imgOpacityMetrics }
                            }
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: "Blends a local image behind the terminal text (cached once across tabs "
                                  + "and bounded in VRAM for low memory use; local files up to 32 MiB)."
                        }
                    }
                }

                // Behavior: scrolling and the bell.
                SettingsPage {
                    title: "Behavior"
                    profilePage: true

                    FormGrid {
                        SectionHeader { text: "Scrollback" }
                        FormLabel { text: "Keep:" }
                        RowLayout {
                            spacing: 8
                            SpinBox {
                                id: historyBox
                                from: 0
                                to: 10000000
                                stepSize: 1000
                                editable: true
                                enabled: !unlimitedBox.checked
                            }
                            Label {
                                text: "lines"
                                opacity: unlimitedBox.checked ? 0.5 : 1
                            }
                            Switch {
                                id: unlimitedBox
                                Layout.leftMargin: 8
                                text: "Unlimited"
                            }
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: unlimitedBox.checked
                                  ? "All output is kept in memory; very long-running output can use a lot of RAM."
                                  : "Lines of output kept for scrolling back and searching (default 10,000)."
                        }

                        SectionHeader { text: "Scrolling" }
                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: scrollOnOutputBox
                            text: "Jump to the bottom when new output arrives"
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: "When off, you can read older output while a program keeps printing. Typing "
                                  + "always jumps to the bottom."
                        }

                        FormLabel { text: "Mouse wheel:" }
                        RowLayout {
                            SpinBox {
                                id: wheelLinesBox
                                from: 1
                                to: 20
                                editable: true
                            }
                            Label { text: "lines per step" }
                        }

                        SectionHeader { text: "Bell" }
                        FormLabel { text: "On bell:" }
                        ComboBox {
                            Component.onCompleted: window.usePlainPopupBackground(popup)
                            id: bellBox
                            implicitContentWidthPolicy: ComboBox.WidestText
                            model: ["Play the system bell sound", "Flash a line around the terminal", "Sound and flash",
                                    "Do nothing"]
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: "The sound is the bell set in your desktop's notification settings."
                        }

                        Item { implicitWidth: 1 }
                        CheckBox {
                            id: bellAttentionBox
                            text: "Mark the tab and ask for attention when a bell rings in the background"
                            enabled: bellBox.currentIndex !== 3
                        }

                        Item { implicitWidth: 1 }
                        Button {
                            text: "Test Bell"
                            icon.name: "preferences-desktop-notification-bell"
                            onClicked: {
                                const mode = settingsDialog.bellModes[bellBox.currentIndex];
                                if (mode === "sound" || mode === "both") settingsDialog.session.beep();
                                if ((mode === "visual" || mode === "both") && window.currentPane) window.currentPane.flash();
                            }
                        }
                    }
                }

                // Command.
                SettingsPage {
                    title: "Command"
                    profilePage: true

                    FormGrid {
                        SectionHeader { text: "Program" }
                        FormLabel { text: "Shell:" }
                        ComboBox {
                            id: shellBox
                            Component.onCompleted: window.usePlainPopupBackground(popup)
                            Layout.fillWidth: true
                            // The default, the shells found on this computer, and "Custom" for any
                            // other command line (typed below).
                            property var shells: []
                            readonly property var entries: [{ name: Qt.platform.os === "windows" ? "Default (PowerShell)" : "Default (your login shell)", command: "" }]
                                .concat(shells).concat([{ name: "Custom command", command: null }])
                            model: entries.map(e => e.name)
                            // Follows the command field: the shell it names, else "Custom".
                            function sync() {
                                const at = entries.findIndex(e => e.command === commandField.text.trim());
                                currentIndex = at >= 0 ? at : entries.length - 1;
                            }
                            onActivated: index => {
                                const command = entries[index].command;
                                if (command !== null)
                                    commandField.text = command;
                                else
                                    commandField.forceActiveFocus();
                            }
                            // Looked up when the page is first shown (it can take a moment).
                            onVisibleChanged: {
                                if (visible && shells.length === 0) {
                                    shells = window.parseJson(window.helperSession.availableShells(), []);
                                    sync();
                                }
                            }
                            Connections {
                                target: commandField
                                function onTextChanged() { shellBox.sync() }
                            }
                        }
                        FormLabel { text: "Command:" }
                        TextField {
                            id: commandField
                            Layout.fillWidth: true
                            placeholderText: Qt.platform.os === "windows" ? "PowerShell" : "Your login shell"
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: Qt.platform.os === "windows"
                                  ? "Leave empty to run PowerShell. Anything else runs as a command line, "
                                    + "e.g. “cmd”, “wsl”, “wsl -d Ubuntu” or “ssh my-server”. Applies to new tabs."
                                  : "Leave empty to run your login shell. Anything else runs through /bin/sh, "
                                    + "e.g. “fish”, “tmux new -A -s main” or “ssh my-server”. Applies to new tabs."
                        }
                        Item { implicitWidth: 1; visible: Qt.platform.os === "windows" }
                        CheckBox {
                            id: runAsAdminBox
                            visible: Qt.platform.os === "windows"
                            text: "Run as administrator"
                        }
                        Item { implicitWidth: 1; visible: Qt.platform.os === "windows" }
                        FieldHint {
                            visible: Qt.platform.os === "windows"
                            text: "Opens this profile in an elevated Tenebraetermy window (Windows UAC prompt). "
                                  + "Inside an already elevated window, new tabs open directly as administrator."
                        }

                        SectionHeader { text: "Working Folder" }
                        FormLabel { text: "Start in:"; Layout.alignment: Qt.AlignRight | Qt.AlignTop; Layout.topMargin: 6 }
                        ColumnLayout {
                            Layout.fillWidth: true
                            ButtonGroup { id: directoryGroup }
                            RadioButton {
                                id: dirLaunchRadio
                                ButtonGroup.group: directoryGroup
                                text: "The folder Tenebraetermy was started from"
                            }
                            RadioButton {
                                id: dirHomeRadio
                                ButtonGroup.group: directoryGroup
                                text: "Home folder"
                            }
                            RowLayout {
                                Layout.fillWidth: true
                                RadioButton {
                                    id: dirCustomRadio
                                    ButtonGroup.group: directoryGroup
                                    text: "This folder:"
                                }
                                TextField {
                                    id: customDirField
                                    Layout.fillWidth: true
                                    enabled: dirCustomRadio.checked
                                    placeholderText: "/path/to/folder"
                                }
                                Button {
                                    text: "Browse…"
                                    icon.name: "document-open-folder"
                                    enabled: dirCustomRadio.checked
                                    onClicked: folderDialog.open()
                                }
                            }
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: newTabsDirBox.checked
                                  ? "Used for the first tab. New tabs and panes open in the current terminal's "
                                    + "folder (see Tabs & Panes)."
                                  : "Used for every new tab and pane."
                        }
                    }
                }

                // Profiles.
                SettingsPage {
                    title: "Profiles"

                    Hint {
                        text: "A profile is a set of terminal settings: appearance (text and cursor), "
                              + "colors, behavior (scrolling and bell) and command. New tabs use the default "
                              + "profile. To use another one, right-click the New Tab button or use New Tab "
                              + "in a terminal's right-click menu. Pick a profile here, then change it on the "
                              + "pages below; double-click it to go to its Appearance page."
                    }

                    // Not shown: the rows copy its text color, so they match the labels on the page.
                    Label { id: plainLabel; visible: false }

                    Frame {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 240
                        topPadding: 1
                        bottomPadding: 1
                        leftPadding: 1
                        rightPadding: 1

                        ListView {
                            id: profileView
                            anchors.fill: parent
                            clip: true
                            // Synced via storeProfileControls() when entering the Profiles page.
                            model: settingsDialog.profileList
                            ScrollBar.vertical: ScrollBar {}

                            delegate: ItemDelegate {
                                id: profileRow
                                required property var modelData
                                width: ListView.view.width
                                highlighted: modelData.id === settingsDialog.editProfileId
                                // FluentWinUI3 uses a light tint + left accent bar instead of a
                                // solid highlight fill, so keep normal text color there.
                                readonly property color rowTextColor:
                                    (profileRow.highlighted && !window.isFluentWinUI3)
                                    ? profileRow.palette.highlightedText : plainLabel.color
                                onClicked: settingsDialog.switchProfile(modelData.id)
                                onDoubleClicked: {
                                    settingsDialog.switchProfile(modelData.id);
                                    settingsDialog.currentPage = 4;
                                }

                                contentItem: RowLayout {
                                    spacing: 10
                                    ColumnLayout {
                                        Layout.fillWidth: true
                                        spacing: 2
                                        Label {
                                            Layout.fillWidth: true
                                            readonly property string displayName:
                                                profileRow.highlighted ? settingsDialog.editProfileName : profileRow.modelData.name
                                            text: displayName !== "" ? displayName : "(no name)"
                                            font.bold: true
                                            elide: Text.ElideRight
                                            color: profileRow.rowTextColor
                                        }
                                        Label {
                                            Layout.fillWidth: true
                                            text: settingsDialog.profileSummary(profileRow.modelData)
                                            elide: Text.ElideRight
                                            opacity: 0.75
                                            color: profileRow.rowTextColor
                                        }
                                    }
                                    Label {
                                        visible: profileRow.modelData.id === settingsDialog.defaultProfileEdit
                                        text: "default"
                                        font.italic: true
                                        opacity: 0.75
                                        color: profileRow.rowTextColor
                                    }
                                }
                            }
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        Button {
                            text: "New"
                            icon.name: "list-add"
                            onClicked: settingsDialog.newProfile()
                        }
                        Button {
                            text: "Copy"
                            icon.name: "edit-copy"
                            onClicked: settingsDialog.copyProfile()
                        }
                        Button {
                            text: "Delete"
                            icon.name: "edit-delete"
                            enabled: settingsDialog.profileList.length > 1
                            onClicked: settingsDialog.deleteProfile()
                        }
                        Item { Layout.fillWidth: true }
                        Button {
                            text: "Set as Default"
                            icon.name: "starred-symbolic"
                            enabled: settingsDialog.editProfileId !== settingsDialog.defaultProfileEdit
                            onClicked: settingsDialog.defaultProfileEdit = settingsDialog.editProfileId
                        }
                    }

                    FormGrid {
                        FormLabel { text: "Name:" }
                        TextField {
                            id: profileNameField
                            Layout.fillWidth: true
                            placeholderText: "Profile name"
                            onTextEdited: settingsDialog.renameProfile(text)
                            onEditingFinished: settingsDialog.storeProfileControls()
                            Component.onCompleted: text = settingsDialog.editProfileName
                            Connections {
                                target: settingsDialog
                                function onEditProfileIdChanged() {
                                    if (profileNameField.text !== settingsDialog.editProfileName)
                                        profileNameField.text = settingsDialog.editProfileName;
                                }
                                function onEditProfileNameChanged() {
                                    if (!profileNameField.activeFocus && profileNameField.text !== settingsDialog.editProfileName)
                                        profileNameField.text = settingsDialog.editProfileName;
                                }
                            }
                        }
                        Item { implicitWidth: 1 }
                        FieldHint {
                            text: "Profiles are saved one per file in the “profiles” folder next to the "
                                  + "settings file (~/.config/tenebraetermy/profiles/)."
                        }
                    }
                }
            }
        }

        // Theme editor: loaded lazily on demand over Settings and destroyed on close. Edits go to
        // the Settings dialog's working copy of the themes (OK there saves them).
        Loader {
            id: themeEditorLoader
            active: false
            sourceComponent: ApplicationWindow {
                id: themeEditor

        property string themeId: ""
        property var colors: []
        property bool closingAccepted: false
        // A theme just made with New/Copy: cancelling the editor removes it again.
        property bool isNewTheme: false

        readonly property var sections: [
            { title: "General", slots: [
                { slot: 0, label: "Background" },
                { slot: 1, label: "Text" },
                { slot: 20, label: "Bold text" },
                { slot: 2, label: "Cursor" },
                { slot: 3, label: "Selection" }
            ] },
            { title: "Normal colors", slots: colorSlots(4) },
            { title: "Bright colors", slots: colorSlots(12) }
        ]

        function colorSlots(first) {
            return ["Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White"]
                .map((label, i) => ({ slot: first + i, label: label }));
        }

        function edit(id, isNew) {
            const theme = settingsDialog.themeById(id);
            if (!theme || theme.builtin)
                return;
            themeId = id;
            nameField.text = theme.name;
            colors = theme.colors.slice();
            isNewTheme = isNew === true;
            window.previewThemeColors(colors, settingsDialog.editProfileId);
            closingAccepted = false;
            show();
            raise();
            requestActivate();
        }

        function setColor(slot, value) {
            const list = colors.slice();
            list[slot] = value;
            colors = list;
            window.previewThemeColors(colors, settingsDialog.editProfileId);
        }

        function pickColor(slot) {
            colorPicker.slot = slot;
            colorPicker.selectedColor = colors[slot];
            colorPicker.open();
        }

        function accept() {
            settingsDialog.saveThemeEdit(themeId, nameField.text.trim(), colors);
            closingAccepted = true;
            close();
        }

        title: "Edit Theme — " + nameField.text
        transientParent: settingsDialog
        modality: Qt.WindowModal
        flags: Qt.Dialog
        color: palette.window
        background: Pane {}
        width: 860
        height: 640
        minimumWidth: 720
        minimumHeight: 480

        // Closing without OK (Cancel, Esc, the close button) discards the edits, and a theme that
        // was just created goes away again.
        onClosing: {
            if (!closingAccepted && isNewTheme) {
                settingsDialog.deleteTheme(themeId);
                settingsDialog.selectTheme(settingsDialog.selectionBeforeNew);
            }
            closingAccepted = false;
            isNewTheme = false;
            // Back to previewing the theme selected in Settings.
            window.previewThemeColors(settingsDialog.themeColors(settingsDialog.selectedTheme), settingsDialog.editProfileId);
            Qt.callLater(() => { if (!themeEditor.visible) themeEditorLoader.active = false; });
        }

        Shortcut {
            sequence: "Escape"
            onActivated: themeEditor.close()
        }

        ColorDialog {
            id: colorPicker
            property int slot: -1
            parentWindow: themeEditor
            title: "Choose Color"
            onAccepted: themeEditor.setColor(slot, String(selectedColor).toLowerCase())
        }

        // One color: label, swatch (click to pick) and hex value (type to set).
        component ColorRow: RowLayout {
            id: row
            required property int slot
            required property string label
            spacing: 8

            Label {
                Layout.preferredWidth: 110
                text: row.label + ":"
            }
            Rectangle {
                implicitWidth: 52
                implicitHeight: 24
                radius: 3
                color: themeEditor.colors[row.slot] || "black"
                border.width: 1
                border.color: Qt.rgba(0.5, 0.5, 0.5, 0.7)

                HoverHandler { cursorShape: Qt.PointingHandCursor }
                TapHandler { onTapped: themeEditor.pickColor(row.slot) }
                ToolTip.visible: hoverArea.hovered
                ToolTip.delay: 600
                ToolTip.text: "Choose a color"
                HoverHandler { id: hoverArea }
            }
            TextField {
                id: hexField
                Layout.preferredWidth: 100
                font.family: "monospace"
                validator: RegularExpressionValidator { regularExpression: /#?[0-9a-fA-F]{0,6}/ }
                // Accept "#rrggbb" (the # is optional); anything else goes back to the current color.
                onEditingFinished: {
                    const value = (text.startsWith("#") ? text : "#" + text).toLowerCase();
                    if (/^#[0-9a-f]{6}$/.test(value))
                        themeEditor.setColor(row.slot, value);
                    text = themeEditor.colors[row.slot] || "";
                }
                Component.onCompleted: text = themeEditor.colors[row.slot] || ""
                Connections {
                    target: themeEditor
                    function onColorsChanged() {
                        if (!hexField.activeFocus)
                            hexField.text = themeEditor.colors[row.slot] || "";
                    }
                }
            }
        }

        ColumnLayout {
            anchors.fill: parent
            anchors.margins: 12
            spacing: 10

            RowLayout {
                Layout.fillWidth: true
                Label { text: "Name:" }
                TextField {
                    id: nameField
                    Layout.fillWidth: true
                    placeholderText: "Theme name"
                }
            }

            RowLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                spacing: 16

                // The colors.
                ScrollView {
                    id: colorScroll
                    Layout.fillHeight: true
                    Layout.preferredWidth: 330
                    clip: true
                    contentWidth: availableWidth

                    ColumnLayout {
                        width: colorScroll.availableWidth
                               - (colorScroll.ScrollBar.vertical.visible ? colorScroll.ScrollBar.vertical.width + 4 : 0)
                        spacing: 6

                        Repeater {
                            model: themeEditor.sections
                            delegate: ColumnLayout {
                                id: section
                                required property var modelData
                                spacing: 6
                                Layout.bottomMargin: 8

                                Label {
                                    text: section.modelData.title
                                    font.bold: true
                                }
                                Repeater {
                                    model: section.modelData.slots
                                    delegate: ColorRow {
                                        required property var modelData
                                        slot: modelData.slot
                                        label: modelData.label
                                    }
                                }
                            }
                        }
                    }
                }

                // A sample terminal in the theme being edited.
                Rectangle {
                    id: sample
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    radius: 4
                    color: themeEditor.colors[0] || "black"
                    border.width: 1
                    border.color: Qt.rgba(0.5, 0.5, 0.5, 0.45)

                    function c(slot) { return themeEditor.colors[slot] || "white"; }
                    function span(slot, text) { return "<span style='color:" + c(slot) + "'>" + text + "</span>"; }
                    function lineText(i) {
                        switch (i) {
                        case 0: return span(6, "user@host") + ":" + span(8, "~/projects") + "$ ls";
                        case 1: return span(8, "<b>src</b>") + "  " + span(6, "build.sh") + "  README.md  "
                                       + span(10, "link") + "  " + span(9, "archive.tar");
                        case 2: return span(6, "user@host") + ":" + span(8, "~/projects") + "$ make";
                        case 3: return span(5, "error:") + " file not found";
                        case 4: return span(7, "warning:") + " option is deprecated";
                        case 5: return span(20, "<b>bold text</b>") + "  " + span(9, "magenta")
                                       + "  " + span(10, "cyan");
                        case 6: return "<span style='background-color:" + c(3) + "'>selected text</span> and plain text";
                        case 7: return span(6, "user@host") + ":" + span(8, "~/projects") + "$ "
                                       + span(2, "█");
                        default: return "";
                        }
                    }

                    ColumnLayout {
                        anchors.fill: parent
                        anchors.margins: 14
                        spacing: 4

                        Repeater {
                            model: 8
                            delegate: Text {
                                required property int index
                                Layout.fillWidth: true
                                textFormat: Text.RichText
                                font.family: fontBox.currentText !== "" ? fontBox.currentText : "monospace"
                                font.pointSize: 11
                                color: sample.c(1)
                                elide: Text.ElideRight
                                text: sample.lineText(index)
                            }
                        }

                        Item { Layout.fillHeight: true }

                        // The 16 colors.
                        Repeater {
                            model: 2
                            delegate: Row {
                                id: sampleRow
                                required property int index
                                spacing: 4
                                Repeater {
                                    model: 8
                                    delegate: Rectangle {
                                        required property int index
                                        width: 26
                                        height: 16
                                        radius: 2
                                        color: sample.c(4 + sampleRow.index * 8 + index)
                                        border.width: 1
                                        border.color: Qt.rgba(0.5, 0.5, 0.5, 0.35)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        footer: DialogButtonBox {
            alignment: Qt.AlignRight
            standardButtons: DialogButtonBox.Ok | DialogButtonBox.Cancel
            onAccepted: themeEditor.accept()
            onRejected: themeEditor.close()
        }
            }
        }
        }
    }
}
