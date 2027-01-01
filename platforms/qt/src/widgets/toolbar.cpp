// What is behind the things in a toolbar. These are where our layout has them.
#include "widget.h"

#include <QApplication>

namespace {

/// It is only behind what is in it, and nobody can press it.
class Behind : public Widget {
public:
    using Widget::Widget;

    bool isBehind() const override { return true; }
    Wanted wanted() const override { return {QSize(0, 0), {}}; }

protected:
    int partAt(QPoint) const override { return -1; }
    void released(int, QPointF, bool) override {}
};

class ToolBar : public Behind {
public:
    using Behind::Behind;

    Wanted wanted() const override
    {
        const int around = toolbarMargin();
        return {QSize(0, 0), {}, QMargins(around, around, around, around)};
    }

    QAccessible::Role role() const override { return QAccessible::ToolBar; }

protected:
    void paint(QPainter &painter) override
    {
        // On top of a picture, there are only the buttons.
        if (is("solid"))
            return;
        QStyleOptionToolBar option;
        init(option, QRect(QPoint(), size()), "QToolBar");
        option.state |= QStyle::State_Horizontal;
        option.toolBarArea = Qt::TopToolBarArea;
        option.positionOfLine = QStyleOptionToolBar::OnlyOne;
        option.positionWithinLine = QStyleOptionToolBar::OnlyOne;
        option.lineWidth = style()->pixelMetric(QStyle::PM_ToolBarFrameWidth, &option);
        style()->drawControl(QStyle::CE_ToolBar, &option, &painter);
    }
};

/// Qt has nothing that holds buttons together, except for their places.
class ButtonGroup : public Behind {
public:
    using Behind::Behind;

    QAccessible::Role role() const override { return QAccessible::Grouping; }

protected:
    void paint(QPainter &) override {}
};

} // namespace

int toolbarMargin()
{
    const QStyle *style = QApplication::style();
    // Some styles say with a number below zero that they have none.
    return qMax(style->pixelMetric(QStyle::PM_ToolBarFrameWidth), 0) + qMax(style->pixelMetric(QStyle::PM_ToolBarItemMargin), 0);
}

std::unique_ptr<Widget> makeToolBar(NodeId id, WidgetHost *host)
{
    return std::make_unique<ToolBar>(id, host);
}

std::unique_ptr<Widget> makeButtonGroup(NodeId id, WidgetHost *host)
{
    return std::make_unique<ButtonGroup>(id, host);
}
