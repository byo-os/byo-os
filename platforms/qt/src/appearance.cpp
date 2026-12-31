#include "appearance.h"

#include <QApplication>
#include <QIcon>
#include <QPalette>
#include <QStyleHints>

#include <optional>

namespace {

bool isDarkNow()
{
    const QPalette now = QApplication::palette();
    return now.color(QPalette::Window).lightness() < now.color(QPalette::WindowText).lightness();
}

/// The colors of Breeze, with the accent that people have chosen
[[maybe_unused]] QPalette paletteOf(bool isDark, const QPalette &own)
{
    const QColor window = isDark ? QColor(0x2a, 0x2e, 0x32) : QColor(0xef, 0xf0, 0xf1);
    const QColor button = isDark ? QColor(0x31, 0x36, 0x3b) : QColor(0xfc, 0xfc, 0xfc);
    const QColor base = isDark ? QColor(0x1b, 0x1e, 0x20) : QColor(0xff, 0xff, 0xff);
    const QColor text = isDark ? QColor(0xfc, 0xfc, 0xfc) : QColor(0x23, 0x26, 0x29);
    const QColor pale = isDark ? QColor(0xa1, 0xa9, 0xb1) : QColor(0x70, 0x7d, 0x8a);

    // This one also has the colors of edges, which it makes from both.
    QPalette all(button, window);
    all.setColor(QPalette::Base, base);
    all.setColor(QPalette::AlternateBase, isDark ? QColor(0x23, 0x26, 0x29) : QColor(0xf7, 0xf7, 0xf7));
    all.setColor(QPalette::ToolTipBase, button);
    for (const auto role : {QPalette::WindowText, QPalette::Text, QPalette::ButtonText, QPalette::ToolTipText}) {
        all.setColor(role, text);
        all.setColor(QPalette::Disabled, role, pale);
    }
    all.setColor(QPalette::PlaceholderText, pale);
    for (const auto role : {QPalette::Highlight, QPalette::HighlightedText, QPalette::Link, QPalette::LinkVisited})
        all.setColor(role, own.color(QPalette::Active, role));
    all.setColor(QPalette::Disabled, QPalette::Highlight, pale);
    return all;
}

Surroundings now()
{
    const QPalette palette = QApplication::palette();
#if QT_VERSION >= QT_VERSION_CHECK(6, 6, 0)
    const QColor accent = palette.color(QPalette::Accent);
#else
    const QColor accent = palette.color(QPalette::Active, QPalette::Highlight);
#endif
    return {isDarkNow(), accent.name()};
}

/// What the desktop said last, while the app is something else
std::optional<Surroundings> known;

} // namespace

Surroundings surroundings()
{
    return known.value_or(now());
}

void setDark(bool isDark)
{
#if QT_VERSION >= QT_VERSION_CHECK(6, 8, 0)
    const Surroundings around = surroundings();
    if (around.isDark == isDark) {
        // Without a wish of ours, Qt follows the desktop, and says when it changes.
        QGuiApplication::styleHints()->unsetColorScheme();
        known.reset();
    } else {
        known = around;
        QGuiApplication::styleHints()->setColorScheme(isDark ? Qt::ColorScheme::Dark : Qt::ColorScheme::Light);
    }
#else
    // That of the platform comes back with an empty one. If it fits, it stays, as people have chosen it.
    QApplication::setPalette(QPalette());
    known.reset();
    if (const Surroundings around = now(); around.isDark != isDark) {
        known = around;
        QApplication::setPalette(paletteOf(isDark, QApplication::palette()));
    }
#endif
    // Symbols of Breeze have a color of their own, unless KDE changes it.
    const QString icons = QIcon::themeName();
    if (icons == QLatin1String("breeze") || icons == QLatin1String("breeze-dark"))
        QIcon::setThemeName(isDark ? QStringLiteral("breeze-dark") : QStringLiteral("breeze"));
}
