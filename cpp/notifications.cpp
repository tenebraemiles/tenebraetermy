#include "notifications.h"

#include <QtCore/QVariantMap>

#ifdef Q_OS_WIN
#include <QtCore/QTimer>
#include <QtWidgets/QApplication>
#include <QtWidgets/QSystemTrayIcon>
#else
#include <QtDBus/QDBusConnection>
#include <QtDBus/QDBusMessage>
#include <QtDBus/QDBusPendingCallWatcher>
#include <QtDBus/QDBusPendingReply>

namespace {
const QString service = QStringLiteral("org.freedesktop.Notifications");
const QString path = QStringLiteral("/org/freedesktop/Notifications");
const QString interface = QStringLiteral("org.freedesktop.Notifications");
}
#endif

DesktopNotifications::DesktopNotifications(QObject *parent)
    : QObject(parent)
{
#ifndef Q_OS_WIN
    QDBusConnection bus = QDBusConnection::sessionBus();
    bus.connect(service, path, interface, QStringLiteral("ActionInvoked"), this,
                SLOT(onActionInvoked(uint, QString)));
    bus.connect(service, path, interface, QStringLiteral("ActivationToken"), this,
                SLOT(onActivationToken(uint, QString)));
    bus.connect(service, path, interface, QStringLiteral("NotificationClosed"), this,
                SLOT(onClosed(uint, uint)));
#endif
}

#ifdef Q_OS_WIN
// Windows has no session bus: a tray icon's message, which Windows 10 and 11 show as a toast. The
// icon is in the tray only while the last message can still be clicked.
void DesktopNotifications::notify(const QString &key, const QString &title, const QString &body)
{
    if (!QSystemTrayIcon::isSystemTrayAvailable())
        return;
    if (!m_tray) {
        m_tray = new QSystemTrayIcon(QApplication::windowIcon(), this);
        m_tray->setToolTip(QApplication::applicationDisplayName());
        m_hideTray = new QTimer(this);
        m_hideTray->setSingleShot(true);
        m_hideTray->setInterval(60 * 1000);
        connect(m_hideTray, &QTimer::timeout, m_tray, &QSystemTrayIcon::hide);
        const auto open = [this] {
            m_hideTray->stop();
            m_tray->hide();
            Q_EMIT activated(m_lastKey);
        };
        connect(m_tray, &QSystemTrayIcon::messageClicked, this, open);
        connect(m_tray, &QSystemTrayIcon::activated, this, [open](QSystemTrayIcon::ActivationReason reason) {
            if (reason == QSystemTrayIcon::Trigger)
                open();
        });
    }
    m_lastKey = key;
    m_tray->show();
    m_tray->showMessage(title, body, QApplication::windowIcon());
    m_hideTray->start();
}
#else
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
#endif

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
