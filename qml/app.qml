import QtQuick
import com.tenebrae.term

// The application: opens the first window. Every window is a main.qml (see WindowHub).
QtObject {
    Component.onCompleted: {
        const launch = WindowHub.launchOptions();
        if (launch.hasProfile) {
            WindowHub.openWindow({
                primary: true,
                elevatedLaunch: true,
                startTabs: [{
                    tree: {
                        directory: launch.directory || "",
                        profile: launch.profile || "",
                        command: launch.command || ""
                    }
                }]
            });
        } else {
            WindowHub.openWindow({ primary: true });
        }
    }
}
