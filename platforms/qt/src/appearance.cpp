#include "appearance.h"

#include "widgets/widget.h"

#include <QApplication>
#include <QFontDatabase>
#include <QFontInfo>
#include <QIcon>
#include <QPalette>
#include <QStyle>
#include <QStyleHints>
#include <QStyleOption>

#include <algorithm>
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

/// How much of the second color is in the first one
QColor mixed(const QColor &back, const QColor &text, qreal part)
{
    const auto mix = [part](int a, int b) { return qRound(a * (1 - part) + b * part); };
    return QColor(mix(back.red(), text.red()), mix(back.green(), text.green()), mix(back.blue(), text.blue()));
}

/// How high a `QLineEdit` is, as its `sizeHint` says it
int fieldHeight()
{
    const QStyle *style = QApplication::style();
    QStyleOptionFrame option;
    option.fontMetrics = QFontMetrics(QApplication::font("QLineEdit"));
    option.lineWidth = style->pixelMetric(QStyle::PM_DefaultFrameWidth, &option);
    const int text = qMax(option.fontMetrics.height(), 14) + 2;
    return style->sizeFromContents(QStyle::CT_LineEdit, &option, QSize(100, text)).height();
}

/// How much space the style wants for fields and toolbars, within what themes can say
void addSizes(QJsonObject &all)
{
    const auto put = [&all](const char *name, int size, int least, int most) {
        all.insert(QLatin1String(name), QString::number(std::clamp(size, least, most)));
    };
    // Buttons and so on say by themselves how large they are. This is for fields, and for what we draw next to them.
    const int field = fieldHeight();
    put("control-size", field, 18, 44);
    put("tool-field-size", field, 18, 44);
    const QSize tool = toolSize();
    const int around = toolbarMargin();
    // All of them are like that, whatever an app has in them.
    for (const char *name : {"toolbar-size", "toolbar-md-size", "toolbar-sm-size"})
        put(name, tool.height() + 2 * around, 28, 72);
    put("toolbar-padding", around, 0, 24);
    put("tool-size", tool.height(), 18, 44);
    put("tool-wide-size", tool.width(), 20, 56);
    put("scroll-bar-padding", QApplication::style()->pixelMetric(QStyle::PM_ScrollBarExtent), 8, 32);
    put("tool-padding", QApplication::style()->pixelMetric(QStyle::PM_ToolBarItemSpacing), 0, 16);
}

/// What we draw ourselves looks like the widgets with these.
QJsonObject colorsOf(const QPalette &palette)
{
    const auto of = [&palette](QPalette::ColorRole role) { return palette.color(QPalette::Active, role); };
    const QColor window = of(QPalette::Window), text = of(QPalette::WindowText), button = of(QPalette::Button);
    QJsonObject all;
    const auto put = [&all](const char *name, const QColor &color) { all.insert(QLatin1String(name), color.name()); };
    put("surface", window);
    put("titlebar", window);
    put("titlebar-inactive", window);
    put("raised", mixed(window, of(QPalette::Base), 0.5));
    put("field", of(QPalette::Base));
    put("on-field", of(QPalette::Text));
    put("control", button);
    put("control-hover", mixed(button, text, 0.04));
    put("control-pressed", mixed(button, text, 0.15));
    put("hover", mixed(window, text, 0.06));
    put("fg", text);
    put("fg-muted", mixed(window, text, 0.7));
    put("fg-faint", mixed(window, text, 0.5));
    put("line", mixed(window, text, 0.2));
    put("line-faint", mixed(window, text, 0.1));
    put("line-strong", mixed(window, text, 0.35));
    put("tooltip", of(QPalette::ToolTipBase));
    put("on-tooltip", of(QPalette::ToolTipText));

    if (const QString icons = QIcon::themeName(); !icons.isEmpty() && icons != QLatin1String("hicolor"))
        all.insert(QLatin1String("icon-theme"), icons);
    const QFontInfo font(QApplication::font());
    all.insert(QLatin1String("font"), font.family());
    all.insert(QLatin1String("font-size"), QString::number(font.pixelSize()));
    const QFontInfo fixed(QFontDatabase::systemFont(QFontDatabase::FixedFont));
    all.insert(QLatin1String("monospace-font"), fixed.family());
    addSizes(all);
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
    return {isDarkNow(), accent.name(), colorsOf(palette)};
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
