// Application startup: desktop integration (KDE style), graphics backend, QML engine.
#pragma once

#include <QtCore/QDir>
#include <QtCore/QFileInfo>
#include <QtCore/QLibraryInfo>
#include <QtCore/QSettings>
#include <QtCore/QStandardPaths>
#include <QtCore/QUrl>
#include <QtCore/QtGlobal>
#include <QtGui/QDesktopServices>
#include <QtGui/QIcon>
#include <QtGui/QStyleHints>
#include <QtCore/QOperatingSystemVersion>
#include <QtGui/QVulkanInstance>
#include <QtQml/QQmlApplicationEngine>
#include <QtQuick/QQuickWindow>
#include <QtQuick/QSGRendererInterface>
#include <QtQuickControls2/QQuickStyle>
#include <QtWidgets/QApplication>
#include <rhi/qrhi.h>
#include <rhi/qrhi_platform.h>

#ifdef TENEBRAETERMY_KF6_COREADDONS
#include <KAboutData>
#include <kcoreaddons_version.h>
#endif
#ifdef TENEBRAETERMY_KF6_CRASH
#include <KCrash>
#endif
#ifdef TENEBRAETERMY_KF6_ICONTHEMES
#include <KIconTheme>
#endif

#include "images.h"

// Path of the settings file (what QML's Settings and QSettings use), e.g.
// ~/.config/tenebraetermy/tenebraetermy.conf (Windows: %APPDATA%\tenebraetermy\tenebraetermy.ini,
// see runApplication). User themes live in a folder next to it.
inline QString configFilePath()
{
    return QSettings().fileName();
}

// The desktop's bell sound. On Wayland, Qt uses the xdg-system-bell protocol, so KDE plays the
// bell configured in its notification settings.
inline void systemBeep()
{
    QApplication::beep();
}

// Open a link with the desktop's default application (browser, file manager, mail client...).
inline void openUrl(const QString &url)
{
    QDesktopServices::openUrl(QUrl(url, QUrl::TolerantMode));
}

// Make Qt Quick render with Vulkan when it works on this machine, otherwise keep Qt's default
// (OpenGL). On Windows (D3D11) and macOS (Metal) Qt's default is kept. Must be called after the
// application object exists and before any window does.
// An explicit QSG_RHI_BACKEND environment variable always wins.
inline bool preferVulkan()
{
    if (qEnvironmentVariableIsSet("QSG_RHI_BACKEND"))
        return false;

#if QT_CONFIG(vulkan) && __has_include(<vulkan/vulkan.h>) && !defined(Q_OS_WIN) && !defined(Q_OS_DARWIN)
    // Probe with a throwaway instance + QRhi: this catches missing drivers and unusable GPUs.
    QVulkanInstance instance;
    if (!instance.create())
        return false;
    QRhiVulkanInitParams params;
    params.inst = &instance;
    if (!QRhi::probe(QRhi::Vulkan, &params))
        return false;

    QQuickWindow::setGraphicsApi(QSGRendererInterface::Vulkan);
    return true;
#else
    return false;
#endif
}

// Whether a QML module (e.g. "org/kde/desktop") is installed in any QML import path.
inline bool qmlModuleInstalled(const QString &relativePath)
{
    QStringList paths = {QLibraryInfo::path(QLibraryInfo::QmlImportsPath)};
    paths += qEnvironmentVariable("QML_IMPORT_PATH").split(QDir::listSeparator(), Qt::SkipEmptyParts);
    for (const QString &path : paths) {
        if (QFileInfo::exists(path + QLatin1Char('/') + relativePath + QStringLiteral("/qmldir")))
            return true;
    }
    return false;
}

// Use the desktop's look: KDE's "org.kde.desktop" Controls style (Breeze + the user's color scheme,
// via the Plasma platform theme) when available, otherwise Fusion with the system palette. On
// Windows: FluentWinUI3 on Windows 11, the classic Windows style before.
// QT_QUICK_CONTROLS_STYLE always wins.
inline void applyDesktopStyle()
{
    if (qEnvironmentVariableIsSet("QT_QUICK_CONTROLS_STYLE"))
        return;
#ifdef Q_OS_WIN
    if (QOperatingSystemVersion::current() >= QOperatingSystemVersion::Windows11)
        QQuickStyle::setStyle(QStringLiteral("FluentWinUI3"));
    else
        QQuickStyle::setStyle(QStringLiteral("Windows"));
#else
    if (qmlModuleInstalled(QStringLiteral("org/kde/desktop")))
        QQuickStyle::setStyle(QStringLiteral("org.kde.desktop"));
    else
        QQuickStyle::setStyle(QStringLiteral("Fusion"));
#endif
}

#ifdef Q_OS_WIN
// shell32 (not through windows.h, whose macros clash with other headers here).
extern "C" __declspec(dllimport) long __stdcall SetCurrentProcessExplicitAppUserModelID(const wchar_t *appId);
#endif

// Windows: once installed (the installer registers the app id, see packaging/windows), claim the
// same app id as the Start menu shortcut, so toasts show Tenebraetermy's name and icon and the
// taskbar groups the windows with the pinned shortcut. A portable copy keeps the default.
inline void useWindowsAppId()
{
#ifdef Q_OS_WIN
    const QString id = QStringLiteral("Tenebraetermy.Tenebraetermy");
    for (const char *root : {"HKEY_CURRENT_USER", "HKEY_LOCAL_MACHINE"}) {
        const QSettings registry(QString::fromLatin1(root) + QStringLiteral("\\Software\\Classes\\AppUserModelId\\") + id,
                                 QSettings::NativeFormat);
        if (registry.contains(QStringLiteral("DisplayName"))) {
            SetCurrentProcessExplicitAppUserModelID(reinterpret_cast<const wchar_t *>(id.utf16()));
            return;
        }
    }
#endif
}

// Windows has no icon theme: use the Breeze icons built in (assets/icon-themes), light or dark
// after the system's mode, also when it changes. Elsewhere the desktop's theme is used; builds
// with the icons built in (the AppImage, see build.rs) fall back to them for icons it lacks.
inline void useBundledIconTheme()
{
#if defined(TENEBRAETERMY_BUNDLED_ICONS) && !defined(Q_OS_WIN)
    QIcon::setThemeSearchPaths(QIcon::themeSearchPaths() << QStringLiteral(":/icon-themes"));
    const auto applyFallback = [](Qt::ColorScheme scheme) {
        QIcon::setFallbackThemeName(scheme == Qt::ColorScheme::Dark ? QStringLiteral("breeze-dark")
                                                                    : QStringLiteral("breeze"));
    };
    QStyleHints *hints = QGuiApplication::styleHints();
    applyFallback(hints->colorScheme());
    QObject::connect(hints, &QStyleHints::colorSchemeChanged, qApp, applyFallback);
#endif
#ifdef Q_OS_WIN
    QIcon::setThemeSearchPaths({QStringLiteral(":/icon-themes")});
    const auto apply = [](Qt::ColorScheme scheme) {
        QIcon::setThemeName(scheme == Qt::ColorScheme::Dark ? QStringLiteral("breeze-dark")
                                                            : QStringLiteral("breeze"));
    };
    QStyleHints *hints = QGuiApplication::styleHints();
    apply(hints->colorScheme());
    QObject::connect(hints, &QStyleHints::colorSchemeChanged, qApp, apply);
#endif
}

// The bundled application icon: a simplified drawing for small sizes, the detailed one otherwise.
inline QIcon appIcon()
{
    QIcon icon;
    for (int size : {16, 22, 24})
        icon.addFile(QStringLiteral(":/icons/tenebraetermy-small.svg"), QSize(size, size));
    for (int size : {32, 48, 64, 128, 256, 512})
        icon.addFile(QStringLiteral(":/icons/tenebraetermy.svg"), QSize(size, size));
    return icon;
}

#ifdef Q_OS_WIN
// Let the terminal's background opacity show the desktop. The windows already have an alpha
// channel and Direct3D draws them through Direct Composition, but Windows also keeps a GDI
// "redirection" surface under that, which is opaque white, so a translucent terminal looked
// whitish instead. Qt can create windows without it; Qt says this suits only Direct3D windows,
// which all of ours are (menus and dialogs are Qt Quick windows too, file dialogs are native).
// Not when another graphics backend is asked for, and an explicit setting wins.
inline void allowTranslucentWindows()
{
    const QByteArray backend = qgetenv("QSG_RHI_BACKEND").toLower();
    const QByteArray quickBackend = qgetenv("QT_QUICK_BACKEND").toLower();
    const bool direct3d = (backend.isEmpty() || backend.startsWith("d3d"))
        && (quickBackend.isEmpty() || quickBackend == "rhi");
    if (direct3d && !qEnvironmentVariableIsSet("QT_QPA_DISABLE_REDIRECTION_SURFACE"))
        qputenv("QT_QPA_DISABLE_REDIRECTION_SURFACE", "1");
}
#endif

// Create the application, load the QML interface and run the event loop.
inline int runApplication(const QString &version)
{
    // QApplication (not QGuiApplication): the KDE Controls style draws through QStyle.
    static int argc = 1;
    static char arg0[] = "tenebraetermy";
    static char *argv[] = {arg0, nullptr};
#ifdef Q_OS_WIN
    // Qt keeps settings in the registry on Windows by default; use an ini file like on Linux, as
    // profiles, themes and ssh-hosts.json live next to it (configFilePath). Before anything
    // reads settings.
    QSettings::setDefaultFormat(QSettings::IniFormat);
    allowTranslucentWindows();
#endif
#ifdef TENEBRAETERMY_KF6_ICONTHEMES
    // Initialize the KDE/Breeze icon theme before QApplication so icons resolve cleanly even
    // outside a Plasma session (recommended by KF6 KIconThemes).
    KIconTheme::initTheme();
#endif
    QApplication app(argc, argv);
    QApplication::setOrganizationName(QStringLiteral("tenebraetermy"));
    QApplication::setApplicationName(QStringLiteral("tenebraetermy"));
    QApplication::setApplicationDisplayName(QStringLiteral("Tenebraetermy"));
    QApplication::setApplicationVersion(version);
#ifndef Q_OS_WIN
    // Matches assets/tenebraetermy.desktop: on Wayland this is the app id the taskbar uses to find
    // the launcher entry (and its icon). Only claim it when the entry is installed
    // (scripts/install-user.sh): Qt registers the id with the desktop portal, which rejects ids
    // without a .desktop file. Without it, Wayland still uses the executable name, the same id.
    const QString desktopFile = QStringLiteral("tenebraetermy.desktop");
    const bool hasDesktopFile =
        !QStandardPaths::locate(QStandardPaths::ApplicationsLocation, desktopFile).isEmpty();
    if (hasDesktopFile)
        QApplication::setDesktopFileName(QStringLiteral("tenebraetermy"));
#endif
#ifdef TENEBRAETERMY_KF6_COREADDONS
    KAboutData aboutData(
        QStringLiteral("tenebraetermy"),
        QStringLiteral("Tenebraetermy"),
        version,
        QStringLiteral("GPU-accelerated terminal emulator"),
        KAboutLicense::GPL_V3,
        QStringLiteral("Copyright © 2026 The Tenebraetermy contributors"),
        QString(),
        QStringLiteral("https://github.com/tenebraemiles/tenebraetermy"),
        QStringLiteral("https://github.com/tenebraemiles/tenebraetermy/issues"));
    aboutData.setOrganizationDomain("tenebraetermy");
#ifndef Q_OS_WIN
    aboutData.setDesktopFileName(hasDesktopFile ? QStringLiteral("tenebraetermy") : QString());
#endif
    aboutData.addComponent(QStringLiteral("KDE Frameworks"),
                           QStringLiteral("Desktop integration and window effects"),
                           QStringLiteral(KCOREADDONS_VERSION_STRING),
                           QStringLiteral("https://develop.kde.org/products/frameworks/"),
                           KAboutLicense::LGPL_V3);
    aboutData.addComponent(QStringLiteral("alacritty_terminal"),
                           QStringLiteral("Terminal emulation engine"),
                           QString(),
                           QStringLiteral("https://github.com/alacritty/alacritty"));
    aboutData.addComponent(QStringLiteral("cosmic-text"),
                           QStringLiteral("Text shaping and font rendering"),
                           QString(),
                           QStringLiteral("https://github.com/pop-os/cosmic-text"));
    KAboutData::setApplicationData(aboutData);
    // Keep organizationName consistent with existing ~/.config/tenebraetermy/ storage.
    QApplication::setOrganizationName(QStringLiteral("tenebraetermy"));
#endif
#ifdef TENEBRAETERMY_KF6_CRASH
    KCrash::initialize();
#endif
    QApplication::setWindowIcon(appIcon());
    useWindowsAppId();
    useBundledIconTheme();

    applyDesktopStyle();
    preferVulkan();
    // Give windows an alpha channel so the terminal background can be translucent.
    QQuickWindow::setDefaultAlphaBuffer(true);

    QQmlApplicationEngine engine;
    // Images shown in terminals (Sixel, kitty graphics): "image://terminal/<id>".
    engine.addImageProvider(QStringLiteral("terminal"), new TerminalImageProvider);
    // app.qml opens the windows (each one a main.qml, see WindowHub).
    engine.load(QUrl(QStringLiteral("qrc:/qt/qml/com/tenebrae/term/qml/app.qml")));
    if (engine.rootObjects().isEmpty())
        return 1;
    // No window could be opened (see WindowHub::openWindow): nothing would ever quit.
    QObject *hub = engine.singletonInstance<QObject *>(QStringLiteral("com.tenebrae.term"),
                                                       QStringLiteral("WindowHub"));
    QList<QObject *> windows;
    if (!hub || !QMetaObject::invokeMethod(hub, "windows", qReturnArg(windows))
            || windows.isEmpty())
        return 1;
    // WindowHub quits after the last window: a hidden drop-down window still counts.
    QApplication::setQuitOnLastWindowClosed(false);
    return app.exec();
}
