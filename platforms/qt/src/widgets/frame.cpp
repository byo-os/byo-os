// What is around the text of a field, as in a `QLineEdit` or `QTextEdit`. The text daemon has the text.
#include "widget.h"

#include <QFrame>

namespace {

class TextFrame : public Widget {
public:
    using Widget::Widget;

    Wanted wanted() const override { return {QSize(0, 0), {}}; }
    QAccessible::Role role() const override { return QAccessible::Border; }
    QAccessible::State state() const override
    {
        QAccessible::State state = Widget::state();
        state.focusable = false;
        return state;
    }

protected:
    int partAt(QPoint) const override { return -1; }
    void released(int, QPointF, bool) override {}

    void paint(QPainter &painter) override
    {
        const bool isHigh = is("multiline");
        QStyleOptionFrame option;
        init(option, QRect(QPoint(), size()), isHigh ? "QTextEdit" : "QLineEdit");
        option.state |= QStyle::State_Sunken;
        if (is("read-only"))
            option.state |= QStyle::State_ReadOnly;
        if (is("focused") && !isDisabled())
            option.state |= QStyle::State_HasFocus;
        option.lineWidth = style()->pixelMetric(QStyle::PM_DefaultFrameWidth, &option);
        if (!isHigh) {
            option.features = QStyleOptionFrame::None;
            style()->drawPrimitive(QStyle::PE_PanelLineEdit, &option, &painter);
            // Styles have nothing for that. This is the red of Breeze.
            if (is("invalid")) {
                painter.setRenderHint(QPainter::Antialiasing);
                painter.setPen(QPen(QColor(0xda, 0x44, 0x53), 1.5));
                painter.drawRoundedRect(QRectF(option.rect).adjusted(1, 1, -1, -1), 3, 3);
            }
            return;
        }
        // The text is on something of its own, which the frame is around.
        const int line = option.lineWidth;
        painter.fillRect(option.rect.adjusted(line, line, -line, -line), option.palette.brush(QPalette::Base));
        option.frameShape = QFrame::StyledPanel;
        style()->drawControl(QStyle::CE_ShapedFrame, &option, &painter);
    }
};

} // namespace

std::unique_ptr<Widget> makeTextFrame(NodeId id, WidgetHost *host)
{
    return std::make_unique<TextFrame>(id, host);
}
