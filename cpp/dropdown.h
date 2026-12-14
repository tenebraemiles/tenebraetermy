// Drop-down mode (like Yakuake): the window slides out from the top edge of the screen with a
// global shortcut. Uses KDE's layer-shell-qt (to anchor the window to the screen edge on Wayland)
// and KGlobalAccel (global shortcuts); without them at build time, `available` is false. On
// Windows: a borderless window kept on top, and a hot key (RegisterHotKey).
#pragma once

#include <QtCore/QObject>
#include <QtCore/QPointer>
#include <QtCore/QString>
#include <QtQml/qqmlregistration.h>

class QAction;
class QWindow;

class DropDownController : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(bool available READ available CONSTANT)

public:
    explicit DropDownController(QObject *parent = nullptr);
    ~DropDownController() override;

    bool available() const;

    // Make `window` (before it's first shown) a drop-down: anchored to the top of the active
    // screen, full width, `heightPercent` of the screen's height, above normal windows.
    Q_INVOKABLE bool setUp(QObject *window, int heightPercent);

    // The global shortcut that emits `toggled` (on KDE also listed in the Shortcuts settings).
    Q_INVOKABLE bool setShortcut(const QString &sequence);
#ifdef Q_OS_WIN
    void dispatchHotKey();
#endif

Q_SIGNALS:
    void toggled();

private:
    // Windows: move the hidden/unfocused window to the top of the screen with the mouse pointer.
    void placeOnCurrentScreen();
    // KDE Wayland: update layer-shell desired height for the current screen.
    void updateLayerSize();

    QAction *m_action = nullptr;
    QPointer<QWindow> m_window;
    int m_heightPercent = 50;
#ifdef Q_OS_WIN
    void ensureHotKeyWindow();
    void *m_hotKeyHwnd = nullptr;
    bool m_hotKeyRegistered = false;
    unsigned int m_hotKeyFlags = 0;
    unsigned int m_hotKeyCode = 0;
#endif
};
