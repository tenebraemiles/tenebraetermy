// Key sequence helpers for the Rust side (shortcut matching and the shortcut editor).
#pragma once

#include <QtCore/QString>
#include <QtGui/QKeySequence>

// A key press as Qt "portable text", e.g. "Ctrl+Shift+T". This is the format shortcuts are stored
// and matched in; TerminalView produces the same text for real key presses.
inline QString keySequenceText(int key, quint32 modifiers)
{
    const QKeyCombination combination(Qt::KeyboardModifiers::fromInt(int(modifiers)), Qt::Key(key));
    return QKeySequence(combination).toString(QKeySequence::PortableText);
}

// Human-readable, translated form of a stored shortcut, for display.
inline QString keySequenceDisplay(const QString &portable)
{
    QString text = QKeySequence::fromString(portable, QKeySequence::PortableText)
                       .toString(QKeySequence::NativeText);
    // Qt reports Shift+Tab as "Backtab"; people know it as Shift+Tab.
    text.replace(QStringLiteral("Backtab"), QStringLiteral("Tab"));
    return text;
}
