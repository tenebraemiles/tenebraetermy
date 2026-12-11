// Key sequence helpers for the Rust side (shortcut matching and the shortcut editor).
#pragma once

#include <QtCore/QString>
#include <QtGui/QFont>
#include <QtGui/QFontMetricsF>
#include <QtGui/QGuiApplication>
#include <QtGui/QKeySequence>
#include <QtGui/QScreen>

#include "rust/cxx.h"

// A key press as Qt "portable text", e.g. "Ctrl+Shift+T". This is the format shortcuts are stored
// and matched in; TerminalView produces the same text for real key presses.
inline QString keySequenceText(int key, quint32 modifiers)
{
    const Qt::KeyboardModifiers mods =
        Qt::KeyboardModifiers::fromInt(int(modifiers))
        & ~(Qt::KeypadModifier | Qt::GroupSwitchModifier);
    const QKeyCombination combination(mods, Qt::Key(key));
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

// Qt's own metrics for a font at a pixel size: [advance of "M", ascent, descent, leading].
// The terminal lays out its cells with these, so its text has exactly the size and spacing of the
// same font in Qt/KDE applications (and in the settings preview).
inline bool qtFontMetrics(const QString &family, double pixelSize, rust::Slice<double> out)
{
    if (out.size() < 4 || pixelSize < 1)
        return false;
    QFont font(family);
    // Preserve fractional pixel sizes (e.g. 1.25x DPR) so Qt metrics match cosmic-text rasterization.
    if (QScreen *screen = QGuiApplication::primaryScreen(); screen && screen->logicalDotsPerInchY() > 0)
        font.setPointSizeF(pixelSize * 72.0 / screen->logicalDotsPerInchY());
    else
        font.setPixelSize(qMax(1, qRound(pixelSize)));
    const QFontMetricsF metrics(font);
    out[0] = metrics.horizontalAdvance(QLatin1Char('M'));
    out[1] = metrics.ascent();
    out[2] = metrics.descent();
    out[3] = metrics.leading();
    return out[0] > 0;
}
