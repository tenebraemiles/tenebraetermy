#include "dropdown.h"

#include <QtGui/QAction>
#include <QtGui/QCursor>
#include <QtGui/QGuiApplication>
#include <QtGui/QKeySequence>
#include <QtGui/QScreen>
#include <QtGui/QWindow>

#ifdef TENEBRAETERMY_KDE
#include <KGlobalAccel>
#include <LayerShellQt/window.h>
#endif

#ifdef Q_OS_WIN
#include <QtCore/QAbstractEventDispatcher>
#include <QtCore/QAbstractNativeEventFilter>
#include <windows.h>

namespace {
// Id of the hot key registered with RegisterHotKey (one per application).
constexpr int hotKeyId = 0x7454;

// The virtual-key code for a Qt key, 0 if it has none here.
UINT virtualKey(int key)
{
    if ((key >= Qt::Key_A && key <= Qt::Key_Z) || (key >= Qt::Key_0 && key <= Qt::Key_9))
        return UINT(key); // the same codes as the characters
    if (key >= Qt::Key_F1 && key <= Qt::Key_F24)
        return UINT(VK_F1 + (key - Qt::Key_F1));
    switch (key) {
    case Qt::Key_Return:
    case Qt::Key_Enter: return VK_RETURN;
    case Qt::Key_Space: return VK_SPACE;
    case Qt::Key_Tab: return VK_TAB;
    case Qt::Key_Escape: return VK_ESCAPE;
    case Qt::Key_Backspace: return VK_BACK;
    case Qt::Key_Insert: return VK_INSERT;
    case Qt::Key_Delete: return VK_DELETE;
    case Qt::Key_Home: return VK_HOME;
    case Qt::Key_End: return VK_END;
    case Qt::Key_PageUp: return VK_PRIOR;
    case Qt::Key_PageDown: return VK_NEXT;
    case Qt::Key_Left: return VK_LEFT;
    case Qt::Key_Right: return VK_RIGHT;
    case Qt::Key_Up: return VK_UP;
    case Qt::Key_Down: return VK_DOWN;
    case Qt::Key_Pause: return VK_PAUSE;
    case Qt::Key_Print: return VK_SNAPSHOT;
    case Qt::Key_ScrollLock: return VK_SCROLL;
    case Qt::Key_CapsLock: return VK_CAPITAL;
    case Qt::Key_NumLock: return VK_NUMLOCK;
    case Qt::Key_QuoteLeft:
    case Qt::Key_AsciiTilde: return VK_OEM_3; // the key left of 1 on US keyboards
    case Qt::Key_Minus:
    case Qt::Key_Underscore: return VK_OEM_MINUS;
    case Qt::Key_Equal:
    case Qt::Key_Plus: return VK_OEM_PLUS;
    case Qt::Key_BracketLeft:
    case Qt::Key_BraceLeft: return VK_OEM_4;
    case Qt::Key_Backslash:
    case Qt::Key_Bar: return VK_OEM_5;
    case Qt::Key_BracketRight:
    case Qt::Key_BraceRight: return VK_OEM_6;
    case Qt::Key_Semicolon:
    case Qt::Key_Colon: return VK_OEM_1;
    case Qt::Key_Apostrophe:
    case Qt::Key_QuoteDbl: return VK_OEM_7;
    case Qt::Key_Comma:
    case Qt::Key_Less: return VK_OEM_COMMA;
    case Qt::Key_Period:
    case Qt::Key_Greater: return VK_OEM_PERIOD;
    case Qt::Key_Slash:
    case Qt::Key_Question: return VK_OEM_2;
    }
    return 0;
}
}

// Passes WM_HOTKEY (posted to the GUI thread, as the hot key has no window) on as `toggled`.
class DropDownController::HotKeyFilter : public QAbstractNativeEventFilter
{
public:
    explicit HotKeyFilter(DropDownController *controller) : m_controller(controller) {}

    bool nativeEventFilter(const QByteArray &type, void *message, qintptr *) override
    {
        const MSG *msg = static_cast<const MSG *>(message);
        if (type == "windows_generic_MSG" && msg->message == WM_HOTKEY && int(msg->wParam) == hotKeyId) {
            m_controller->placeOnCurrentScreen();
            Q_EMIT m_controller->toggled();
            return true;
        }
        return false;
    }

private:
    DropDownController *m_controller;
};
#endif

DropDownController::DropDownController(QObject *parent)
    : QObject(parent)
{
}

DropDownController::~DropDownController()
{
#ifdef Q_OS_WIN
    if (m_hotKeyRegistered)
        UnregisterHotKey(nullptr, hotKeyId);
    if (m_hotKeyFilter) {
        if (auto *dispatcher = QAbstractEventDispatcher::instance())
            dispatcher->removeNativeEventFilter(m_hotKeyFilter);
        delete m_hotKeyFilter;
    }
#endif
}

bool DropDownController::available() const
{
#if defined(TENEBRAETERMY_KDE)
    // Layer shell is a Wayland protocol.
    return QGuiApplication::platformName().startsWith(QLatin1String("wayland"));
#elif defined(Q_OS_WIN)
    return true;
#else
    return false;
#endif
}

void DropDownController::updateLayerSize()
{
#ifdef TENEBRAETERMY_KDE
    if (!m_window || !available())
        return;
    const QScreen *screen = m_window->screen();
    if (!screen)
        screen = QGuiApplication::primaryScreen();
    if (!screen)
        return;
    auto *layer = LayerShellQt::Window::get(m_window);
    const int height = qMax(120, screen->availableGeometry().height() * m_heightPercent / 100);
    // Width 0: as wide as the anchors make it (the whole screen).
    layer->setDesiredSize(QSize(0, height));
    m_window->resize(screen->geometry().width(), height);
#endif
}

bool DropDownController::setUp(QObject *object, int heightPercent)
{
#ifdef TENEBRAETERMY_KDE
    auto *window = qobject_cast<QWindow *>(object);
    if (!window || !available())
        return false;
    m_window = window;
    m_heightPercent = qBound(10, heightPercent, 100);
    auto *layer = LayerShellQt::Window::get(window);
    layer->setScope(QStringLiteral("tenebraetermy"));
    layer->setLayer(LayerShellQt::Window::LayerTop);
    layer->setAnchors(LayerShellQt::Window::Anchors(LayerShellQt::Window::AnchorTop | LayerShellQt::Window::AnchorLeft
                                                    | LayerShellQt::Window::AnchorRight));
    // Below a panel at the top of the screen, if there is one.
    layer->setExclusiveZone(0);
    layer->setKeyboardInteractivity(LayerShellQt::Window::KeyboardInteractivityOnDemand);
    layer->setWantsToBeOnActiveScreen(true);
    connect(window, &QWindow::screenChanged, this, &DropDownController::updateLayerSize, Qt::UniqueConnection);
    updateLayerSize();
    return true;
#elif defined(Q_OS_WIN)
    // A borderless window above the others, not in the taskbar (Qt::Tool), placed at the top of
    // the screen each time the shortcut shows it.
    auto *window = qobject_cast<QWindow *>(object);
    if (!window)
        return false;
    m_window = window;
    m_heightPercent = qBound(10, heightPercent, 100);
    window->setFlags(window->flags() | Qt::Tool | Qt::FramelessWindowHint | Qt::WindowStaysOnTopHint);
    placeOnCurrentScreen();
    return true;
#else
    Q_UNUSED(object)
    Q_UNUSED(heightPercent)
    return false;
#endif
}

void DropDownController::placeOnCurrentScreen()
{
    if (!m_window || (m_window->isVisible() && m_window->isActive()))
        return;
    // The screen with the mouse pointer: where the user is working.
    QScreen *screen = QGuiApplication::screenAt(QCursor::pos());
    if (!screen)
        screen = QGuiApplication::primaryScreen();
    if (!screen)
        return;
    // The available area leaves out the taskbar.
    const QRect area = screen->availableGeometry();
    const int height = qMax(120, area.height() * m_heightPercent / 100);
    m_window->setScreen(screen);
    m_window->setGeometry(area.x(), area.y(), area.width(), height);
}

bool DropDownController::setShortcut(const QString &sequence)
{
#ifdef TENEBRAETERMY_KDE
    if (!m_action) {
        m_action = new QAction(this);
        m_action->setObjectName(QStringLiteral("toggle-drop-down"));
        m_action->setText(QStringLiteral("Show / Hide Tenebraetermy"));
        m_action->setProperty("componentDisplayName", QStringLiteral("Tenebraetermy"));
        connect(m_action, &QAction::triggered, this, [this] {
            updateLayerSize();
            Q_EMIT toggled();
        });
    }
    const QList<QKeySequence> keys{QKeySequence::fromString(sequence, QKeySequence::PortableText)};
    KGlobalAccel::self()->setDefaultShortcut(m_action, keys);
    // The setting in Tenebraetermy wins over a shortcut saved earlier.
    return KGlobalAccel::self()->setShortcut(m_action, keys, KGlobalAccel::NoAutoloading);
#elif defined(Q_OS_WIN)
    const QKeySequence keys = QKeySequence::fromString(sequence, QKeySequence::PortableText);
    if (keys.isEmpty())
        return false;
    const QKeyCombination combination = keys[0];
    const UINT key = virtualKey(combination.key());
    if (!key)
        return false;
    const Qt::KeyboardModifiers modifiers = combination.keyboardModifiers();
    UINT flags = MOD_NOREPEAT;
    if (modifiers & Qt::ControlModifier)
        flags |= MOD_CONTROL;
    if (modifiers & Qt::AltModifier)
        flags |= MOD_ALT;
    if (modifiers & Qt::ShiftModifier)
        flags |= MOD_SHIFT;
    if (modifiers & Qt::MetaModifier)
        flags |= MOD_WIN;

    if (!m_hotKeyFilter) {
        auto *dispatcher = QAbstractEventDispatcher::instance();
        if (!dispatcher)
            return false;
        m_hotKeyFilter = new HotKeyFilter(this);
        dispatcher->installNativeEventFilter(m_hotKeyFilter);
    }

    const bool hadPrevious = m_hotKeyRegistered;
    const UINT prevFlags = m_hotKeyFlags;
    const UINT prevCode = m_hotKeyCode;
    if (hadPrevious)
        UnregisterHotKey(nullptr, hotKeyId);

    // Fails if another application has the same shortcut; restore the previous one if so.
    if (RegisterHotKey(nullptr, hotKeyId, flags, key)) {
        m_hotKeyRegistered = true;
        m_hotKeyFlags = flags;
        m_hotKeyCode = key;
        return true;
    }
    m_hotKeyRegistered = hadPrevious && RegisterHotKey(nullptr, hotKeyId, prevFlags, prevCode);
    return false;
#else
    Q_UNUSED(sequence)
    return false;
#endif
}
