// Drop-down mode (like Yakuake): the window slides out from the top edge of the screen with a
// global shortcut. Uses KDE's layer-shell-qt (to anchor the window to the screen edge on Wayland)
// and KGlobalAccel (global shortcuts); without them at build time, `available` is false.
#pragma once

#include <QtCore/QObject>
#include <QtCore/QString>
#include <QtQml/qqmlregistration.h>

class QAction;

class DropDownController : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(bool available READ available CONSTANT)

public:
    explicit DropDownController(QObject *parent = nullptr);

    bool available() const;

    // Make `window` (before it's first shown) a drop-down: anchored to the top of the active
    // screen, full width, `heightPercent` of the screen's height, above normal windows.
    Q_INVOKABLE bool setUp(QObject *window, int heightPercent);

    // The global shortcut that emits `toggled` (also listed in KDE's Shortcuts settings).
    Q_INVOKABLE bool setShortcut(const QString &sequence);

Q_SIGNALS:
    void toggled();

private:
    QAction *m_action = nullptr;
};
