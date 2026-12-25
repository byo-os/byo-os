// The platform theme: fonts, colors, icons and which style to use. All else, such as menu bars on
// D-Bus and tray icons, is as for any Unix.

#include "look.h"

#include <QApplication>
#include <QEvent>
#include <QStyle>
#include <QWidget>
#include <private/qgenericunixthemes_p.h>
#if QT_VERSION >= QT_VERSION_CHECK(6, 0, 0)
#include <QStyleHints>
#endif
#include <qpa/qplatformthemeplugin.h>
#include <qpa/qwindowsysteminterface.h>

class Theme : public QObject, public QGenericUnixTheme {
    Q_OBJECT

public:
    Theme()
    {
        load();
        connect(&m_look, &Look::changed, this, [this] {
            load();
            QIcon::setThemeName(m_look.text("icon-theme", QStringLiteral("Nudge")));
#if QT_VERSION >= QT_VERSION_CHECK(6, 5, 0)
            QWindowSystemInterface::handleThemeChange();
#else
            QWindowSystemInterface::handleThemeChange(nullptr);
#endif
            if (auto *app = qobject_cast<QApplication *>(QCoreApplication::instance())) {
                app->setPalette(m_palette);
                const auto widgets = app->allWidgets();
                for (QWidget *widget : widgets)
                    widget->update();
            }
        });
    }

    QVariant themeHint(ThemeHint hint) const override
    {
        switch (hint) {
        case StyleNames:
            return QStringList{QStringLiteral("byo"), QStringLiteral("Fusion")};
        case SystemIconThemeName:
            return m_look.text("icon-theme", QStringLiteral("Nudge"));
        case SystemIconFallbackThemeName:
            return QStringLiteral("breeze");
        case DialogButtonBoxLayout:
            // Cancel on the left of what does something
            return 3;
        case ToolButtonStyle:
            return int(Qt::ToolButtonIconOnly);
        case ShowShortcutsInContextMenus:
            return true;
        default:
            return QGenericUnixTheme::themeHint(hint);
        }
    }

    const QPalette *palette(Palette type) const override
    {
        return type == SystemPalette ? &m_palette : nullptr;
    }

    const QFont *font(Font type) const override
    {
        switch (type) {
        case FixedFont:
            return &m_fixed;
        case SmallFont:
        case MiniFont:
            return &m_small;
        default:
            return &m_font;
        }
    }

#if QT_VERSION >= QT_VERSION_CHECK(6, 5, 0)
    Qt::ColorScheme colorScheme() const override
    {
        return m_look.isDark() ? Qt::ColorScheme::Dark : Qt::ColorScheme::Light;
    }
#elif QT_VERSION >= QT_VERSION_CHECK(6, 0, 0)
    Appearance appearance() const override
    {
        return m_look.isDark() ? Appearance::Dark : Appearance::Light;
    }
#endif

private:
    void load()
    {
        m_palette = m_look.palette();
        double size = m_look.text("point-size", QStringLiteral("10.5")).toDouble();
        // On X11, points are larger already.
        if (QGuiApplication::platformName() != QLatin1String("xcb"))
            size *= m_look.text("text-scale", QStringLiteral("1")).toDouble();
        m_font = QFont(m_look.text("font", QStringLiteral("Inter")));
        m_font.setPointSizeF(size);
        m_small = m_font;
        m_small.setPointSizeF(size - 1.5);
        m_fixed = QFont(m_look.text("monospace-font", QStringLiteral("Geist Mono")));
        m_fixed.setPointSizeF(size);
        m_fixed.setStyleHint(QFont::TypeWriter);
    }

    Look m_look;
    QPalette m_palette;
    // A font without a name would be that of the app, which would ask this theme too early.
    QFont m_font{QStringLiteral("Inter")}, m_small{m_font}, m_fixed{m_font};
};

class ThemePlugin : public QPlatformThemePlugin {
    Q_OBJECT
    Q_PLUGIN_METADATA(IID QPlatformThemeFactoryInterface_iid FILE "theme.json")

public:
    QPlatformTheme *create(const QString &key, const QStringList &) override
    {
        return key.compare(QLatin1String("byo"), Qt::CaseInsensitive) == 0 ? new Theme : nullptr;
    }
};

#include "theme.moc"
