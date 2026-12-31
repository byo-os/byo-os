#include "widget.h"

namespace {

constexpr const char *LIKE = "QPushButton";

class Button : public Widget {
public:
    using Widget::Widget;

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
    void paint(QPainter &painter) override
    {
        const QStyleOptionButton option = look(QRect(QPoint(), size()));
        painter.setFont(font(LIKE));
        style()->drawControl(QStyle::CE_PushButton, &option, &painter);
    }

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

private:
    QStyleOptionButton look(const QRect &rect) const
    {
        QStyleOptionButton option;
        init(option, rect, LIKE);
        option.icon = iconOf(text("icon"));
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
        if (is("pressed"))
            option.state |= QStyle::State_Sunken;
        if (is("focused"))
            option.state |= QStyle::State_HasFocus | QStyle::State_KeyboardFocusChange;
        if (!(option.state & QStyle::State_Sunken) && !(option.features & QStyleOptionButton::Flat))
            option.state |= QStyle::State_Raised;
        return option;
    }
};

} // namespace

std::unique_ptr<Widget> makeButton(NodeId id, WidgetHost *host)
{
    return std::make_unique<Button>(id, host);
}
