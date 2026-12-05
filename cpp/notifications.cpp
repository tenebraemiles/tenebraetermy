#include "notifications.h"

#include <QtDBus/QDBusConnection>
#include <QtDBus/QDBusMessage>
#include <QtDBus/QDBusPendingCallWatcher>
#include <QtDBus/QDBusPendingReply>
#include <QtCore/QVariantMap>

namespace {
const QString service = QStringLiteral("org.freedesktop.Notifications");
const QString path = QStringLiteral("/org/freedesktop/Notifications");
const QString interface = QStringLiteral("org.freedesktop.Notifications");
}

DesktopNotifications::DesktopNotifications(QObject *parent)
    : QObject(parent)
{
    QDBusConnection bus = QDBusConnection::sessionBus();
    bus.connect(service, path, interface, QStringLiteral("ActionInvoked"), this,
                SLOT(onActionInvoked(uint, QString)));
    bus.connect(service, path, interface, QStringLiteral("ActivationToken"), this,
                SLOT(onActivationToken(uint, QString)));
    bus.connect(service, path, interface, QStringLiteral("NotificationClosed"), this,
                SLOT(onClosed(uint, uint)));
}

void DesktopNotifications::notify(const QString &key, const QString &title, const QString &body)
{
    QDBusMessage message = QDBusMessage::createMethodCall(service, path, interface, QStringLiteral("Notify"));
    QVariantMap hints;
    // Lets the desktop show the application's name and icon, and group its notifications.
    hints.insert(QStringLiteral("desktop-entry"), QStringLiteral("tenebraetermy"));
    message << QStringLiteral("Tenebraetermy") // application name
            << uint(0)                          // replaces no earlier notification
            << QStringLiteral("utilities-terminal")
            << title << body
            << QStringList{QStringLiteral("default"), QStringLiteral("Show")}
            << hints
            << int(-1); // the desktop's default timeout
    auto *watcher = new QDBusPendingCallWatcher(QDBusConnection::sessionBus().asyncCall(message), this);
    connect(watcher, &QDBusPendingCallWatcher::finished, this, [this, key](QDBusPendingCallWatcher *call) {
        const QDBusPendingReply<uint> reply = *call;
        if (reply.isValid())
            m_keys.insert(reply.value(), key);
        call->deleteLater();
    });
}

void DesktopNotifications::onActivationToken(uint id, const QString &token)
{
    // Sent just before ActionInvoked: on Wayland, the window may only come to the front with this
    // token, which Qt uses for the next activation request.
    if (m_keys.contains(id))
        qputenv("XDG_ACTIVATION_TOKEN", token.toUtf8());
}

void DesktopNotifications::onActionInvoked(uint id, const QString &action)
{
    if (action == QLatin1String("default") && m_keys.contains(id))
        Q_EMIT activated(m_keys.value(id));
}

void DesktopNotifications::onClosed(uint id, uint)
{
    m_keys.remove(id);
}
