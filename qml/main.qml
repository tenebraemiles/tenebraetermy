import QtCore
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import com.tenebrae.term

// The interface uses the platform's Controls style and palette (KDE: org.kde.desktop / Breeze with
// the user's color scheme and icon theme), so no colors are hardcoded here.
ApplicationWindow {
    id: window

    property int nextUid: 1
    property Item currentPage: {
        views.count; // re-evaluate when tabs are added or removed
        return views.itemAt(tabBar.currentIndex);
    }
    property Item currentView: currentPage ? currentPage.view : null

    width: 960
    height: 620
    // Shown from Component.onCompleted, maximized or not depending on the settings.
    // Transparent window background: the terminal paints its own background, with the configured
    // opacity, so the desktop can show through it. The tab bar and search bar stay opaque.
    color: "transparent"
    title: currentView ? currentView.session.title + " — Tenebraetermy" : "Tenebraetermy"

    // Persisted in ~/.config/tenebraetermy/tenebraetermy.conf
    Settings {
        id: settings
        property string fontFamily: ""   // empty: automatic choice
        property int fontSize: 10        // points
        property bool swapMouseButtons: false
        property int historyLines: 10000
        property bool unlimitedHistory: false
        property int backgroundOpacity: 100   // percent
        property string theme: "tenebrae"      // color theme id (see src/colors.rs)
        // Window on startup: "remember" (last size and maximized state) or "maximized".
        property string windowStartup: "remember"
        property bool startMaximized: false   // older setting, migrated to windowStartup
        // Last window size (normal, not maximized) and whether the window was maximized.
        property int windowWidth: 960
        property int windowHeight: 620
        property bool windowMaximized: false
        // Customized shortcuts as JSON {"action-id": ["primary", "alternate"]}; empty = defaults.
        property string shortcuts: ""
    }

    // Shortcut actions shown in Settings. The ids and default keys live in src/shortcuts.rs.
    readonly property var shortcutActions: [
        { id: "new-tab", name: "New tab" },
        { id: "close-tab", name: "Close tab" },
        { id: "next-tab", name: "Next tab" },
        { id: "previous-tab", name: "Previous tab" },
        { id: "find", name: "Find" },
        { id: "copy", name: "Copy" },
        { id: "paste", name: "Paste" },
        { id: "zoom-in", name: "Increase font size" },
        { id: "zoom-out", name: "Decrease font size" },
        { id: "zoom-reset", name: "Reset font size" },
        { id: "scroll-page-up", name: "Scroll up one page" },
        { id: "scroll-page-down", name: "Scroll down one page" },
        { id: "scroll-top", name: "Scroll to top" },
        { id: "scroll-bottom", name: "Scroll to bottom" }
    ]
    // Effective shortcuts: {"action-id": ["primary", "alternate"]} in Qt portable text.
    property var shortcutMap: ({})
    property var shortcutSession: null   // any session, for the key-sequence helpers

    function defaultShortcutMap(session) {
        const map = {};
        for (const entry of session.defaultShortcuts()) {
            const [id, sequence] = entry.split("\t");
            (map[id] = map[id] || []).push(sequence);
        }
        return map;
    }

    function loadShortcuts(session) {
        shortcutSession = session;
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
        return sequence && shortcutSession ? shortcutSession.keySequenceDisplay(sequence) : "";
    }

    function tooltipWithShortcut(text, id) {
        const keys = displayShortcut(shortcutFor(id));
        return keys ? text + " (" + keys + ")" : text;
    }

    function applySettingsTo(view) {
        if (!shortcutSession)
            loadShortcuts(view.session);
        view.session.applySettings(settings.fontFamily, settings.fontSize, settings.swapMouseButtons,
                                   settings.unlimitedHistory ? -1 : settings.historyLines);
        view.session.setBackgroundOpacity(settings.backgroundOpacity / 100);
        view.session.setTheme(settings.theme);
        view.session.setShortcuts(shortcutBindings(shortcutMap));
    }

    function applySettingsToAll() {
        for (let i = 0; i < views.count; ++i)
            applySettingsTo(views.itemAt(i).view);
    }

    // Live preview of a color theme on every tab, without saving it.
    function previewTheme(id) {
        for (let i = 0; i < views.count; ++i)
            views.itemAt(i).view.session.setTheme(id);
    }

    // Live preview of the background opacity (percent) on every tab, without saving it.
    function previewBackgroundOpacity(percent) {
        for (let i = 0; i < views.count; ++i)
            views.itemAt(i).view.session.setBackgroundOpacity(percent / 100);
    }

    function newTab() {
        tabs.append({ uid: nextUid++, title: "" });
        tabBar.currentIndex = tabs.count - 1;
    }

    function closeTab(uid) {
        for (let i = 0; i < tabs.count; ++i) {
            if (tabs.get(i).uid !== uid)
                continue;
            // Closing the last tab quits without emptying the tab bar first: KDE's TabBar style
            // sizes itself from its first tab and errors out when there is none.
            if (tabs.count === 1) {
                saveGeometry();
                Qt.quit();
            }
            else
                tabs.remove(i);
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
    onVisibilityChanged: if (trackGeometry) geometrySaver.restart()
    onClosing: saveGeometry()

    function cycleTab(step) {
        if (tabs.count > 0)
            tabBar.currentIndex = (tabBar.currentIndex + step + tabs.count) % tabs.count;
    }

    onCurrentViewChanged: if (currentView) currentView.forceActiveFocus()
    Component.onCompleted: {
        // Settings are loaded by now (they're read while the components are created).
        if (settings.startMaximized) {
            // Migrate the older "start maximized" checkbox.
            settings.windowStartup = "maximized";
            settings.startMaximized = false;
        }
        width = Math.max(400, settings.windowWidth);
        height = Math.max(250, settings.windowHeight);
        if (settings.windowStartup === "maximized" || settings.windowMaximized)
            showMaximized();
        else
            show();
        trackGeometry = true;
        newTab();
    }

    ListModel { id: tabs }

    header: ToolBar {
        RowLayout {
            anchors.fill: parent
            spacing: 0

            TabBar {
                id: tabBar
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignBottom

                Repeater {
                    model: tabs

                    delegate: TabButton {
                        id: tab

                        required property int index
                        required property int uid
                        required property string title

                        width: Math.max(140, Math.min(260, tabBar.width / Math.max(1, tabs.count)))
                        focusPolicy: Qt.NoFocus
                        hoverEnabled: true
                        Accessible.name: title

                        // The title is drawn as a plain label rather than the button text: the KDE
                        // style would add keyboard-accelerator underlines to shell-provided titles.
                        Label {
                            anchors.left: parent.left
                            anchors.right: closeButton.left
                            anchors.leftMargin: closeButton.width + 8
                            anchors.rightMargin: 4
                            anchors.verticalCenter: parent.verticalCenter
                            text: tab.title
                            elide: Text.ElideRight
                            horizontalAlignment: Text.AlignHCenter
                            opacity: tab.checked ? 1 : 0.75
                        }

                        ToolButton {
                            id: closeButton
                            anchors.right: parent.right
                            anchors.rightMargin: 4
                            anchors.verticalCenter: parent.verticalCenter
                            width: height
                            height: Math.min(parent.height - 4, 24)
                            icon.name: "tab-close"
                            text: "Close Tab"
                            display: AbstractButton.IconOnly
                            flat: true
                            focusPolicy: Qt.NoFocus
                            visible: tab.hovered || tab.checked
                            onClicked: window.closeTab(tab.uid)
                            ToolTip.visible: hovered
                            ToolTip.delay: 600
                            ToolTip.text: window.tooltipWithShortcut("Close tab", "close-tab")
                        }

                        // Middle click closes the tab, like in browsers.
                        TapHandler {
                            acceptedButtons: Qt.MiddleButton
                            onTapped: window.closeTab(tab.uid)
                        }
                    }
                }
            }

            ToolButton {
                icon.name: "edit-find"
                text: "Find"
                display: AbstractButton.IconOnly
                focusPolicy: Qt.NoFocus
                checkable: true
                checked: window.currentPage ? window.currentPage.searchOpen : false
                onClicked: if (window.currentPage) window.currentPage.toggleSearch()
                ToolTip.visible: hovered
                ToolTip.delay: 600
                ToolTip.text: window.tooltipWithShortcut("Find", "find")
            }

            ToolButton {
                icon.name: "tab-new"
                text: "New Tab"
                display: AbstractButton.IconOnly
                focusPolicy: Qt.NoFocus
                onClicked: window.newTab()
                ToolTip.visible: hovered
                ToolTip.delay: 600
                ToolTip.text: window.tooltipWithShortcut("New tab", "new-tab")
            }
        }
    }

    StackLayout {
        anchors.fill: parent
        currentIndex: tabBar.currentIndex

        Repeater {
            id: views
            model: tabs

            // One tab page: the terminal with a scroll bar on its right, and a search bar below.
            delegate: ColumnLayout {
                id: page

                required property int index
                required property int uid
                readonly property alias view: view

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

                RowLayout {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    spacing: 0

                    TerminalView {
                        id: view

                        Layout.fillWidth: true
                        Layout.fillHeight: true

                        onNewTabRequested: window.newTab()
                        onCloseTabRequested: Qt.callLater(window.closeTab, page.uid)
                        onNextTabRequested: window.cycleTab(1)
                        onPreviousTabRequested: window.cycleTab(-1)
                        onContextMenuRequested: position => contextMenu.openFor(view, position)
                        onFindRequested: page.openSearch()

                        Component.onCompleted: {
                            tabs.setProperty(page.index, "title", session.title);
                            window.applySettingsTo(view);
                        }

                        Connections {
                            target: view.session
                            function onTitleChanged() { tabs.setProperty(page.index, "title", view.session.title) }
                            function onExited() { Qt.callLater(window.closeTab, page.uid) }
                        }
                    }

                    ScrollBar {
                        id: scrollBar

                        // Total scrollable lines: history above the screen plus the screen itself.
                        readonly property int totalLines: view.session.historySize + view.session.screenLines

                        Layout.fillHeight: true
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

                        // The wheel over the bar scrolls like over the terminal (3 lines per notch).
                        WheelHandler {
                            acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
                            onWheel: event => {
                                const lines = event.pixelDelta.y !== 0
                                              ? Math.round(event.pixelDelta.y / 8)
                                              : Math.round(event.angleDelta.y / 40);
                                view.session.scrollToOffset(view.session.displayOffset + lines);
                            }
                        }
                    }
                }

                // Search bar (Ctrl+Shift+F). Up/Down or Shift+Enter/Enter move between matches.
                ToolBar {
                    Layout.fillWidth: true
                    position: ToolBar.Footer
                    visible: page.searchOpen

                    RowLayout {
                        anchors.fill: parent
                        spacing: 4

                        TextField {
                            id: searchField
                            Layout.fillWidth: true
                            placeholderText: "Search — regular expression; lowercase ignores case"
                            font.family: "monospace"
                            onTextEdited: page.searchStatus = view.session.setSearch(text)
                            Keys.onUpPressed: page.findNext(true)
                            Keys.onDownPressed: page.findNext(false)
                            Keys.onReturnPressed: event => page.findNext((event.modifiers & Qt.ShiftModifier) !== 0)
                            Keys.onEnterPressed: event => page.findNext((event.modifiers & Qt.ShiftModifier) !== 0)
                            Keys.onEscapePressed: page.closeSearch()
                        }

                        ToolButton {
                            icon.name: "go-up"
                            text: "Previous Match"
                            display: AbstractButton.IconOnly
                            focusPolicy: Qt.NoFocus
                            enabled: page.searchStatus === 1
                            onClicked: page.findNext(true)
                            ToolTip.visible: hovered
                            ToolTip.delay: 600
                            ToolTip.text: "Previous match (Up, Shift+Enter)"
                        }
                        ToolButton {
                            icon.name: "go-down"
                            text: "Next Match"
                            display: AbstractButton.IconOnly
                            focusPolicy: Qt.NoFocus
                            enabled: page.searchStatus === 1
                            onClicked: page.findNext(false)
                            ToolTip.visible: hovered
                            ToolTip.delay: 600
                            ToolTip.text: "Next match (Down, Enter)"
                        }

                        Label {
                            Layout.minimumWidth: implicitWidth
                            opacity: 0.8
                            text: page.searchStatus === 0 ? "No matches"
                                : page.searchStatus === -1 ? "Invalid regular expression"
                                : ""
                        }

                        ToolButton {
                            icon.name: "dialog-close"
                            text: "Close Search"
                            display: AbstractButton.IconOnly
                            focusPolicy: Qt.NoFocus
                            onClicked: page.closeSearch()
                            ToolTip.visible: hovered
                            ToolTip.delay: 600
                            ToolTip.text: "Close (Esc)"
                        }
                    }
                }
            }
        }
    }

    Menu {
        id: contextMenu

        property TerminalView target: null
        property bool hasSelection: false

        function openFor(view, position) {
            target = view;
            hasSelection = view.session.hasSelection();
            popup(view, position.x, position.y);
        }

        onClosed: if (target && !settingsDialog.visible && !(window.currentPage && window.currentPage.searchOpen))
                      target.forceActiveFocus()

        // The shortcuts are shown in the menu. The actions are only enabled while the menu is open:
        // otherwise their window-wide shortcuts would steal keys from text fields (search, dialog).
        // The terminal handles these keys itself.
        Action {
            text: "&Copy"
            icon.name: "edit-copy"
            shortcut: window.shortcutFor("copy")
            enabled: contextMenu.visible && contextMenu.hasSelection
            onTriggered: contextMenu.target.session.copy()
        }
        Action {
            text: "Cu&t"
            icon.name: "edit-cut"
            enabled: contextMenu.visible && contextMenu.hasSelection
            onTriggered: contextMenu.target.session.cut()
        }
        Action {
            text: "&Paste"
            icon.name: "edit-paste"
            shortcut: window.shortcutFor("paste")
            enabled: contextMenu.visible
            onTriggered: contextMenu.target.session.paste()
        }
        MenuSeparator {}
        Action {
            text: "&Find…"
            icon.name: "edit-find"
            shortcut: window.shortcutFor("find")
            enabled: contextMenu.visible
            // Open after the menu has closed, so its focus handling doesn't take focus back.
            onTriggered: Qt.callLater(window.currentPage.openSearch)
        }
        Action {
            text: "&Settings…"
            icon.name: "configure"
            onTriggered: settingsDialog.openDialog(contextMenu.target)
        }
    }

    // Settings: categories on the left, one page per category on the right.
    Dialog {
        id: settingsDialog

        property var families: []
        property var session: null
        // Working copy of the shortcuts while the dialog is open.
        property var editShortcuts: ({})
        // The shortcut slot being recorded ("" when not recording).
        property string recordingId: ""
        property int recordingSlot: -1
        property string shortcutMessage: ""
        // Themes [{id, name, colors}] and the one picked in the dialog.
        property var themeList: []
        property string selectedTheme: ""

        // KDE's "clear field" icon (as in its own shortcut editor), mirrored for the text direction.
        readonly property string clearIcon: Qt.application.layoutDirection === Qt.RightToLeft
                                            ? "edit-clear-locationbar-ltr" : "edit-clear-locationbar-rtl"

        readonly property var categories: [
            { name: "Appearance", icon: "preferences-desktop-font" },
            { name: "Theme", icon: "preferences-desktop-color" },
            { name: "Window", icon: "preferences-system-windows" },
            { name: "Mouse", icon: "input-mouse" },
            { name: "Scrollback", icon: "view-history" },
            { name: "Keyboard Shortcuts", icon: "preferences-desktop-keyboard-shortcut" }
        ]

        function openDialog(view) {
            session = view ? view.session : null;
            families = session ? session.monospaceFamilies() : [];
            const current = settings.fontFamily !== "" ? settings.fontFamily
                                                         : (session ? session.defaultFontFamily() : "");
            fontBox.currentIndex = Math.max(0, families.indexOf(current));
            sizeBox.value = settings.fontSize;
            swapBox.checked = settings.swapMouseButtons;
            rememberRadio.checked = settings.windowStartup !== "maximized";
            maximizedRadio.checked = settings.windowStartup === "maximized";
            resetPending = false;
            historyBox.value = settings.historyLines;
            unlimitedBox.checked = settings.unlimitedHistory;
            opacitySlider.value = settings.backgroundOpacity;
            themeList = session ? session.themes().map(entry => {
                const [id, name] = entry.split("\t");
                return { id: id, name: name, colors: session.themeColors(id) };
            }) : [];
            selectedTheme = settings.theme;
            editShortcuts = JSON.parse(JSON.stringify(window.shortcutMap));
            stopRecording();
            shortcutMessage = "";
            open();
        }

        // "Defaults": put every page back to the default settings (previewed live). OK applies,
        // Cancel keeps the current settings.
        property bool resetPending: false

        function loadDefaults() {
            stopRecording();
            fontBox.currentIndex = Math.max(0, families.indexOf(session ? session.defaultFontFamily() : ""));
            sizeBox.value = 10;
            opacitySlider.value = 100;
            window.previewBackgroundOpacity(100);
            selectTheme("tenebrae");
            rememberRadio.checked = true;
            swapBox.checked = false;
            historyBox.value = 10000;
            unlimitedBox.checked = false;
            if (session)
                editShortcuts = window.defaultShortcutMap(session);
            shortcutMessage = "";
            resetPending = true;
        }

        function selectTheme(id) {
            selectedTheme = id;
            window.previewTheme(id);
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
            editShortcuts = map;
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

        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(860, window.width - 40)
        height: Math.min(580, window.height - 40)
        modal: true
        // No dimming, so the live background-opacity preview shows what you'll get.
        dim: false
        // While recording, Esc cancels the recording instead of closing the dialog.
        closePolicy: recordingId !== "" ? Popup.NoAutoClose : Popup.CloseOnEscape
        title: "Settings"

        onAccepted: {
            settings.fontSize = sizeBox.value;
            settings.swapMouseButtons = swapBox.checked;
            settings.windowStartup = maximizedRadio.checked ? "maximized" : "remember";
            // After "Defaults", the font goes back to the automatic choice.
            settings.fontFamily = resetPending && fontBox.currentText === session.defaultFontFamily()
                                  ? "" : fontBox.currentText;
            settings.historyLines = historyBox.value;
            settings.unlimitedHistory = unlimitedBox.checked;
            settings.backgroundOpacity = Math.round(opacitySlider.value);
            settings.theme = selectedTheme;
            // Store "use the defaults" (empty) when nothing was customized, so a reset configuration
            // keeps following the built-in defaults.
            const shortcutsJson = JSON.stringify(editShortcuts);
            settings.shortcuts = shortcutsJson === JSON.stringify(window.defaultShortcutMap(session))
                                 ? "" : shortcutsJson;
            window.loadShortcuts(session);
            window.applySettingsToAll();
        }
        onRejected: {
            window.previewBackgroundOpacity(settings.backgroundOpacity);
            window.previewTheme(settings.theme);
        }
        onClosed: {
            stopRecording();
            if (window.currentPage) {
                if (window.currentPage.searchOpen) window.currentPage.openSearch();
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

            Layout.preferredWidth: 180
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
                color: shortcutButton.highlighted ? shortcutButton.palette.highlightedText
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

        // Shown after "Defaults" until the dialog is closed.
        footer: ColumnLayout {
            spacing: 0
            Label {
                Layout.fillWidth: true
                Layout.leftMargin: settingsDialog.leftPadding
                Layout.rightMargin: settingsDialog.rightPadding
                Layout.topMargin: 6
                visible: settingsDialog.resetPending
                wrapMode: Text.WordWrap
                text: "All settings were reset to their defaults. Press OK to apply them, or Cancel to "
                      + "keep your current settings."
            }
            DialogButtonBox {
                Layout.fillWidth: true
                standardButtons: DialogButtonBox.Ok | DialogButtonBox.Cancel | DialogButtonBox.RestoreDefaults
                onAccepted: settingsDialog.accept()
                onRejected: settingsDialog.reject()
                onReset: settingsDialog.loadDefaults()
            }
        }

        RowLayout {
            anchors.fill: parent
            spacing: 12

            // Category list.
            Frame {
                Layout.fillHeight: true
                Layout.preferredWidth: 210
                padding: 1

                ListView {
                    id: categoryList
                    anchors.fill: parent
                    clip: true
                    model: settingsDialog.categories
                    currentIndex: 0
                    keyNavigationEnabled: true

                    delegate: ItemDelegate {
                        required property var modelData
                        required property int index
                        width: ListView.view.width
                        text: modelData.name
                        icon.name: modelData.icon
                        highlighted: ListView.isCurrentItem
                        onClicked: categoryList.currentIndex = index
                    }
                }
            }

            StackLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                currentIndex: categoryList.currentIndex

                // Appearance.
                ColumnLayout {
                    spacing: 10

                    PageTitle { text: "Appearance" }

                    GridLayout {
                        Layout.fillWidth: true
                        columns: 2
                        columnSpacing: 12
                        rowSpacing: 10

                        Label { text: "Font:" }
                        ComboBox {
                            id: fontBox
                            Layout.fillWidth: true
                            model: settingsDialog.families
                        }

                        Label { text: "Size:" }
                        SpinBox {
                            id: sizeBox
                            from: 6
                            to: 48
                            value: settings.fontSize
                            editable: true
                        }

                        Frame {
                            Layout.columnSpan: 2
                            Layout.fillWidth: true

                            Label {
                                width: parent.width
                                text: "The quick brown fox jumps over the lazy dog  0O 1lI {}[] ->"
                                font.family: fontBox.currentText
                                font.pointSize: sizeBox.value
                                elide: Text.ElideRight
                            }
                        }

                        Label { text: "Background opacity:" }
                        RowLayout {
                            Slider {
                                id: opacitySlider
                                Layout.fillWidth: true
                                // Below 10% the terminal area becomes hard to find on the desktop.
                                from: 10
                                to: 100
                                stepSize: 1
                                snapMode: Slider.SnapAlways
                                value: settings.backgroundOpacity
                                onMoved: window.previewBackgroundOpacity(value)
                            }
                            Label {
                                Layout.minimumWidth: fontMetrics.advanceWidth("100 %")
                                horizontalAlignment: Text.AlignRight
                                text: Math.round(opacitySlider.value) + " %"
                                FontMetrics { id: fontMetrics }
                            }
                        }
                        Hint {
                            text: "Only the terminal's default background becomes see-through; text and "
                                  + "colored backgrounds stay solid. Changes preview live; Cancel restores "
                                  + "the previous value."
                        }
                    }

                    Item { Layout.fillHeight: true }
                }

                // Theme.
                ColumnLayout {
                    spacing: 10

                    PageTitle { text: "Theme" }
                    Hint {
                        text: "Colors used inside the terminal. Click a theme to preview it; Cancel "
                              + "restores the previous one."
                    }

                    GridView {
                        id: themeGrid
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        clip: true
                        cellWidth: Math.floor((width - themeScrollBar.width) / 2)
                        cellHeight: 132
                        model: settingsDialog.themeList
                        ScrollBar.vertical: ScrollBar { id: themeScrollBar }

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

                                TapHandler { onTapped: settingsDialog.selectTheme(card.modelData.id) }
                            }
                        }
                    }
                }

                // Window.
                ColumnLayout {
                    spacing: 10

                    PageTitle { text: "Window" }

                    Label { text: "When Tenebraetermy starts:" }
                    RadioButton {
                        id: rememberRadio
                        text: "Remember the last window size"
                        checked: true
                    }
                    RadioButton {
                        id: maximizedRadio
                        text: "Start maximized"
                    }
                    Hint {
                        text: maximizedRadio.checked
                              ? "The window always opens maximized. Takes effect the next time it starts."
                              : "The window opens with the size it had when you last used it, maximized "
                                + "if it was maximized."
                    }

                    Item { Layout.fillHeight: true }
                }

                // Mouse.
                ColumnLayout {
                    spacing: 10

                    PageTitle { text: "Mouse" }

                    CheckBox {
                        id: swapBox
                        text: "Swap middle and right mouse buttons"
                    }
                    Hint {
                        text: swapBox.checked
                              ? "Middle button opens the context menu, right button pastes from the clipboard."
                              : "Right button opens the context menu, middle button pastes from the clipboard."
                    }
                    Hint {
                        text: "In programs that use the mouse (vim, htop…), hold Shift to select text or "
                              + "open the menu."
                    }

                    Item { Layout.fillHeight: true }
                }

                // Scrollback.
                ColumnLayout {
                    spacing: 10

                    PageTitle { text: "Scrollback" }

                    RowLayout {
                        spacing: 8
                        Label { text: "Keep" }
                        SpinBox {
                            id: historyBox
                            from: 0
                            to: 10000000
                            stepSize: 1000
                            value: settings.historyLines
                            editable: true
                            enabled: !unlimitedBox.checked
                        }
                        Label {
                            text: "lines"
                            opacity: unlimitedBox.checked ? 0.5 : 1
                        }
                    }
                    Switch {
                        id: unlimitedBox
                        text: "Unlimited"
                    }
                    Hint {
                        text: unlimitedBox.checked
                              ? "All output is kept in memory; very long-running output can use a lot of RAM."
                              : "Lines of output kept for scrolling back and searching (default 10,000)."
                    }

                    Item { Layout.fillHeight: true }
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
            }
        }
    }
}
