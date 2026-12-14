#include "windowhub.h"

#include <QtCore/QCoreApplication>
#include <QtCore/QDebug>
#include <QtCore/QFileInfo>
#include <QtCore/QSettings>
#include <QtCore/QSysInfo>
#include <QtCore/QTimer>
#include <QtGui/QGuiApplication>
#include <QtQml/QQmlComponent>
#include <QtQml/QQmlContext>
#include <QtQml/QQmlEngine>
#include <QtQuick/QQuickWindow>
#include <QtQuick/QSGRendererInterface>
#include <QtQuickControls2/QQuickStyle>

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
    return {
        {QStringLiteral("version"), QCoreApplication::applicationVersion()},
        {QStringLiteral("qtVersion"), QString::fromLatin1(qVersion())},
        {QStringLiteral("platform"), QGuiApplication::platformName()},
        {QStringLiteral("style"), QQuickStyle::name()},
        {QStringLiteral("graphicsApi"), graphicsApi},
        {QStringLiteral("os"), QSysInfo::prettyProductName()},
        {QStringLiteral("arch"), QSysInfo::currentCpuArchitecture()},
        {QStringLiteral("configDir"), QFileInfo(QSettings().fileName()).absolutePath()},
    };
}
