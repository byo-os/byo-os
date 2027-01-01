#include "widget.h"

#include <QStyleOptionSlider>
#include <QTimer>

#include <algorithm>
#include <cmath>

namespace {

/// The parts are those of `QStyle`: the two buttons, the track before and after the thumb, and that.
class ScrollBar : public Widget {
public:
    ScrollBar(NodeId id, WidgetHost *host)
        : Widget(id, host)
    {
        connect(&m_repeat, &QTimer::timeout, this, [this] {
            m_repeat.start(EVERY);
            // The thumb stops below the pointer.
            if (partAt(m_at.toPoint()) == down())
                go(down());
        });
    }

    Wanted wanted() const override
    {
        const QStyleOptionSlider option = look({});
        const int width = style()->pixelMetric(QStyle::PM_ScrollBarExtent, &option);
        const int length = 2 * width + style()->pixelMetric(QStyle::PM_ScrollBarSliderMin, &option);
        const QSize size = isVertical() ? QSize(width, length) : QSize(length, width);
        return {style()->sizeFromContents(QStyle::CT_ScrollBar, &option, size), {}};
    }

    bool isDragged() const override { return true; }

    QAccessible::Role role() const override { return QAccessible::ScrollBar; }
    bool hasValue() const override { return true; }
    double value() const override { return std::clamp(m_chosen.value_or(number("value").value_or(0)), 0.0, maximum()); }
    double maximum() const override { return std::max(number("max").value_or(0), 0.0); }
    double step() const override { return STEP; }
    void setValue(double value) override { change(value); }

protected:
    void changed() override
    {
        // While someone drags it, it is where the pointer is.
        if (!m_grip)
            m_chosen.reset();
    }

    int partAt(QPoint at) const override
    {
        if (maximum() <= 0 || !QRect(QPoint(), size()).contains(at))
            return -1;
        const QStyleOptionSlider option = look(QRect(QPoint(), size()));
        const auto part = style()->hitTestComplexControl(QStyle::CC_ScrollBar, &option, at);
        return part == QStyle::SC_None ? int(QStyle::SC_ScrollBarGroove) : int(part);
    }

    void pressed(int part, QPointF at) override
    {
        m_at = at;
        const QStyleOptionSlider option = look(QRect(QPoint(), size()));
        const bool isTrack = part == QStyle::SC_ScrollBarAddPage || part == QStyle::SC_ScrollBarSubPage;
        if (part == QStyle::SC_ScrollBarSlider) {
            m_grip = Grip{along(at), value()};
        } else if (isTrack && style()->styleHint(QStyle::SH_ScrollBar_LeftClickAbsolutePosition, &option)) {
            // The thumb goes below the pointer, and stays there.
            const QRect thumb = style()->subControlRect(QStyle::CC_ScrollBar, &option, QStyle::SC_ScrollBarSlider);
            m_grip = Grip{along(QRectF(thumb).center()), value()};
            dragged(at);
        } else {
            m_repeat.start(FIRST);
            go(part);
        }
    }

    void dragged(QPointF at) override
    {
        m_at = at;
        if (!m_grip)
            return;
        const QStyleOptionSlider option = look(QRect(QPoint(), size()));
        // Far away from it, it goes back to where it was, if the style wants that.
        const int far = style()->pixelMetric(QStyle::PM_MaximumDragDistance, &option);
        const bool isFar = far >= 0 && !QRectF(QPointF(), QSizeF(size())).adjusted(-far, -far, far, far).contains(at);
        const double way = room(option);
        const double moved = way > 0 ? (along(at) - m_grip->from) / way * maximum() : 0;
        const double now = std::clamp(m_grip->value + (option.upsideDown ? -moved : moved), 0.0, maximum());
        const double next = isFar ? m_grip->value : now;
        if (next == value())
            return;
        m_chosen = next;
        update();
        say(QStringLiteral("input"), props(), true);
    }

    void released(int, QPointF, bool) override { stop(); }
    void cancelled() override { stop(); }

    void paint(QPainter &painter) override
    {
        const QStyleOptionSlider option = look(QRect(QPoint(), size()));
        style()->drawComplexControl(QStyle::CC_ScrollBar, &option, &painter);
    }

private:
    static constexpr const char *LIKE = "QScrollBar";
    static constexpr int FIRST = 400, EVERY = 60;
    /// How many pixels a button scrolls
    static constexpr double STEP = 48;
    /// How much of what one sees a press on the track goes on by
    static constexpr double PAGE = 0.9;

    struct Grip {
        /// Where along the bar the pointer has taken the thumb, and the value then
        double from, value;
    };

    bool isVertical() const { return text("direction") != QLatin1String("horizontal"); }
    double along(QPointF at) const { return isVertical() ? at.y() : at.x(); }
    double page() const { return std::max(number("page").value_or(0), 1.0); }
    Props props() const { return {{QStringLiteral("value"), written(value())}}; }

    /// How far the thumb can go
    double room(const QStyleOptionSlider &option) const
    {
        const QRect track = style()->subControlRect(QStyle::CC_ScrollBar, &option, QStyle::SC_ScrollBarGroove);
        const QRect thumb = style()->subControlRect(QStyle::CC_ScrollBar, &option, QStyle::SC_ScrollBarSlider);
        return isVertical() ? track.height() - thumb.height() : track.width() - thumb.width();
    }

    void stop()
    {
        m_repeat.stop();
        const bool wasDragged = m_grip.has_value();
        m_grip.reset();
        if (wasDragged && m_chosen)
            say(QStringLiteral("change"), props(), true);
    }

    void go(int part)
    {
        switch (part) {
        case QStyle::SC_ScrollBarSubLine: return change(value() - STEP);
        case QStyle::SC_ScrollBarAddLine: return change(value() + STEP);
        case QStyle::SC_ScrollBarSubPage: return change(value() - page() * PAGE);
        case QStyle::SC_ScrollBarAddPage: return change(value() + page() * PAGE);
        case QStyle::SC_ScrollBarFirst: return change(0);
        case QStyle::SC_ScrollBarLast: return change(maximum());
        default: return;
        }
    }

    void change(double wanted)
    {
        const double now = std::clamp(wanted, 0.0, maximum());
        if (now == value())
            return;
        m_chosen = now;
        update();
        say(QStringLiteral("change"), props(), isDown());
    }

    QStyleOptionSlider look(const QRect &rect) const
    {
        // Styles only know whole numbers.
        const auto whole = [](double value) { return int(std::min(std::ceil(value), 1e9)); };
        QStyleOptionSlider option;
        const int active = isDown() ? down() : hovered();
        init(option, rect, LIKE, active);
        option.orientation = isVertical() ? Qt::Vertical : Qt::Horizontal;
        if (!isVertical())
            option.state |= QStyle::State_Horizontal;
        option.minimum = 0;
        option.maximum = whole(maximum());
        option.pageStep = whole(page());
        option.singleStep = int(STEP);
        option.sliderPosition = option.sliderValue = std::min(qRound(std::min(value(), 1e9)), option.maximum);
        option.upsideDown = !isVertical() && option.direction == Qt::RightToLeft;
        option.subControls = QStyle::SC_All;
        option.activeSubControls = active > 0 ? QStyle::SubControls(QStyle::SubControl(active)) : QStyle::SC_None;
        if (option.maximum == 0)
            option.state &= ~QStyle::State_Enabled;
        return option;
    }

    QTimer m_repeat;
    /// While the thumb is dragged
    std::optional<Grip> m_grip;
    QPointF m_at;
    /// Where someone has scrolled to, until the daemon says what counts
    std::optional<double> m_chosen;
};

} // namespace

std::unique_ptr<Widget> makeScrollBar(NodeId id, WidgetHost *host)
{
    return std::make_unique<ScrollBar>(id, host);
}
