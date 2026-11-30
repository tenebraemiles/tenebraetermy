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
    visible: true
    title: currentView ? currentView.session.title + " — Tenebraetermy" : "Tenebraetermy"

    // Persisted in ~/.config/tenebraetermy/tenebraetermy.conf
    Settings {
        id: settings
        property string fontFamily: ""   // empty: automatic choice
        property int fontSize: 13
        property bool swapMouseButtons: false
        property int historyLines: 10000
        property bool unlimitedHistory: false
    }

    function applySettingsTo(view) {
        view.session.applySettings(settings.fontFamily, settings.fontSize, settings.swapMouseButtons,
                                   settings.unlimitedHistory ? -1 : settings.historyLines);
    }

    function applySettingsToAll() {
        for (let i = 0; i < views.count; ++i)
            applySettingsTo(views.itemAt(i).view);
    }

    function newTab() {
        tabs.append({ uid: nextUid++, title: "" });
        tabBar.currentIndex = tabs.count - 1;
    }

    function closeTab(uid) {
        for (let i = 0; i < tabs.count; ++i) {
            if (tabs.get(i).uid === uid) {
                tabs.remove(i);
                break;
            }
        }
        if (tabs.count === 0)
            Qt.quit();
    }

    function cycleTab(step) {
        if (tabs.count > 0)
            tabBar.currentIndex = (tabBar.currentIndex + step + tabs.count) % tabs.count;
    }

    onCurrentViewChanged: if (currentView) currentView.forceActiveFocus()
    Component.onCompleted: newTab()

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
                            ToolTip.text: "Close tab (Ctrl+Shift+W)"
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
                ToolTip.text: "Find (Ctrl+Shift+F)"
            }

            ToolButton {
                icon.name: "tab-new"
                text: "New Tab"
                display: AbstractButton.IconOnly
                focusPolicy: Qt.NoFocus
                onClicked: window.newTab()
                ToolTip.visible: hovered
                ToolTip.delay: 600
                ToolTip.text: "New tab (Ctrl+Shift+T)"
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
            shortcut: "Ctrl+Shift+C"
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
            shortcut: "Ctrl+Shift+V"
            enabled: contextMenu.visible
            onTriggered: contextMenu.target.session.paste()
        }
        MenuSeparator {}
        Action {
            text: "&Find…"
            icon.name: "edit-find"
            shortcut: "Ctrl+Shift+F"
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

    Dialog {
        id: settingsDialog

        property var families: []

        function openDialog(view) {
            const session = view ? view.session : null;
            families = session ? session.monospaceFamilies() : [];
            const current = settings.fontFamily !== "" ? settings.fontFamily
                                                         : (session ? session.defaultFontFamily() : "");
            fontBox.currentIndex = Math.max(0, families.indexOf(current));
            sizeBox.value = settings.fontSize;
            swapBox.checked = settings.swapMouseButtons;
            historyBox.value = settings.historyLines;
            unlimitedBox.checked = settings.unlimitedHistory;
            open();
        }

        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(500, window.width - 40)
        modal: true
        title: "Settings"
        standardButtons: Dialog.Ok | Dialog.Cancel

        onAccepted: {
            settings.fontFamily = fontBox.currentText;
            settings.fontSize = sizeBox.value;
            settings.swapMouseButtons = swapBox.checked;
            settings.historyLines = historyBox.value;
            settings.unlimitedHistory = unlimitedBox.checked;
            window.applySettingsToAll();
        }
        onClosed: if (window.currentPage) {
            if (window.currentPage.searchOpen) window.currentPage.openSearch();
            else window.currentView.forceActiveFocus();
        }

        GridLayout {
            anchors.fill: parent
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

            CheckBox {
                id: swapBox
                Layout.columnSpan: 2
                text: "Swap middle and right mouse buttons"
            }
            Label {
                Layout.columnSpan: 2
                Layout.fillWidth: true
                wrapMode: Text.WordWrap
                opacity: 0.7
                text: swapBox.checked
                      ? "Middle button opens the menu, right button pastes from the clipboard."
                      : "Right button opens the menu, middle button pastes from the clipboard."
            }

            Label { text: "Scrollback:" }
            RowLayout {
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
                Item { Layout.fillWidth: true }
                Switch {
                    id: unlimitedBox
                    text: "Unlimited"
                }
            }
            Label {
                Layout.columnSpan: 2
                Layout.fillWidth: true
                wrapMode: Text.WordWrap
                opacity: 0.7
                text: unlimitedBox.checked
                      ? "All output is kept in memory; very long-running output can use a lot of RAM."
                      : "Lines of output kept for scrolling back and searching (default 10,000)."
            }
        }
    }
}
