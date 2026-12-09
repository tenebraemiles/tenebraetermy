import QtQuick
// Renders the app icon SVGs to PNG files, for scripts/make-windows-icon.ps1:
//     qml windows-icon.qml -- <assets folder> <output folder>
Window {
    id: win
    width: 256; height: 256
    visible: true
    color: "transparent"
    readonly property var args: Qt.application.arguments
    readonly property string assets: args[args.length - 2]
    readonly property string out: args[args.length - 1]
    property var sizes: [16, 20, 24, 32, 40, 48, 64, 128, 256]
    property int index: 0
    Image {
        id: img
        width: win.sizes[win.index]; height: width
        sourceSize: Qt.size(width, height)
        // The simplified drawing for small sizes (like appIcon() in cpp/app.h).
        source: "file:///" + win.assets + (width <= 24 ? "/tenebraetermy-small.svg" : "/tenebraetermy.svg")
        onStatusChanged: if (status === Image.Ready) grabTimer.start()
    }
    Timer {
        id: grabTimer; interval: 100
        onTriggered: img.grabToImage(r => {
            r.saveToFile(win.out + "/icon-" + win.sizes[win.index] + ".png");
            if (win.index + 1 < win.sizes.length) win.index++; else Qt.quit();
        })
    }
}
