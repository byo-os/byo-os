#include "widget.h"

#include <algorithm>

namespace {

constexpr const char *LIKE = "QProgressBar";
constexpr int STEPS = 1000;

class ProgressBar : public Widget {
public:
    using Widget::Widget;

    Wanted wanted() const override
    {
        QStyleOptionProgressBar option = look({});
        // As `QProgressBar::sizeHint`
        const int chunk = style()->pixelMetric(QStyle::PM_ProgressBarChunkWidth, &option);
        const QSize inner(qMax(9, chunk) * 7 + option.fontMetrics.horizontalAdvance(QLatin1Char('0')) * 4,
                          option.fontMetrics.height() + 8);
        QSize size = style()->sizeFromContents(QStyle::CT_ProgressBar, &option, inner);
        size.rheight() += heightAbove(text("label"), text("detail"));
        return {size, qMin(size.width(), 24)};
    }

    QAccessible::Role role() const override { return QAccessible::ProgressBar; }
    QAccessible::State state() const override
    {
        QAccessible::State state = Widget::state();
        state.focusable = false;
        state.readOnly = true;
        state.busy = !hasValue();
        return state;
    }
    QString spokenValue() const override
    {
        QStringList all{text("state-label"), text("detail")};
        all.removeAll(QString());
        return all.join(QLatin1String(", "));
    }
    bool hasValue() const override { return number("value").has_value(); }
    double value() const override { return std::clamp(number("value").value_or(0), 0.0, 1.0); }
    double maximum() const override { return 1; }

protected:
    int partAt(QPoint) const override { return -1; }
    void released(int, QPointF, bool) override {}

    void paint(QPainter &painter) override
    {
        paintAbove(painter, text("label"), text("detail"));
        const QRect rect = QRect(QPoint(), size()).adjusted(0, heightAbove(text("label"), text("detail")), 0, 0);
        const QStyleOptionProgressBar option = look(rect);
        style()->drawControl(QStyle::CE_ProgressBar, &option, &painter);
    }

private:
    QStyleOptionProgressBar look(const QRect &rect) const
    {
        QStyleOptionProgressBar option;
        init(option, rect, LIKE);
        option.state |= QStyle::State_Horizontal;
        option.minimum = 0;
        // Without an end, styles move something in it. That stops while it is paused.
        const QString state = text("state");
        const bool isStopped = state == QLatin1String("paused") || state == QLatin1String("error");
        option.maximum = hasValue() || isStopped ? STEPS : 0;
        option.progress = qRound(value() * STEPS);
        option.textVisible = false;
        if (state == QLatin1String("paused")) {
            option.state &= ~QStyle::State_Enabled;
            option.palette.setCurrentColorGroup(QPalette::Disabled);
        } else if (state == QLatin1String("error")) {
            // The red of KDE for what has failed, as styles fill it with the color of what is selected.
            option.palette.setColor(QPalette::Highlight, QColor(0xda, 0x44, 0x53));
        }
        return option;
    }
};

} // namespace

std::unique_ptr<Widget> makeProgressBar(NodeId id, WidgetHost *host)
{
    return std::make_unique<ProgressBar>(id, host);
}
