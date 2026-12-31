#include "windowhub.h"

#include <QtCore/QCoreApplication>
#include <QtCore/QDebug>
#include <QtCore/QFileInfo>
#include <QtCore/QOperatingSystemVersion>
#include <QtCore/QSettings>
#include <QtCore/QSysInfo>
#include <QtCore/QTimer>
#include <QtCore/QUrl>
#include <QtGui/QGuiApplication>
#include <QtGui/QImageReader>
#include <QtQml/QQmlComponent>
#include <QtQml/QQmlContext>
#include <QtQml/QQmlEngine>
#include <QtQuick/QQuickWindow>
#include <QtQuick/QSGRendererInterface>
#include <QtQuickControls2/QQuickStyle>

#ifdef TENEBRAETERMY_KF6_COREADDONS
#include <KAboutData>
#include <kcoreaddons_version.h>
#endif
#ifdef TENEBRAETERMY_KF6_WINDOWSYSTEM
#include <KWindowEffects>
#endif

#ifdef Q_OS_WIN
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <dwmapi.h>
#include <shellapi.h>
#include <string>

namespace {
constexpr DWORD kDwmwaSystemBackdropType = 38;
constexpr int kDwmsbtNone = 1;
constexpr int kDwmsbtTransientWindow = 3; // Acrylic backdrop on Windows 11 22H2+

QString quoteWindowsArg(const QString &arg)
{
    if (!arg.isEmpty() && !arg.contains(QLatin1Char(' ')) && !arg.contains(QLatin1Char('\t'))
        && !arg.contains(QLatin1Char('"'))) {
        return arg;
    }
    QString out;
    out.reserve(arg.size() + 2);
    out.append(QLatin1Char('"'));
    int backslashes = 0;
    for (const QChar ch : arg) {
        if (ch == QLatin1Char('\\')) {
            ++backslashes;
        } else if (ch == QLatin1Char('"')) {
            out.append(QString(backslashes * 2 + 1, QLatin1Char('\\')));
            backslashes = 0;
            out.append(QLatin1Char('"'));
        } else {
            if (backslashes > 0) {
                out.append(QString(backslashes, QLatin1Char('\\')));
                backslashes = 0;
            }
            out.append(ch);
        }
    }
    if (backslashes > 0)
        out.append(QString(backslashes * 2, QLatin1Char('\\')));
    out.append(QLatin1Char('"'));
    return out;
}

QString currentExecutablePath()
{
    std::wstring buf(MAX_PATH, L'\0');
    for (;;) {
        const DWORD len = GetModuleFileNameW(nullptr, buf.data(), static_cast<DWORD>(buf.size()));
        if (len == 0)
            return {};
        if (len < buf.size() - 1) {
            buf.resize(len);
            return QString::fromStdWString(buf);
        }
        buf.resize(buf.size() * 2);
    }
}

bool queryWindowsElevated()
{
    HANDLE token = nullptr;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token))
        return false;
    TOKEN_ELEVATION elevation{};
    DWORD size = 0;
    const BOOL ok = GetTokenInformation(token, TokenElevation, &elevation, sizeof(elevation), &size);
    CloseHandle(token);
    return ok && elevation.TokenIsElevated != 0;
}

QVariantMap parseWindowsLaunchArgs()
{
    QVariantMap out{{QStringLiteral("hasProfile"), false}};
    int argc = 0;
    LPWSTR *argv = CommandLineToArgvW(GetCommandLineW(), &argc);
    if (!argv)
        return out;
    for (int i = 1; i < argc; ++i) {
        const QString arg = QString::fromWCharArray(argv[i]);
        if (arg == QStringLiteral("--profile") && i + 1 < argc) {
            out.insert(QStringLiteral("profile"), QString::fromWCharArray(argv[++i]));
            out.insert(QStringLiteral("hasProfile"), true);
        } else if (arg == QStringLiteral("--directory") && i + 1 < argc) {
            out.insert(QStringLiteral("directory"), QString::fromWCharArray(argv[++i]));
        } else if (arg == QStringLiteral("--command") && i + 1 < argc) {
            out.insert(QStringLiteral("command"), QString::fromWCharArray(argv[++i]));
        }
    }
    LocalFree(argv);
    return out;
}

struct WinAccentPolicy {
    int accentState;
    int accentFlags;
    int gradientColor;
    int animationId;
};

struct WinCompositionAttribData {
    int attribute;
    void *data;
    SIZE_T sizeOfData;
};

using SetWindowCompositionAttributeFn = BOOL(WINAPI *)(HWND, WinCompositionAttribData *);

void applyWindowsBlur(QWindow *window, bool enabled)
{
    if (!window)
        return;
    const HWND hwnd = reinterpret_cast<HWND>(window->winId());
    if (!hwnd)
        return;
    // Windows 11 22H2+: official DWM Acrylic backdrop.
    const int backdrop = enabled ? kDwmsbtTransientWindow : kDwmsbtNone;
    if (SUCCEEDED(DwmSetWindowAttribute(hwnd, kDwmwaSystemBackdropType, &backdrop, sizeof(backdrop))))
        return;
    // Fallback for Windows 10 / earlier Windows 11 builds.
    static const auto setAttr = []() -> SetWindowCompositionAttributeFn {
        if (HMODULE user32 = GetModuleHandleW(L"user32.dll")) {
            return reinterpret_cast<SetWindowCompositionAttributeFn>(
                GetProcAddress(user32, "SetWindowCompositionAttribute"));
        }
        return nullptr;
    }();
    if (!setAttr)
        return;
    WinAccentPolicy policy{};
    policy.accentState = enabled ? 3 : 0; // ACCENT_ENABLE_BLURBEHIND : ACCENT_DISABLED
    WinCompositionAttribData data{19, &policy, sizeof(policy)}; // WCA_ACCENT_POLICY
    setAttr(hwnd, &data);
}
}
#endif

WindowHub::WindowHub(QObject *parent)
    : QObject(parent)
{
}

QObject *WindowHub::openWindow(const QVariantMap &properties)
{
    QQmlEngine *engine = qmlEngine(this);
    if (!engine)
        return nullptr;
    if (!m_windowComponent) {
        m_windowComponent = new QQmlComponent(
            engine, QUrl(QStringLiteral("qrc:/qt/qml/com/tenebrae/term/qml/main.qml")), this);
    }
    // Listed before it completes: a window can open others while it starts (restoring a
    // session), and the list keeps them in order.
    QObject *window = m_windowComponent->beginCreate(engine->rootContext());
    if (!window) {
        qWarning().noquote() << "Couldn't open a window:" << m_windowComponent->errorString();
        return nullptr;
    }
    QQmlEngine::setObjectOwnership(window, QQmlEngine::CppOwnership);
    m_windowComponent->setInitialProperties(window, properties);
    m_windows.append(window);
    m_windowComponent->completeCreate();
    if (m_windowComponent->isError()) {
        qWarning().noquote() << "Couldn't open a window:" << m_windowComponent->errorString();
        m_windows.removeAll(window);
        window->deleteLater();
        return nullptr;
    }
    return window;
}

void WindowHub::closeWindow(QObject *window)
{
    m_windows.removeAll(window);
    m_windows.removeAll(nullptr);
    if (window)
        window->deleteLater();
    if (m_windows.isEmpty())
        QTimer::singleShot(0, QCoreApplication::instance(), &QCoreApplication::quit);
}

QString WindowHub::styleName() const
{
    return QQuickStyle::name();
}

QList<QObject *> WindowHub::windows() const
{
    QList<QObject *> open;
    for (const QPointer<QObject> &window : m_windows)
        if (window)
            open.append(window);
    return open;
}

QObject *WindowHub::park(QObject *object)
{
    if (object) {
        object->setParent(this);
        QQmlEngine::setObjectOwnership(object, QQmlEngine::CppOwnership);
        m_parked.removeAll(nullptr);
        if (!m_parked.contains(object))
            m_parked.append(object);
    }
    return object;
}

void WindowHub::discardParked(QObject *object)
{
    if (!object)
        return;
    m_parked.removeAll(object);
    m_parked.removeAll(nullptr);
    if (object->parent() == this)
        object->deleteLater();
}

TerminalSession *WindowHub::helperSession()
{
    if (!m_helper) {
        m_helper = new TerminalSession;
        m_helper->setParent(this);
        QQmlEngine::setObjectOwnership(m_helper, QQmlEngine::CppOwnership);
    }
    return m_helper;
}

void WindowHub::announceSettingsChanged(QObject *source)
{
    Q_EMIT settingsChanged(source);
}

void WindowHub::announceSshHostsChanged(QObject *source)
{
    Q_EMIT sshHostsChanged(source);
}

QVariantMap WindowHub::aboutInfo(QObject *window) const
{
    QSGRendererInterface::GraphicsApi api = QQuickWindow::graphicsApi();
    if (auto *quickWindow = qobject_cast<QQuickWindow *>(window)) {
        if (auto *iface = quickWindow->rendererInterface())
            api = iface->graphicsApi();
    }
    QString graphicsApi;
    switch (api) {
    case QSGRendererInterface::Vulkan:
        graphicsApi = QStringLiteral("Vulkan");
        break;
    case QSGRendererInterface::OpenGL:
        graphicsApi = QStringLiteral("OpenGL");
        break;
    case QSGRendererInterface::Direct3D11:
        graphicsApi = QStringLiteral("Direct3D 11");
        break;
    case QSGRendererInterface::Direct3D12:
        graphicsApi = QStringLiteral("Direct3D 12");
        break;
    case QSGRendererInterface::Metal:
        graphicsApi = QStringLiteral("Metal");
        break;
    case QSGRendererInterface::Software:
        graphicsApi = QStringLiteral("Software");
        break;
    default:
        graphicsApi = QStringLiteral("Default");
        break;
    }
    QStringList kf6Modules;
#ifdef TENEBRAETERMY_KF6_COREADDONS
    kf6Modules << QStringLiteral("KCoreAddons");
#endif
#ifdef TENEBRAETERMY_KF6_WINDOWSYSTEM
    kf6Modules << QStringLiteral("KWindowSystem");
#endif
#ifdef TENEBRAETERMY_KF6_NOTIFICATIONS
    kf6Modules << QStringLiteral("KNotifications");
#endif
#ifdef TENEBRAETERMY_KF6_CRASH
    kf6Modules << QStringLiteral("KCrash");
#endif
#ifdef TENEBRAETERMY_KF6_ICONTHEMES
    kf6Modules << QStringLiteral("KIconThemes");
#endif
#ifdef TENEBRAETERMY_KDE
    kf6Modules << QStringLiteral("KGlobalAccel") << QStringLiteral("LayerShellQt");
#endif

    QString kf6Version;
    QString description = QStringLiteral("GPU-accelerated terminal emulator");
    QString copyrightText = QStringLiteral("Copyright © 2026 The Tenebraetermy contributors");
    QString homepage = QStringLiteral("https://github.com/tenebraemiles/tenebraetermy");
#ifdef TENEBRAETERMY_KF6_COREADDONS
    kf6Version = QStringLiteral(KCOREADDONS_VERSION_STRING);
    const KAboutData about = KAboutData::applicationData();
    if (!about.shortDescription().isEmpty())
        description = about.shortDescription();
    if (!about.copyrightStatement().isEmpty())
        copyrightText = about.copyrightStatement();
    if (!about.homepage().isEmpty())
        homepage = about.homepage();
#endif

    return {
        {QStringLiteral("version"), QCoreApplication::applicationVersion()},
        {QStringLiteral("description"), description},
        {QStringLiteral("copyright"), copyrightText},
        {QStringLiteral("homepage"), homepage},
        {QStringLiteral("qtVersion"), QString::fromLatin1(qVersion())},
        {QStringLiteral("kf6Version"), kf6Version},
        {QStringLiteral("kf6Modules"), kf6Modules.join(QStringLiteral(", "))},
        {QStringLiteral("blurAvailable"), blurSupported()},
        {QStringLiteral("platform"), QGuiApplication::platformName()},
        {QStringLiteral("style"), QQuickStyle::name()},
        {QStringLiteral("graphicsApi"), graphicsApi},
        {QStringLiteral("os"), QSysInfo::prettyProductName()},
        {QStringLiteral("arch"), QSysInfo::currentCpuArchitecture()},
        {QStringLiteral("configDir"), QFileInfo(QSettings().fileName()).absolutePath()},
    };
}

bool WindowHub::blurSupported() const
{
#ifdef TENEBRAETERMY_KF6_WINDOWSYSTEM
    return KWindowEffects::isEffectAvailable(KWindowEffects::BlurBehind);
#elif defined(Q_OS_WIN)
    return QOperatingSystemVersion::current() >= QOperatingSystemVersion::Windows10;
#else
    return false;
#endif
}

void WindowHub::setWindowBlur(QObject *window, bool enabled)
{
    auto *quickWindow = qobject_cast<QWindow *>(window);
    if (!quickWindow)
        return;
    const auto it = m_blurState.constFind(quickWindow);
    if (it != m_blurState.constEnd() && it.value() == enabled)
        return;
    if (it == m_blurState.constEnd()) {
        connect(quickWindow, &QObject::destroyed, this, [this, quickWindow] {
            m_blurState.remove(quickWindow);
        });
    }
    m_blurState.insert(quickWindow, enabled);
#ifdef TENEBRAETERMY_KF6_WINDOWSYSTEM
    KWindowEffects::enableBlurBehind(quickWindow, enabled);
#elif defined(Q_OS_WIN)
    applyWindowsBlur(quickWindow, enabled);
#else
    Q_UNUSED(enabled);
#endif
}

QVariantMap WindowHub::validateBackgroundImage(const QString &pathOrUrl) const
{
    constexpr qint64 kMaxFileBytes = 32LL * 1024 * 1024;
    constexpr int kMaxDimension = 8192;
    constexpr qint64 kMaxPixels = 33554432LL; // 32 megapixels (~128 MiB max uncompressed RGBA)

    const QString trimmed = pathOrUrl.trimmed();
    if (trimmed.isEmpty()) {
        return {
            {QStringLiteral("valid"), false},
            {QStringLiteral("error"), QString()},
            {QStringLiteral("path"), QString()},
            {QStringLiteral("url"), QString()},
        };
    }

    QString localPath;
    if (trimmed.contains(QStringLiteral("://"))) {
        const QUrl parsed(trimmed);
        if (!parsed.isValid() || !parsed.isLocalFile()) {
            return {
                {QStringLiteral("valid"), false},
                {QStringLiteral("error"), QStringLiteral("Only local image files are allowed.")},
            };
        }
        localPath = parsed.toLocalFile();
    } else {
        localPath = trimmed;
    }

    if (localPath.startsWith(QStringLiteral("//")) || localPath.startsWith(QStringLiteral("\\\\"))) {
        return {
            {QStringLiteral("valid"), false},
            {QStringLiteral("error"), QStringLiteral("Network paths are not allowed for background images.")},
        };
    }

    const QFileInfo info(localPath);
    if (!info.exists() || !info.isFile() || !info.isReadable()) {
        return {
            {QStringLiteral("valid"), false},
            {QStringLiteral("error"), QStringLiteral("Image file could not be read.")},
        };
    }
    if (info.size() <= 0 || info.size() > kMaxFileBytes) {
        return {
            {QStringLiteral("valid"), false},
            {QStringLiteral("error"), QStringLiteral("Image file must be smaller than 32 MiB.")},
        };
    }

    const QString canonical = info.canonicalFilePath();
    if (canonical.isEmpty()) {
        return {
            {QStringLiteral("valid"), false},
            {QStringLiteral("error"), QStringLiteral("Image path could not be resolved.")},
        };
    }

    // Header-only probe: verifies image format and bounds dimensions without allocating pixels.
    QImageReader reader(canonical);
    reader.setAutoTransform(true);
    if (!reader.canRead()) {
        return {
            {QStringLiteral("valid"), false},
            {QStringLiteral("error"), QStringLiteral("Unsupported or corrupted image format.")},
        };
    }
    const QSize size = reader.size();
    if (size.isValid()) {
        const qint64 pixels = static_cast<qint64>(size.width()) * static_cast<qint64>(size.height());
        if (size.width() <= 0 || size.height() <= 0
            || size.width() > kMaxDimension || size.height() > kMaxDimension
            || pixels > kMaxPixels) {
            return {
                {QStringLiteral("valid"), false},
                {QStringLiteral("error"), QStringLiteral("Image dimensions exceed the 8192×8192 / 32 MP limit.")},
            };
        }
    }

    return {
        {QStringLiteral("valid"), true},
        {QStringLiteral("error"), QString()},
        {QStringLiteral("path"), canonical},
        {QStringLiteral("url"), QUrl::fromLocalFile(canonical).toString()},
        {QStringLiteral("width"), size.width()},
        {QStringLiteral("height"), size.height()},
    };
}

bool WindowHub::isElevated() const
{
#ifdef Q_OS_WIN
    static const bool elevated = queryWindowsElevated();
    return elevated;
#else
    return false;
#endif
}

QVariantMap WindowHub::launchOptions() const
{
#ifdef Q_OS_WIN
    static const QVariantMap options = parseWindowsLaunchArgs();
    return options;
#else
    return {{QStringLiteral("hasProfile"), false}};
#endif
}

bool WindowHub::launchElevated(const QString &profileId,
                               const QString &directory,
                               const QString &command,
                               QObject *parentWindow) const
{
#ifdef Q_OS_WIN
    const QString exe = currentExecutablePath();
    if (exe.isEmpty())
        return false;

    QStringList parts;
    parts << QStringLiteral("--profile") << quoteWindowsArg(profileId);
    const QString trimmedDir = directory.trimmed();
    if (!trimmedDir.isEmpty())
        parts << QStringLiteral("--directory") << quoteWindowsArg(trimmedDir);
    const QString trimmedCmd = command.trimmed();
    if (!trimmedCmd.isEmpty())
        parts << QStringLiteral("--command") << quoteWindowsArg(trimmedCmd);

    const std::wstring exeWide = exe.toStdWString();
    const std::wstring paramsWide = parts.join(QLatin1Char(' ')).toStdWString();
    std::wstring dirWide;
    if (!trimmedDir.isEmpty() && !trimmedDir.startsWith(QLatin1Char('/'))
        && QFileInfo(trimmedDir).isDir()) {
        dirWide = trimmedDir.toStdWString();
    }

    HWND hwnd = nullptr;
    if (auto *win = qobject_cast<QWindow *>(parentWindow))
        hwnd = reinterpret_cast<HWND>(win->winId());

    SHELLEXECUTEINFOW sei{};
    sei.cbSize = sizeof(sei);
    sei.fMask = SEE_MASK_NOASYNC;
    sei.hwnd = hwnd;
    sei.lpVerb = L"runas";
    sei.lpFile = exeWide.c_str();
    sei.lpParameters = paramsWide.c_str();
    sei.lpDirectory = dirWide.empty() ? nullptr : dirWide.c_str();
    sei.nShow = SW_SHOWNORMAL;

    if (!ShellExecuteExW(&sei)) {
        const DWORD err = GetLastError();
        if (err != ERROR_CANCELLED)
            qWarning() << "Failed to launch elevated Tenebraetermy instance, Win32 error:" << err;
        return false;
    }
    return true;
#else
    Q_UNUSED(profileId);
    Q_UNUSED(directory);
    Q_UNUSED(command);
    Q_UNUSED(parentWindow);
    return false;
#endif
}
