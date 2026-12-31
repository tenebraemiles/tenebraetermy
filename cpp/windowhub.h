// The application's windows. Every window is an instance of main.qml; WindowHub opens them, keeps
// terminals alive while they move from one window to another, tells windows when another one
// changed the settings, and quits when the last window closes.
#pragma once

#include <QtCore/QHash>
#include <QtCore/QList>
#include <QtCore/QObject>
#include <QtCore/QPointer>
#include <QtCore/QVariantMap>
#include <QtQml/qqmlregistration.h>

#include "tenebraetermy/src/session.cxxqt.h"

class QQmlComponent;
class QWindow;

class WindowHub : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON

public:
    explicit WindowHub(QObject *parent = nullptr);

    // Open a window (main.qml) with these initial properties.
    Q_INVOKABLE QObject *openWindow(const QVariantMap &properties);
    // The Qt Quick Controls style in use, e.g. "org.kde.desktop", "Fusion" or "FluentWinUI3".
    Q_INVOKABLE QString styleName() const;
    // A window was closed: delete it (and quit after the last one).
    Q_INVOKABLE void closeWindow(QObject *window);
    // The open windows, oldest first.
    Q_INVOKABLE QList<QObject *> windows() const;
    // Keep an object (a terminal being moved) alive until a new owner takes it.
    Q_INVOKABLE QObject *park(QObject *object);
    // Delete a parked object that was never adopted (e.g. failed window open or early close).
    Q_INVOKABLE void discardParked(QObject *object);
    // A session that never runs a shell, for the helpers every window uses (key sequences,
    // themes, profiles). Shared, so it outlives any window's terminals.
    Q_INVOKABLE TerminalSession *helperSession();
    // A window saved new settings: the others reload them.
    Q_INVOKABLE void announceSettingsChanged(QObject *source);
    // A window saved SSH hosts: the others refresh only their SSH panel.
    Q_INVOKABLE void announceSshHostsChanged(QObject *source);
    // Version and runtime environment info for the About dialog (computed on demand).
    Q_INVOKABLE QVariantMap aboutInfo(QObject *window = nullptr) const;
    // Whether the compositor/OS supports background blur behind translucent windows.
    Q_INVOKABLE bool blurSupported() const;
    // Enable or disable compositor background blur behind `window` (KWin via KF6 WindowSystem on
    // Linux; DWM Acrylic / Blur-Behind on Windows). No-op if state is unchanged.
    Q_INVOKABLE void setWindowBlur(QObject *window, bool enabled);
    // Validate a local background image path or file:// URL without decoding full pixels:
    // rejects remote schemes, unreadable files, files >32 MiB, and images >8192x8192 px.
    Q_INVOKABLE QVariantMap validateBackgroundImage(const QString &pathOrUrl) const;
    // Whether the current process is running elevated (Windows Administrator token).
    Q_INVOKABLE bool isElevated() const;
    // Startup CLI overrides (e.g. --profile / --directory / --command from an elevated launch).
    Q_INVOKABLE QVariantMap launchOptions() const;
    // Windows: launch an elevated Tenebraetermy instance via UAC ("runas") opening `profileId`.
    // Returns true if the elevated process was started, false if cancelled or failed.
    Q_INVOKABLE bool launchElevated(const QString &profileId,
                                    const QString &directory = QString(),
                                    const QString &command = QString(),
                                    QObject *parentWindow = nullptr) const;

Q_SIGNALS:
    void settingsChanged(QObject *source);
    void sshHostsChanged(QObject *source);

private:
    QList<QPointer<QObject>> m_windows;
    QList<QPointer<QObject>> m_parked;
    QHash<QWindow *, bool> m_blurState;
    TerminalSession *m_helper = nullptr;
    QQmlComponent *m_windowComponent = nullptr;
};
