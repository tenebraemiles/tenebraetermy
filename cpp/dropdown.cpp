#include "dropdown.h"

#include <QtGui/QAction>
#include <QtGui/QGuiApplication>
#include <QtGui/QKeySequence>
#include <QtGui/QScreen>
#include <QtGui/QWindow>

#ifdef TENEBRAETERMY_KDE
#include <KGlobalAccel>
#include <LayerShellQt/window.h>
#endif

DropDownController::DropDownController(QObject *parent)
    : QObject(parent)
{
}

bool DropDownController::available() const
{
#ifdef TENEBRAETERMY_KDE
    // Layer shell is a Wayland protocol.
    return QGuiApplication::platformName().startsWith(QLatin1String("wayland"));
#else
    return false;
#endif
}

bool DropDownController::setUp(QObject *object, int heightPercent)
{
#ifdef TENEBRAETERMY_KDE
    auto *window = qobject_cast<QWindow *>(object);
    if (!window || !available())
        return false;
    auto *layer = LayerShellQt::Window::get(window);
    layer->setScope(QStringLiteral("tenebraetermy"));
    layer->setLayer(LayerShellQt::Window::LayerTop);
    layer->setAnchors(LayerShellQt::Window::Anchors(LayerShellQt::Window::AnchorTop | LayerShellQt::Window::AnchorLeft
                                                    | LayerShellQt::Window::AnchorRight));
    // Below a panel at the top of the screen, if there is one.
    layer->setExclusiveZone(0);
    layer->setKeyboardInteractivity(LayerShellQt::Window::KeyboardInteractivityOnDemand);
    layer->setWantsToBeOnActiveScreen(true);
    const QScreen *screen = QGuiApplication::primaryScreen();
    const int height = qMax(120, screen->availableGeometry().height() * qBound(10, heightPercent, 100) / 100);
    // Width 0: as wide as the anchors make it (the whole screen).
    layer->setDesiredSize(QSize(0, height));
    window->resize(screen->geometry().width(), height);
    return true;
#else
    Q_UNUSED(object)
    Q_UNUSED(heightPercent)
    return false;
#endif
}

bool DropDownController::setShortcut(const QString &sequence)
{
#ifdef TENEBRAETERMY_KDE
    if (!m_action) {
        m_action = new QAction(this);
        m_action->setObjectName(QStringLiteral("toggle-drop-down"));
        m_action->setText(QStringLiteral("Show / Hide Tenebraetermy"));
        m_action->setProperty("componentDisplayName", QStringLiteral("Tenebraetermy"));
        connect(m_action, &QAction::triggered, this, &DropDownController::toggled);
    }
    const QList<QKeySequence> keys{QKeySequence::fromString(sequence, QKeySequence::PortableText)};
    KGlobalAccel::self()->setDefaultShortcut(m_action, keys);
    // The setting in Tenebraetermy wins over a shortcut saved earlier.
    return KGlobalAccel::self()->setShortcut(m_action, keys, KGlobalAccel::NoAutoloading);
#else
    Q_UNUSED(sequence)
    return false;
#endif
}
