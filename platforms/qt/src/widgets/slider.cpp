#include "widget.h"

#include <algorithm>
#include <cmath>

namespace {

constexpr const char *LIKE = "QSlider";
/// Styles only know whole numbers, so there are about this many steps between both ends.
constexpr int STEPS = 10000;

class Slider : public Widget {
public:
    using Widget::Widget;

    Wanted wanted() const override
    {
        const QStyleOptionSlider option = look({});
        // As `QSlider::sizeHint`
        const int thickness = style()->pixelMetric(QStyle::PM_SliderThickness, &option) + (hasTicks() ? TICKS : 0);
        QSize size = style()->sizeFromContents(QStyle::CT_Slider, &option, {84, thickness});
        const int least = 2 * style()->pixelMetric(QStyle::PM_SliderLength, &option);
        size.rheight() += heightAbove(text("label"), text("text"));
        return {size, qMin(least, size.width())};
    }

    bool isDragged() const override { return true; }

    QAccessible::Role role() const override { return QAccessible::Slider; }
    QString spokenValue() const override { return text("text"); }
    QStringList actions() const override
    {
        return {QAccessibleActionInterface::increaseAction(), QAccessibleActionInterface::decreaseAction()};
    }
    void act(const QString &action) override
    {
        setValue(value() + (action == QAccessibleActionInterface::increaseAction() ? step() : -step()));
    }
    bool hasValue() const override { return true; }
    double value() const override { return std::clamp(m_chosen.value_or(number("value").value_or(minimum())), minimum(), maximum()); }
    double minimum() const override { return number("min").value_or(0); }
    double maximum() const override { return std::max(number("max").value_or(100), minimum()); }
    double step() const override
    {
        const double own = number("step").value_or(0);
        return own > 0 ? own : (maximum() - minimum()) / 20;
    }
    void setValue(double value) override
    {
        m_chosen = std::clamp(value, minimum(), maximum());
        update();
        say(QStringLiteral("change"), props(), false);
    }

protected:
    void changed() override
    {
        // While someone drags it, it is where the pointer is.
        if (!isDown())
            m_chosen.reset();
    }

    int partAt(QPoint at) const override { return track().contains(at) ? 0 : -1; }

    void pressed(int, QPointF at) override
    {
        const QStyleOptionSlider option = look(track());
        const QRect handle = style()->subControlRect(QStyle::CC_Slider, &option, QStyle::SC_SliderHandle);
        // The handle stays below the pointer as it was taken. Anywhere else, it jumps there.
        m_offset = handle.contains(at.toPoint()) ? at.x() - handle.left() : handle.width() / 2.0;
        if (!handle.contains(at.toPoint()))
            moveTo(at);
    }

    void dragged(QPointF at) override { moveTo(at); }

    void released(int, QPointF, bool) override
    {
        // It was only pressed.
        if (!m_chosen)
            return;
        say(QStringLiteral("change"), props(), true);
    }

    void cancelled() override
    {
        if (m_chosen)
            say(QStringLiteral("change"), props(), true);
    }

    void paint(QPainter &painter) override
    {
        paintAbove(painter, text("label"), text("text"));
        const QStyleOptionSlider option = look(track());
        style()->drawComplexControl(QStyle::CC_Slider, &option, &painter);
        // Styles have no line at a single value.
        if (const auto mark = number("mark"); mark && *mark > minimum() && *mark < maximum()) {
            const QRect groove = style()->subControlRect(QStyle::CC_Slider, &option, QStyle::SC_SliderGroove);
            const auto [start, room, handle] = way(option);
            const double x = start + (option.upsideDown ? 1 - part(*mark) : part(*mark)) * room + handle / 2.0;
            const int below = std::min(groove.bottom() + 1, option.rect.bottom() - 2);
            painter.fillRect(QRect(qRound(x), below - 3, 1, 5), option.palette.color(QPalette::Mid));
        }
    }

private:
    /// How much higher `QSlider` is with ticks
    static constexpr int TICKS = 5;

    struct Way {
        /// Where the left edge of the handle can be, how far it can go from there, and how wide it is
        double start, room, handle;
    };

    Way way(const QStyleOptionSlider &option) const
    {
        const double handle = style()->pixelMetric(QStyle::PM_SliderLength, &option);
        const double room = style()->pixelMetric(QStyle::PM_SliderSpaceAvailable, &option);
        return {option.rect.left() + (option.rect.width() - room - handle) / 2, std::max(room, 1.0), handle};
    }

    void moveTo(QPointF at)
    {
        const QStyleOptionSlider option = look(track());
        const auto [start, room, handle] = way(option);
        double share = std::clamp((at.x() - m_offset - start) / room, 0.0, 1.0);
        if (option.upsideDown)
            share = 1 - share;
        const double now = minimum() + share * (maximum() - minimum());
        if (now == value())
            return;
        m_chosen = now;
        update();
        say(QStringLiteral("input"), props(), true);
    }

    Props props() const { return {{QStringLiteral("value"), written(value())}}; }
    double part(double value) const { return maximum() > minimum() ? (value - minimum()) / (maximum() - minimum()) : 0; }
    int ticks() const { return int(std::clamp(number("ticks").value_or(0), 0.0, 1000.0)); }
    bool hasTicks() const { return ticks() > 1; }

    QRect track() const { return QRect(QPoint(), size()).adjusted(0, heightAbove(text("label"), text("text")), 0, 0); }

    QStyleOptionSlider look(const QRect &rect) const
    {
        QStyleOptionSlider option;
        init(option, rect, LIKE);
        option.orientation = Qt::Horizontal;
        option.state |= QStyle::State_Horizontal;
        const int interval = hasTicks() ? std::max(STEPS / (ticks() - 1), 1) : 0;
        option.minimum = 0;
        option.maximum = hasTicks() ? interval * (ticks() - 1) : STEPS;
        option.tickPosition = hasTicks() ? QSlider::TicksBelow : QSlider::NoTicks;
        option.tickInterval = interval;
        option.sliderPosition = option.sliderValue = qRound(part(value()) * option.maximum);
        option.singleStep = option.pageStep = std::max(interval, 1);
        option.upsideDown = option.direction == Qt::RightToLeft;
        option.subControls = QStyle::SC_SliderGroove | QStyle::SC_SliderHandle;
        if (hasTicks())
            option.subControls |= QStyle::SC_SliderTickmarks;
        if (option.state & (QStyle::State_MouseOver | QStyle::State_Sunken))
            option.activeSubControls = QStyle::SC_SliderHandle;
        return option;
    }

    /// What someone drags it to, until the daemon says what counts
    std::optional<double> m_chosen;
    /// How far from the left edge of the handle the pointer has taken it
    double m_offset = 0;
};

} // namespace

std::unique_ptr<Widget> makeSlider(NodeId id, WidgetHost *host)
{
    return std::make_unique<Slider>(id, host);
}
