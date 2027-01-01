// Buttons: ordinary ones, and those in toolbars
#include "widget.h"

#include <QApplication>
#include <QFontMetrics>
#include <QWidget>

namespace {

/// What one can press
class Pressable : public Widget {
public:
    using Widget::Widget;

    QAccessible::Role role() const override { return QAccessible::Button; }

    QAccessible::State state() const override
    {
        QAccessible::State state = Widget::state();
        state.defaultButton = is("default");
        state.hasPopup = is("opens-menu");
        return state;
    }

    QStringList actions() const override { return {QAccessibleActionInterface::pressAction()}; }
    void act(const QString &) override { say(QStringLiteral("press"), {}, false); }

protected:
    void pressed(int, QPointF) override
    {
        if (is("opens-menu"))
            say(QStringLiteral("press"), {}, true);
    }

    void released(int, QPointF, bool isInside) override
    {
        if (isInside && !is("opens-menu"))
            say(QStringLiteral("press"), {}, true);
    }

    /// Fill in what the daemon says about how it looks now.
    void initPressable(QStyleOption &option, const QRect &rect, const char *like) const
    {
        init(option, rect, like);
        if (is("pressed"))
            option.state |= QStyle::State_Sunken;
        if (is("focused"))
            option.state |= QStyle::State_HasFocus | QStyle::State_KeyboardFocusChange;
    }
};

class Button : public Pressable {
public:
    using Pressable::Pressable;

    Wanted wanted() const override
    {
        QStyleOptionButton option = look({});
        // As `QPushButton::sizeHint`
        QSize inner = option.fontMetrics.size(Qt::TextShowMnemonic, option.text.isEmpty() ? QStringLiteral("X") : option.text);
        if (!option.icon.isNull()) {
            const int beside = option.text.isEmpty() ? 0 : inner.width();
            inner = {beside + option.iconSize.width() + 4, qMax(inner.height(), option.iconSize.height())};
        }
        option.rect.setSize(inner);
        return {style()->sizeFromContents(QStyle::CT_PushButton, &option, inner), {}};
    }

protected:
    int iconNeeded() const override { return text("label").isEmpty() ? look({}).iconSize.width() : 0; }

    void paint(QPainter &painter) override
    {
        const QStyleOptionButton option = look(QRect(QPoint(), size()));
        painter.setFont(font(LIKE));
        style()->drawControl(QStyle::CE_PushButton, &option, &painter);
    }

private:
    static constexpr const char *LIKE = "QPushButton";

    QStyleOptionButton look(const QRect &rect) const
    {
        QStyleOptionButton option;
        initPressable(option, rect, LIKE);
        option.icon = icon();
        // Without the icon, one has to see something else.
        option.text = plain(option.icon.isNull() && !text("icon").isEmpty() && text("label").isEmpty() ? spoken() : text("label"));
        const int size = style()->pixelMetric(QStyle::PM_ButtonIconSize, &option);
        option.iconSize = {size, size};
        const QString variant = text("variant");
        // Styles have one that stands out: the one that Return presses.
        if (is("default") || variant == QLatin1String("primary"))
            option.features |= QStyleOptionButton::DefaultButton;
        if (variant == QLatin1String("plain"))
            option.features |= QStyleOptionButton::Flat;
        if (!(option.state & QStyle::State_Sunken) && !(option.features & QStyleOptionButton::Flat))
            option.state |= QStyle::State_Raised;
        return option;
    }
};

constexpr const char *LIKE_TOOL = "QToolButton";

/// As `QToolButton::sizeHint`
QSize sizeOf(QStyleOptionToolButton option)
{
    const bool hasIcon = option.toolButtonStyle != Qt::ToolButtonTextOnly;
    QSize inner = hasIcon ? option.iconSize : QSize(0, 0);
    if (option.toolButtonStyle != Qt::ToolButtonIconOnly) {
        QSize label = option.fontMetrics.size(Qt::TextShowMnemonic, option.text);
        label.rwidth() += option.fontMetrics.horizontalAdvance(QLatin1Char(' ')) * 2;
        if (option.toolButtonStyle == Qt::ToolButtonTextUnderIcon)
            inner = {qMax(inner.width(), label.width()), inner.height() + 4 + label.height()};
        else if (option.toolButtonStyle == Qt::ToolButtonTextBesideIcon)
            inner = {inner.width() + 4 + label.width(), qMax(inner.height(), label.height())};
        else
            inner = label;
    }
    option.rect.setSize(inner);
    return QApplication::style()->sizeFromContents(QStyle::CT_ToolButton, &option, inner);
}

QSize toolIconSize(const QStyleOption &option)
{
    const int size = QApplication::style()->pixelMetric(QStyle::PM_ToolBarIconSize, &option);
    return {size, size};
}

class ToolButton : public Pressable {
public:
    using Pressable::Pressable;

    Wanted wanted() const override
    {
        const QStyleOptionToolButton option = look({}, WIDEST);
        const int least = sizeOf(look({}, 0)).width();
        const QSize wanted = sizeOf(option);
        return {wanted, least < wanted.width() ? std::optional<int>(least) : std::nullopt};
    }

    QAccessible::State state() const override
    {
        QAccessible::State state = Pressable::state();
        state.checkable = state.checked = is("selected");
        return state;
    }

    QString tooltip() const override
    {
        const QString own = Pressable::tooltip();
        // Nobody can read what it is otherwise.
        const bool isOnlyIcon = look({}, size().width()).toolButtonStyle == Qt::ToolButtonIconOnly;
        return own.isEmpty() && isOnlyIcon ? spoken() : own;
    }

protected:
    int iconNeeded() const override { return look({}, 0).iconSize.width(); }

    void paint(QPainter &painter) override
    {
        const QStyleOptionToolButton option = look(QRect(QPoint(), size()), size().width());
        painter.setFont(option.font);
        style()->drawComplexControl(QStyle::CC_ToolButton, &option, &painter);
    }

private:
    static constexpr int WIDEST = QWIDGETSIZE_MAX;

    /// `width`: how much space there is, as its label can be left out
    QStyleOptionToolButton look(const QRect &rect, int width) const
    {
        QStyleOptionToolButton option;
        initPressable(option, rect, LIKE_TOOL);
        option.font = font(LIKE_TOOL);
        option.icon = icon();
        option.iconSize = toolIconSize(option);
        option.text = plain(text("label").isEmpty() ? spoken() : text("label"));
        option.subControls = QStyle::SC_ToolButton;
        // Whether there is an arrow for it is up to the style.
        if (is("opens-menu"))
            option.features |= QStyleOptionToolButton::HasMenu;
        if (is("selected"))
            option.state |= QStyle::State_On;
        // What is behind a picture can have any color, so there it always has its edges.
        if (!is("solid"))
            option.state |= QStyle::State_AutoRaise;
        if (option.state & QStyle::State_Sunken)
            option.activeSubControls = QStyle::SC_ToolButton;
        if (!(option.state & (QStyle::State_On | QStyle::State_Sunken)))
            option.state |= QStyle::State_Raised;
        option.toolButtonStyle = styleFor(option, width);
        return option;
    }

    Qt::ToolButtonStyle styleFor(QStyleOptionToolButton option, int width) const
    {
        if (option.icon.isNull())
            return option.text.isEmpty() ? Qt::ToolButtonIconOnly : Qt::ToolButtonTextOnly;
        if (option.text.isEmpty())
            return Qt::ToolButtonIconOnly;
        if (is("caption"))
            return Qt::ToolButtonTextUnderIcon;
        // Those that belong together, go back and forward or show what is left are understood without words.
        if (!text("spot").isEmpty() || is("navigation") || is("overflow"))
            return Qt::ToolButtonIconOnly;
        // Names below icons are `caption`, as the whole toolbar needs the height for them.
        const auto chosen = Qt::ToolButtonStyle(style()->styleHint(QStyle::SH_ToolButtonStyle, &option));
        if (chosen != Qt::ToolButtonTextBesideIcon && chosen != Qt::ToolButtonTextOnly)
            return Qt::ToolButtonIconOnly;
        option.toolButtonStyle = chosen;
        return sizeOf(option).width() <= width ? chosen : Qt::ToolButtonIconOnly;
    }
};

} // namespace

QSize toolSize()
{
    QStyleOptionToolButton option;
    option.font = QApplication::font(LIKE_TOOL);
    option.fontMetrics = QFontMetrics(option.font);
    option.iconSize = toolIconSize(option);
    option.subControls = QStyle::SC_ToolButton;
    option.state = QStyle::State_Enabled | QStyle::State_AutoRaise | QStyle::State_Raised;
    option.toolButtonStyle = Qt::ToolButtonIconOnly;
    const QSize icon = sizeOf(option);
    // One with a label can be higher, if the font is large.
    option.text = QStringLiteral("X");
    option.toolButtonStyle = Qt::ToolButtonTextOnly;
    return {icon.width(), qMax(icon.height(), sizeOf(option).height())};
}

std::unique_ptr<Widget> makeButton(NodeId id, WidgetHost *host)
{
    return std::make_unique<Button>(id, host);
}

std::unique_ptr<Widget> makeToolButton(NodeId id, WidgetHost *host)
{
    return std::make_unique<ToolButton>(id, host);
}
