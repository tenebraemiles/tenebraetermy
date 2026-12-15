#include "notifications.h"

#include <QtCore/QVariantMap>

#ifdef Q_OS_WIN
#include <QtCore/QPointer>
#include <QtCore/QTimer>
#include <QtWidgets/QApplication>
#include <QtWidgets/QSystemTrayIcon>

namespace {
// One tray icon shared by all windows on Windows, so multiple windows don't duplicate tray icons.
class SharedTray : public QObject
{
public:
    static SharedTray *instance()
    {
        static QPointer<SharedTray> tray;
        if (!tray) {
            tray = new SharedTray(QApplication::instance());
            // Remove the tray icon before QApplication tears down QWindowsIntegration, preventing
            // shutdown crashes or ghost icons in the Windows 11 taskbar.
            connect(QApplication::instance(), &QCoreApplication::aboutToQuit, tray, &SharedTray::teardown);
        }
        return tray;
    }

    void teardown()
    {
        if (m_hideTray)
            m_hideTray->stop();
        if (m_tray) {
            m_tray->hide();
            delete m_tray;
            m_tray = nullptr;
        }
    }

    void show(DesktopNotifications *owner, const QString &key, const QString &title, const QString &body)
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
                if (m_owner)
                    Q_EMIT m_owner->activated(m_lastKey);
            };
            connect(m_tray, &QSystemTrayIcon::messageClicked, this, open);
            connect(m_tray, &QSystemTrayIcon::activated, this, [open](QSystemTrayIcon::ActivationReason reason) {
                if (reason == QSystemTrayIcon::Trigger)
                    open();
            });
        }
        m_owner = owner;
        m_lastKey = key;
        m_tray->show();
        m_tray->showMessage(title, body, QApplication::windowIcon());
        m_hideTray->start();
    }

private:
    explicit SharedTray(QObject *parent) : QObject(parent) {}

    QSystemTrayIcon *m_tray = nullptr;
    QTimer *m_hideTray = nullptr;
    QPointer<DesktopNotifications> m_owner;
    QString m_lastKey;
};
}
#elif defined(TENEBRAETERMY_KF6_NOTIFICATIONS)
#include <KNotification>
#ifdef TENEBRAETERMY_KF6_WINDOWSYSTEM
#include <KWindowSystem>
#endif
#else
#include <QtDBus/QDBusConnection>
#include <QtDBus/QDBusMessage>
#include <QtDBus/QDBusPendingCallWatcher>
#include <QtDBus/QDBusPendingReply>

namespace {
constexpr int maxTrackedNotifications = 256;
const QString service = QStringLiteral("org.freedesktop.Notifications");
const QString path = QStringLiteral("/org/freedesktop/Notifications");
const QString interface = QStringLiteral("org.freedesktop.Notifications");
}
#endif

DesktopNotifications::DesktopNotifications(QObject *parent)
    : QObject(parent)
{
#if !defined(Q_OS_WIN) && !defined(TENEBRAETERMY_KF6_NOTIFICATIONS)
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
    SharedTray::instance()->show(this, key, title, body);
}
#elif defined(TENEBRAETERMY_KF6_NOTIFICATIONS)
void DesktopNotifications::notify(const QString &key, const QString &title, const QString &body)
{
    auto *notification = new KNotification(QStringLiteral("notification"), KNotification::CloseOnTimeout, this);
    notification->setComponentName(QStringLiteral("tenebraetermy"));
    notification->setIconName(QStringLiteral("tenebraetermy"));
    notification->setTitle(title);
    // Plasma renders notification bodies with StyledText: escape HTML to prevent markup injection
    // from untrusted terminal titles or program output.
    notification->setText(body.toHtmlEscaped());
    auto *action = notification->addDefaultAction(QStringLiteral("Show"));
    connect(action, &KNotificationAction::activated, this, [this, notification, key] {
        const QString token = notification->xdgActivationToken();
        if (!token.isEmpty()) {
            qputenv("XDG_ACTIVATION_TOKEN", token.toUtf8());
#ifdef TENEBRAETERMY_KF6_WINDOWSYSTEM
            KWindowSystem::setCurrentXdgActivationToken(token);
#endif
        }
        Q_EMIT activated(key);
    });
    notification->sendEvent();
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
        if (reply.isValid()) {
            const uint id = reply.value();
            if (!m_keys.contains(id)) {
                while (m_keys.size() >= maxTrackedNotifications && !m_keyOrder.isEmpty())
                    m_keys.remove(m_keyOrder.dequeue());
                m_keyOrder.enqueue(id);
            }
            m_keys.insert(id, key);
        }
        call->deleteLater();
    });
}
#endif

#if defined(Q_OS_WIN) || defined(TENEBRAETERMY_KF6_NOTIFICATIONS)
void DesktopNotifications::onActivationToken(uint, const QString &) {}
void DesktopNotifications::onActionInvoked(uint, const QString &) {}
void DesktopNotifications::onClosed(uint, uint) {}
#else
void DesktopNotifications::onActivationToken(uint id, const QString &token)
{
    // Sent just before ActionInvoked: on Wayland, the window may only come to the front with this
    // token, which Qt uses for the next activation request.
    if (m_keys.contains(id))
        qputenv("XDG_ACTIVATION_TOKEN", token.toUtf8());
}

void DesktopNotifications::onActionInvoked(uint id, const QString &action)
{
    if (!m_keys.contains(id))
        return;
    const QString key = m_keys.take(id);
    m_keyOrder.removeOne(id);
    if (action == QLatin1String("default"))
        Q_EMIT activated(key);
    else
        qunsetenv("XDG_ACTIVATION_TOKEN");
}

void DesktopNotifications::onClosed(uint id, uint)
{
    if (m_keys.remove(id))
        m_keyOrder.removeOne(id);
}
#endif
