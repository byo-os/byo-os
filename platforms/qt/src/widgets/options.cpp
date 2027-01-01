// Those that show all their options: `radio-group`, `segmented` and `tabs`
#include "widget.h"

#include <QGuiApplication>
#include <QSizePolicy>
#include <QTabBar>

namespace {

class Options : public Widget {
public:
    using Widget::Widget;

    int optionCount() const override { return int(m_options.size()); }
    QString optionName(int i) const override { return m_options[i].label; }
    bool isOptionOn(int i) const override { return m_options[i].value == (m_chosen ? m_chosen : given("value")); }
    void chooseOption(int i) override { choose(i, false); }

    QAccessible::Role role() const override { return QAccessible::Grouping; }

    QString spokenValue() const override
    {
        for (int i = 0; i < optionCount(); ++i)
            if (isOptionOn(i))
                return optionName(i);
        return {};
    }

protected:
    void changed() override
    {
        m_chosen.reset();
        m_options = optionsOf(text("options"));
    }

    int partAt(QPoint at) const override
    {
        for (int i = 0; i < optionCount(); ++i)
            if (optionRect(i).contains(at))
                return i;
        return -1;
    }

    void released(int part, QPointF, bool isInside) override
    {
        if (isInside && part < optionCount())
            choose(part, true);
    }

private:
    void choose(int i, bool isPressed)
    {
        if (isOptionOn(i))
            return;
        m_chosen = m_options[i].value;
        update();
        say(QStringLiteral("change"), {{QStringLiteral("value"), m_options[i].value}}, isPressed);
    }

    std::vector<Option> m_options;
    /// What someone has just chosen, until the daemon says what counts
    std::optional<QString> m_chosen;
};

class RadioGroup : public Options {
public:
    using Options::Options;

    Wanted wanted() const override
    {
        QSize all(0, 0);
        for (int i = 0; i < optionCount(); ++i) {
            const QSize one = sizeOf(i);
            const int gap = i > 0 ? spacing() : 0;
            all = is("inline") ? QSize(all.width() + gap + one.width(), qMax(all.height(), one.height()))
                               : QSize(qMax(all.width(), one.width()), all.height() + gap + one.height());
        }
        return {all, {}};
    }

    QRect optionRect(int which) const override
    {
        QPoint at;
        for (int i = 0; i < which; ++i) {
            const QSize one = sizeOf(i);
            at += is("inline") ? QPoint(one.width() + spacing(), 0) : QPoint(0, one.height() + spacing());
        }
        const QRect rect(at, is("inline") ? QSize(sizeOf(which).width(), size().height()) : sizeOf(which));
        return is("inline") ? QStyle::visualRect(QGuiApplication::layoutDirection(), QRect(QPoint(), size()), rect)
                            : QStyle::alignedRect(QGuiApplication::layoutDirection(), Qt::AlignLeft | Qt::AlignTop,
                                                  rect.size(), QRect(at, QSize(size().width(), rect.height())));
    }

protected:
    void paint(QPainter &painter) override
    {
        painter.setFont(font(LIKE));
        for (int i = 0; i < optionCount(); ++i) {
            const QStyleOptionButton option = look(i, optionRect(i));
            style()->drawControl(QStyle::CE_RadioButton, &option, &painter);
        }
    }

private:
    static constexpr const char *LIKE = "QRadioButton";

    QStyleOptionButton look(int i, const QRect &rect) const
    {
        QStyleOptionButton option;
        init(option, rect, LIKE, i);
        option.text = plain(optionName(i));
        option.state |= isOptionOn(i) ? QStyle::State_On : QStyle::State_Off;
        // The focus is on the chosen one, or on the first if there is none.
        bool isAnyOn = false;
        for (int each = 0; each < optionCount(); ++each)
            isAnyOn |= isOptionOn(each);
        if (isAnyOn ? !isOptionOn(i) : i > 0)
            option.state &= ~(QStyle::State_HasFocus | QStyle::State_KeyboardFocusChange);
        return option;
    }

    QSize sizeOf(int i) const
    {
        QStyleOptionButton option = look(i, {});
        const QSize label = style()->itemTextRect(option.fontMetrics, QRect(), Qt::TextShowMnemonic, false, option.text).size();
        return style()->sizeFromContents(QStyle::CT_RadioButton, &option, label);
    }

    int spacing() const
    {
        const auto kind = QSizePolicy::RadioButton;
        const auto way = is("inline") ? Qt::Horizontal : Qt::Vertical;
        const int own = style()->layoutSpacing(kind, kind, way);
        const int usual = style()->pixelMetric(is("inline") ? QStyle::PM_LayoutHorizontalSpacing : QStyle::PM_LayoutVerticalSpacing);
        return own >= 0 ? own : usual >= 0 ? usual : 6;
    }
};

/// Buttons as in a toolbar, right next to each other, of which one is held down
class Segmented : public Options {
public:
    using Options::Options;

    Wanted wanted() const override
    {
        // All are as wide as the widest.
        QSize one(0, 0);
        for (int i = 0; i < optionCount(); ++i) {
            QStyleOptionToolButton option = look(i, {});
            QSize inner = option.fontMetrics.size(Qt::TextShowMnemonic, option.text);
            inner.rwidth() += option.fontMetrics.horizontalAdvance(QLatin1Char(' ')) * 2;
            one = one.expandedTo(style()->sizeFromContents(QStyle::CT_ToolButton, &option, inner));
        }
        return {{one.width() * optionCount(), one.height()}, {}};
    }

    QRect optionRect(int i) const override
    {
        const int count = qMax(optionCount(), 1);
        const int from = size().width() * i / count, to = size().width() * (i + 1) / count;
        const QRect rect(from, 0, to - from, size().height());
        return QStyle::visualRect(QGuiApplication::layoutDirection(), QRect(QPoint(), size()), rect);
    }

protected:
    void paint(QPainter &painter) override
    {
        painter.setFont(font(LIKE));
        for (int i = 0; i < optionCount(); ++i) {
            const QStyleOptionToolButton option = look(i, optionRect(i));
            style()->drawComplexControl(QStyle::CC_ToolButton, &option, &painter);
        }
    }

private:
    static constexpr const char *LIKE = "QToolButton";

    QStyleOptionToolButton look(int i, const QRect &rect) const
    {
        QStyleOptionToolButton option;
        init(option, rect, LIKE, i);
        option.text = plain(optionName(i));
        option.font = font(LIKE);
        option.toolButtonStyle = Qt::ToolButtonTextOnly;
        option.subControls = QStyle::SC_ToolButton;
        if (option.state & QStyle::State_Sunken)
            option.activeSubControls = QStyle::SC_ToolButton;
        if (isOptionOn(i))
            option.state |= QStyle::State_On;
        else
            option.state &= ~(QStyle::State_HasFocus | QStyle::State_KeyboardFocusChange);
        if (!(option.state & (QStyle::State_On | QStyle::State_Sunken)))
            option.state |= QStyle::State_Raised;
        return option;
    }
};

/// The row of a `QTabBar`. The pages are ours, and begin where the style says that the tabs cover them.
class Tabs : public Options {
public:
    using Options::Options;

    Wanted wanted() const override
    {
        QSize all(0, 0);
        for (int i = 0; i < optionCount(); ++i) {
            const QSize one = sizeOf(i);
            all = {all.width() + one.width(), qMax(all.height(), one.height())};
        }
        return {all, {}};
    }

    QRect optionRect(int which) const override
    {
        int x = 0;
        for (int i = 0; i < which; ++i)
            x += sizeOf(i).width();
        const QRect rect(x, 0, sizeOf(which).width(), size().height());
        return QStyle::visualRect(QGuiApplication::layoutDirection(), QRect(QPoint(), size()), rect);
    }

protected:
    void paint(QPainter &painter) override
    {
        painter.setFont(font(LIKE));
        // Fusion fills much more below the one that is chosen, as a `QTabBar` cuts that off.
        painter.setClipRect(QRect(QPoint(), size()), Qt::IntersectClip);
        // The one that is chosen covers those next to it.
        for (const bool isFront : {false, true}) {
            for (int i = 0; i < optionCount(); ++i) {
                if (isOptionOn(i) != isFront)
                    continue;
                const QStyleOptionTab option = look(i, optionRect(i));
                style()->drawControl(QStyle::CE_TabBarTab, &option, &painter);
            }
        }
    }

private:
    static constexpr const char *LIKE = "QTabBar";

    QStyleOptionTab look(int i, const QRect &rect) const
    {
        QStyleOptionTab option;
        init(option, rect, LIKE, i);
        option.text = plain(optionName(i));
        option.shape = QTabBar::RoundedNorth;
        option.features = QStyleOptionTab::HasFrame;
        const int last = optionCount() - 1;
        option.position = last <= 0   ? QStyleOptionTab::OnlyOneTab
                          : i == 0    ? QStyleOptionTab::Beginning
                          : i == last ? QStyleOptionTab::End
                                      : QStyleOptionTab::Middle;
        if (isOptionOn(i))
            option.state |= QStyle::State_Selected;
        else
            option.state &= ~(QStyle::State_HasFocus | QStyle::State_KeyboardFocusChange);
        if (i > 0 && isOptionOn(i - 1))
            option.selectedPosition = QStyleOptionTab::PreviousIsSelected;
        else if (i < last && isOptionOn(i + 1))
            option.selectedPosition = QStyleOptionTab::NextIsSelected;
        return option;
    }

    QSize sizeOf(int i) const
    {
        // As QTabBar does it
        const QStyleOptionTab option = look(i, {});
        const int across = style()->pixelMetric(QStyle::PM_TabBarTabHSpace, &option);
        const int down = style()->pixelMetric(QStyle::PM_TabBarTabVSpace, &option);
        const QSize label = option.fontMetrics.size(Qt::TextShowMnemonic, option.text);
        const QSize inner(label.width() + across, qMax(label.height(), option.iconSize.height()) + down);
        return style()->sizeFromContents(QStyle::CT_TabBarTab, &option, inner);
    }
};

} // namespace

std::unique_ptr<Widget> makeTabs(NodeId id, WidgetHost *host)
{
    return std::make_unique<Tabs>(id, host);
}

std::unique_ptr<Widget> makeRadioGroup(NodeId id, WidgetHost *host)
{
    return std::make_unique<RadioGroup>(id, host);
}

std::unique_ptr<Widget> makeSegmented(NodeId id, WidgetHost *host)
{
    return std::make_unique<Segmented>(id, host);
}
