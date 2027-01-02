#include "widget.h"

#include <QFontMetrics>

#include <algorithm>
#include <cmath>

namespace {

constexpr const char *LIKE = "QDial";
/// Styles only know whole numbers, so there are about this many steps between both ends.
constexpr int STEPS = 10000;
constexpr double PI = 3.14159265358979323846;

class Dial : public Widget {
public:
    using Widget::Widget;

    Wanted wanted() const override
    {
        const QFontMetrics metrics(font("QLabel"));
        const int words = std::max(metrics.horizontalAdvance(text("label")), metrics.horizontalAdvance(text("text")));
        const int width = std::max(diameter(), words);
        return {QSize(width, above() + diameter() + below()), width};
    }

    bool isDragged() const override { return true; }

    QAccessible::Role role() const override { return QAccessible::Dial; }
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
        // While someone turns it, it is where the pointer is.
        if (!isDown())
            m_chosen.reset();
    }

    int partAt(QPoint at) const override { return knob().contains(at) ? 0 : -1; }
    void pressed(int, QPointF at) override { turnTo(at); }
    void dragged(QPointF at) override { turnTo(at); }

    void released(int, QPointF, bool) override
    {
        if (m_chosen)
            say(QStringLiteral("change"), props(), true);
    }

    void cancelled() override
    {
        if (m_chosen)
            say(QStringLiteral("change"), props(), true);
    }

    void paint(QPainter &painter) override
    {
        QStyleOptionSlider option;
        init(option, knob(), LIKE);
        const int ticks = int(std::clamp(number("ticks").value_or(0), 0.0, 1000.0));
        option.orientation = Qt::Horizontal;
        option.minimum = 0;
        option.maximum = STEPS;
        option.sliderPosition = option.sliderValue = qRound(part(value()) * STEPS);
        option.singleStep = option.pageStep = STEPS / 20;
        option.dialWrapping = is("endless");
        // As `QDial` has it, or else the least is at the right
        option.upsideDown = true;
        option.subControls = QStyle::SC_DialHandle | QStyle::SC_DialGroove;
        if (ticks > 1) {
            option.subControls |= QStyle::SC_DialTickmarks;
            option.tickPosition = QSlider::TicksBelow;
            option.tickInterval = option.pageStep = std::max(STEPS / (ticks - 1), 1);
            option.notchTarget = 1;
        }
        if (option.state & (QStyle::State_MouseOver | QStyle::State_Sunken))
            option.activeSubControls = QStyle::SC_DialHandle;
        style()->drawComplexControl(QStyle::CC_Dial, &option, &painter);

        const auto group = isDisabled() ? QPalette::Disabled : QPalette::Active;
        painter.setFont(font("QLabel"));
        painter.setPen(option.palette.color(group, QPalette::WindowText));
        painter.drawText(QRect(0, 0, size().width(), above()), Qt::AlignHCenter | Qt::AlignTop, text("label"));
        painter.drawText(QRect(0, size().height() - below(), size().width(), below()), Qt::AlignHCenter | Qt::AlignBottom, text("text"));
    }

private:
    int diameter() const
    {
        const QString size = text("size");
        return size == QLatin1String("sm") ? 32 : size == QLatin1String("lg") ? 64 : size == QLatin1String("xl") ? 88 : 48;
    }

    static int line() { return QFontMetrics(font("QLabel")).height() + 2; }
    int above() const { return text("label").isEmpty() ? 0 : line(); }
    int below() const { return text("text").isEmpty() ? 0 : line(); }
    QRect knob() const { return {(size().width() - diameter()) / 2, above(), diameter(), diameter()}; }
    double part(double value) const { return maximum() > minimum() ? (value - minimum()) / (maximum() - minimum()) : 0; }
    Props props() const { return {{QStringLiteral("value"), written(value())}}; }

    /// As in `QDial`: the mark goes to where the pointer is around the middle.
    void turnTo(QPointF at)
    {
        const QPointF middle = QRectF(knob()).center();
        const double right = at.x() - middle.x(), up = middle.y() - at.y();
        if (right == 0 && up == 0)
            return;
        double angle = std::atan2(up, right);
        if (angle < -PI / 2)
            angle += 2 * PI;
        // Without an end, it begins below. Otherwise, a sixth of the way around is empty there.
        const double share = is("endless") ? (PI * 3 / 2 - angle) / (2 * PI) : (PI * 4 / 3 - angle) / (PI * 10 / 6);
        double now = minimum() + std::clamp(share, 0.0, 1.0) * (maximum() - minimum());
        // Not from one end to the other, if someone turns it too far
        const double before = part(value());
        const bool isAtEnd = before < 0.15 || before > 0.85;
        if (!is("endless") && m_chosen && isAtEnd && std::abs(part(now) - before) > 0.7)
            now = before < 0.5 ? minimum() : maximum();
        if (now == value())
            return;
        m_chosen = now;
        update();
        say(QStringLiteral("input"), props(), true);
    }

    /// What someone turns it to, until the daemon says what counts
    std::optional<double> m_chosen;
};

} // namespace

std::unique_ptr<Widget> makeDial(NodeId id, WidgetHost *host)
{
    return std::make_unique<Dial>(id, host);
}
