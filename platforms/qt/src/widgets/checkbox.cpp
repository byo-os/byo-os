#include "widget.h"

namespace {

constexpr const char *LIKE = "QCheckBox";

class Checkbox : public Widget {
public:
    using Widget::Widget;

    Wanted wanted() const override
    {
        QStyleOptionButton option = look({});
        const QSize label = style()->itemTextRect(option.fontMetrics, QRect(), Qt::TextShowMnemonic, false, option.text).size();
        return {style()->sizeFromContents(QStyle::CT_CheckBox, &option, label), {}};
    }

    QAccessible::Role role() const override { return QAccessible::CheckBox; }

    QAccessible::State state() const override
    {
        QAccessible::State state = Widget::state();
        state.checkable = true;
        state.checked = isOn();
        state.checkStateMixed = isMixed();
        return state;
    }

    QStringList actions() const override { return {QAccessibleActionInterface::toggleAction()}; }
    void act(const QString &) override { turn(false); }

protected:
    void changed() override { m_chosen.reset(); }

    void paint(QPainter &painter) override
    {
        const QStyleOptionButton option = look(QRect(QPoint(), size()));
        painter.setFont(font(LIKE));
        style()->drawControl(QStyle::CE_CheckBox, &option, &painter);
    }

    int partAt(QPoint at) const override
    {
        const QStyleOptionButton option = look(QRect(QPoint(), size()));
        return style()->subElementRect(QStyle::SE_CheckBoxClickRect, &option).contains(at) ? 0 : -1;
    }

    void released(int, QPointF, bool isInside) override
    {
        if (isInside)
            turn(true);
    }

private:
    bool isOn() const { return m_chosen.value_or(is("checked") && !is("mixed")); }
    bool isMixed() const { return !m_chosen && is("mixed"); }

    void turn(bool isPressed)
    {
        const bool isNow = isMixed() || !isOn();
        m_chosen = isNow;
        update();
        say(QStringLiteral("change"), {{QStringLiteral("checked"), isNow ? QStringLiteral("true") : QStringLiteral("false")}}, isPressed);
    }

    QStyleOptionButton look(const QRect &rect) const
    {
        QStyleOptionButton option;
        init(option, rect, LIKE);
        option.text = plain(text("label"));
        option.state |= isMixed() ? QStyle::State_NoChange : isOn() ? QStyle::State_On : QStyle::State_Off;
        return option;
    }

    /// What someone has just chosen, until the daemon says what counts
    std::optional<bool> m_chosen;
};

} // namespace

std::unique_ptr<Widget> makeCheckbox(NodeId id, WidgetHost *host)
{
    return std::make_unique<Checkbox>(id, host);
}
