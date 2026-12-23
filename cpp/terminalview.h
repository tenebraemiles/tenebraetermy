// TerminalView: a GPU-rendered terminal as a Qt Quick item.
//
// Rendering goes through Qt's RHI (Vulkan / OpenGL / Metal / D3D, whichever Qt Quick uses).
// Terminal state, fonts and geometry come from the Rust `TerminalSession`.
#pragma once

#include <QtCore/QMetaObject>
#include <QtCore/QTimer>
#include <QtQml/qqmlregistration.h>
#include <QtQuick/QQuickRhiItem>

#include "tenebraetermy/src/session.cxxqt.h"

class TerminalView : public QQuickRhiItem
{
    Q_OBJECT
    QML_ELEMENT
    // The terminal shown. It can move to another view (another window): releaseSession() hands it
    // over, still running, and adoptSession() takes it.
    Q_PROPERTY(TerminalSession *session READ session NOTIFY sessionChanged)
    // Hide the mouse pointer while typing; it comes back when the mouse moves.
    Q_PROPERTY(bool hidePointerWhileTyping MEMBER m_hidePointerWhileTyping NOTIFY hidePointerWhileTypingChanged)
    // Active IME preedit text (Windows MS-IME / CJK composition), empty when not composing.
    Q_PROPERTY(QString preeditText READ preeditText NOTIFY preeditTextChanged)
    // Cursor rectangle in item coordinates (tracks cursor for IME preedit overlay).
    Q_PROPERTY(QRectF cursorRect READ cursorRect NOTIFY cursorRectChanged)

public:
    explicit TerminalView(QQuickItem *parent = nullptr);

    TerminalSession *session() const { return m_session; }
    QString preeditText() const { return m_preeditText; }
    QRectF cursorRect() const { return m_lastCursorRect; }

    // Hand the session over (its shell keeps running); this view gets a new, idle one. The
    // caller must give the session a new owner (WindowHub.park, then adoptSession).
    Q_INVOKABLE TerminalSession *releaseSession();
    // Show this (running) session instead of the view's own idle one.
    Q_INVOKABLE void adoptSession(TerminalSession *session);

Q_SIGNALS:
    void sessionChanged();
    void hidePointerWhileTypingChanged();
    void preeditTextChanged();
    void cursorRectChanged();
    // Open the context menu at this position (item coordinates).
    void contextMenuRequested(QPointF position);

protected:
    QQuickRhiItemRenderer *createRenderer() override;

    bool event(QEvent *event) override;
    void keyPressEvent(QKeyEvent *event) override;
    void keyReleaseEvent(QKeyEvent *event) override;
    void hoverLeaveEvent(QHoverEvent *event) override;
    void inputMethodEvent(QInputMethodEvent *event) override;
    QVariant inputMethodQuery(Qt::InputMethodQuery query) const override;
    void mousePressEvent(QMouseEvent *event) override;
    void mouseDoubleClickEvent(QMouseEvent *event) override;
    void mouseReleaseEvent(QMouseEvent *event) override;
    void mouseUngrabEvent() override;
    void mouseMoveEvent(QMouseEvent *event) override;
    void hoverMoveEvent(QHoverEvent *event) override;
    void wheelEvent(QWheelEvent *event) override;
    void focusInEvent(QFocusEvent *event) override;
    void focusOutEvent(QFocusEvent *event) override;
    void geometryChange(const QRectF &newGeometry, const QRectF &oldGeometry) override;
    void itemChange(ItemChange change, const ItemChangeData &value) override;

private:
    // Take `session` as this view's own: owned, connected, sized to the view.
    void attach(TerminalSession *session);
    qreal devicePixelRatio() const;
    void updateSessionSize();
    void updateVisibilityResources();
    void updateInputMethodCursor();
    void showPointer();
    // A pointing hand over a link while Ctrl is held (Ctrl+click opens it).
    void updateLinkPointer(Qt::KeyboardModifiers modifiers);

    TerminalSession *m_session;
    QMetaObject::Connection m_screenConn;
    QMetaObject::Connection m_visibilityConn;
    bool m_hidePointerWhileTyping = true;
    bool m_pointerHidden = false;
    bool m_overLink = false;
    bool m_resourcesActive = true;
    bool m_hasBeenVisible = false;
    ulong m_lastPressTimestamp = 0;
    QTimer m_selectionScrollTimer;
    QPointF m_dragPosPx;
    QString m_preeditText;
    QRectF m_lastCursorRect;
};
