#include "widget.h"

#include <QGuiApplication>
#include <QTimer>

#include <algorithm>
#include <limits>

namespace {

/// A `QSpinBox` whose text can't be typed into, or only two buttons if there is no text
class Stepper : public Widget {
public:
    Stepper(NodeId id, WidgetHost *host)
        : Widget(id, host)
    {
        m_repeat.callOnTimeout(this, [this] {
            m_repeat.setInterval(EVERY);
            go(down(), true);
        });
    }

    Wanted wanted() const override
    {
        if (!hasText()) {
            const QStyleOptionToolButton option = button(UP, {});
            const int icon = option.iconSize.width();
            const QSize one = style()->sizeFromContents(QStyle::CT_ToolButton, &option, {icon, qMax(icon, option.fontMetrics.height())});
            return {{2 * one.width(), one.height()}, {}};
        }
        const QStyleOptionSpinBox option = box({});
        // As `QAbstractSpinBox::sizeHint`, with some space for texts that are longer than this one
        const int width = option.fontMetrics.horizontalAdvance(text("text") + QStringLiteral("00")) + 2 * MARGIN;
        const QSize inner(width, qMax(option.fontMetrics.height(), 14) + 2);
        return {style()->sizeFromContents(QStyle::CT_SpinBox, &option, inner), {}};
    }

    QAccessible::Role role() const override { return QAccessible::SpinBox; }
    QString spokenValue() const override { return text("text"); }
    QStringList actions() const override
    {
        return {QAccessibleActionInterface::increaseAction(), QAccessibleActionInterface::decreaseAction()};
    }
    void act(const QString &action) override
    {
        go(action == QAccessibleActionInterface::increaseAction() ? UP : DOWN, false);
    }
    bool hasValue() const override { return true; }
    double value() const override { return m_chosen.value_or(number("value").value_or(0)); }
    // Without a limit, there is none.
    double minimum() const override { return number("min").value_or(std::numeric_limits<double>::lowest()); }
    double maximum() const override { return number("max").value_or(std::numeric_limits<double>::max()); }
    double step() const override { return number("step").value_or(1); }
    void setValue(double value) override { change(value, false); }

protected:
    void changed() override { m_chosen.reset(); }

    int partAt(QPoint at) const override
    {
        for (const int part : {UP, DOWN})
            if (can(part) && rectOf(part).contains(at))
                return part;
        return -1;
    }

    void pressed(int part, QPointF) override
    {
        m_repeat.start(FIRST);
        go(part, true);
    }
    void released(int, QPointF, bool) override { m_repeat.stop(); }
    void cancelled() override { m_repeat.stop(); }

    void paint(QPainter &painter) override
    {
        if (!hasText()) {
            painter.setFont(font(BUTTON));
            for (const int part : {DOWN, UP}) {
                const QStyleOptionToolButton option = button(part, rectOf(part));
                style()->drawComplexControl(QStyle::CC_ToolButton, &option, &painter);
            }
            return;
        }
        const QStyleOptionSpinBox option = box(QRect(QPoint(), size()));
        painter.setFont(font(BOX));
        style()->drawComplexControl(QStyle::CC_SpinBox, &option, &painter);
        const QRect field = style()->subControlRect(QStyle::CC_SpinBox, &option, QStyle::SC_SpinBoxEditField);
        const int flags = int(QStyle::visualAlignment(option.direction, Qt::AlignLeft) | Qt::AlignVCenter) | Qt::TextSingleLine;
        style()->drawItemText(&painter, field.adjusted(MARGIN, 0, -MARGIN, 0), flags, option.palette, !isDisabled(),
                              text("text"), QPalette::Text);
    }

private:
    enum Part { UP, DOWN };
    static constexpr const char *BOX = "QSpinBox";
    static constexpr const char *BUTTON = "QToolButton";
    /// That of the text in a `QLineEdit`
    static constexpr int MARGIN = 2;
    static constexpr int FIRST = 400, EVERY = 60;

    bool hasText() const { return !text("text").isEmpty(); }
    bool can(int part) const { return !isDisabled() && (part == UP ? value() < maximum() : value() > minimum()); }

    QRect rectOf(int part) const
    {
        const QRect all(QPoint(), size());
        if (hasText()) {
            const QStyleOptionSpinBox option = box(all);
            return style()->subControlRect(QStyle::CC_SpinBox, &option, part == UP ? QStyle::SC_SpinBoxUp : QStyle::SC_SpinBoxDown);
        }
        const int half = all.width() / 2;
        const QRect rect = part == UP ? all.adjusted(half, 0, 0, 0) : all.adjusted(0, 0, half - all.width(), 0);
        return QStyle::visualRect(QGuiApplication::layoutDirection(), all, rect);
    }

    void go(int part, bool isPressed)
    {
        if (!can(part)) {
            m_repeat.stop();
            return;
        }
        change(value() + (part == UP ? step() : -step()), isPressed);
    }

    void change(double value, bool isPressed)
    {
        const double now = std::max(std::min(value, maximum()), minimum());
        if (now == this->value())
            return;
        m_chosen = now;
        update();
        // Steps of 0.1 add up to something like 0.30000000000000004.
        const QString rounded = written(QString::number(now, 'g', 12).toDouble());
        say(QStringLiteral("change"), {{QStringLiteral("value"), rounded}}, isPressed);
    }

    QStyleOptionSpinBox box(const QRect &rect) const
    {
        QStyleOptionSpinBox option;
        init(option, rect, BOX, hovered());
        option.buttonSymbols = QAbstractSpinBox::UpDownArrows;
        option.frame = true;
        option.subControls = QStyle::SC_SpinBoxFrame | QStyle::SC_SpinBoxEditField | QStyle::SC_SpinBoxUp | QStyle::SC_SpinBoxDown;
        option.stepEnabled = (can(UP) ? QAbstractSpinBox::StepUpEnabled : QAbstractSpinBox::StepNone)
            | (can(DOWN) ? QAbstractSpinBox::StepDownEnabled : QAbstractSpinBox::StepNone);
        const int active = isDown() ? down() : hovered();
        if (active >= 0)
            option.activeSubControls = active == UP ? QStyle::SC_SpinBoxUp : QStyle::SC_SpinBoxDown;
        return option;
    }

    QStyleOptionToolButton button(int part, const QRect &rect) const
    {
        QStyleOptionToolButton option;
        init(option, rect, BUTTON, part);
        option.font = font(BUTTON);
        const int size = style()->pixelMetric(QStyle::PM_SmallIconSize, &option);
        option.iconSize = {size, size};
        option.icon = iconOf(part == UP ? QStringLiteral("fd:list-add") : QStringLiteral("fd:list-remove"));
        option.text = part == UP ? QStringLiteral("+") : QStringLiteral("−");
        option.toolButtonStyle = option.icon.isNull() ? Qt::ToolButtonTextOnly : Qt::ToolButtonIconOnly;
        option.subControls = QStyle::SC_ToolButton;
        if (option.state & QStyle::State_Sunken)
            option.activeSubControls = QStyle::SC_ToolButton;
        else
            option.state |= QStyle::State_Raised;
        if (!can(part)) {
            option.state &= ~(QStyle::State_Enabled | QStyle::State_MouseOver);
            option.palette.setCurrentColorGroup(QPalette::Disabled);
        }
        return option;
    }

    QTimer m_repeat;
    /// The value after the last step, until the daemon says what counts
    std::optional<double> m_chosen;
};

} // namespace

std::unique_ptr<Widget> makeStepper(NodeId id, WidgetHost *host)
{
    return std::make_unique<Stepper>(id, host);
}
