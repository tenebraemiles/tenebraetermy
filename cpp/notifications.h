// Desktop notifications through the freedesktop notification service (D-Bus), which KDE Plasma
// and other desktops provide; on Windows, toasts from a single shared tray icon. Clicking a
// notification emits `activated` with the key it was sent with (e.g. a tab id).
#pragma once

#include <QtCore/QHash>
#include <QtCore/QObject>
#include <QtCore/QQueue>
#include <QtCore/QString>
#include <QtQml/qqmlregistration.h>

class DesktopNotifications : public QObject
{
    Q_OBJECT
    QML_ELEMENT

public:
    explicit DesktopNotifications(QObject *parent = nullptr);

    // Show a notification. `key` comes back in `activated` when it's clicked.
    Q_INVOKABLE void notify(const QString &key, const QString &title, const QString &body);

Q_SIGNALS:
    void activated(const QString &key);

private Q_SLOTS:
    void onActionInvoked(uint id, const QString &action);
    void onActivationToken(uint id, const QString &token);
    void onClosed(uint id, uint reason);

#ifndef Q_OS_WIN
private:
    QHash<uint, QString> m_keys;
    QQueue<uint> m_keyOrder;
#endif
};
