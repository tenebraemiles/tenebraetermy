// TerminalView: a GPU-rendered terminal as a Qt Quick item.
//
// Rendering goes through Qt's RHI (Vulkan / OpenGL / Metal / D3D, whichever Qt Quick uses).
// Terminal state, fonts and geometry come from the Rust `TerminalSession`.
#pragma once

#include <QtQml/qqmlregistration.h>
#include <QtQuick/QQuickRhiItem>

#include "tenebraetermy/src/session.cxxqt.h"

class TerminalView : public QQuickRhiItem
{
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(TerminalSession *session READ session CONSTANT)
    // Hide the mouse pointer while typing; it comes back when the mouse moves.
    Q_PROPERTY(bool hidePointerWhileTyping MEMBER m_hidePointerWhileTyping NOTIFY hidePointerWhileTypingChanged)

public:
    explicit TerminalView(QQuickItem *parent = nullptr);

    TerminalSession *session() const { return m_session; }

Q_SIGNALS:
    void hidePointerWhileTypingChanged();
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
    void mouseMoveEvent(QMouseEvent *event) override;
    void hoverMoveEvent(QHoverEvent *event) override;
    void wheelEvent(QWheelEvent *event) override;
    void focusInEvent(QFocusEvent *event) override;
    void focusOutEvent(QFocusEvent *event) override;
    void geometryChange(const QRectF &newGeometry, const QRectF &oldGeometry) override;
    void itemChange(ItemChange change, const ItemChangeData &value) override;

private:
    qreal devicePixelRatio() const;
    void updateSessionSize();
    void showPointer();
    // A pointing hand over a link while Ctrl is held (Ctrl+click opens it).
    void updateLinkPointer(Qt::KeyboardModifiers modifiers);

    TerminalSession *m_session;
    bool m_hidePointerWhileTyping = true;
    bool m_pointerHidden = false;
    bool m_overLink = false;
    ulong m_lastPressTimestamp = 0;
};
