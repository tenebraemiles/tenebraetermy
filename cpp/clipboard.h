// Clipboard access for the Rust side (QClipboard must be used from the GUI thread).
#pragma once

#include <QtCore/QString>
#include <QtGui/QClipboard>
#include <QtGui/QGuiApplication>

inline void setClipboardText(const QString &text, bool selection)
{
    QClipboard *clipboard = QGuiApplication::clipboard();
    if (selection && !clipboard->supportsSelection())
        return;
    clipboard->setText(text, selection ? QClipboard::Selection : QClipboard::Clipboard);
}

inline QString clipboardText(bool selection)
{
    QClipboard *clipboard = QGuiApplication::clipboard();
    if (selection && !clipboard->supportsSelection())
        return {};
    return clipboard->text(selection ? QClipboard::Selection : QClipboard::Clipboard);
}
