import QtQuick
import com.tenebrae.term

// The application: opens the first window. Every window is a main.qml (see WindowHub).
QtObject {
    Component.onCompleted: WindowHub.openWindow({ primary: true })
}
