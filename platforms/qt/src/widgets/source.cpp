// A row of a list in a sidebar, as in the panels of KDE. Our layout says where its icon and its label are.
#include "widget.h"

#include <QFontDatabase>
#include <QFontMetrics>

namespace {

/// How much of the color of the text the less important ones have
constexpr double FAINT = 0.7;

class SourceItem : public Widget {
public:
    using Widget::Widget;

    bool isBehind() const override { return true; }
    /// Our layout knows its size.
    Wanted wanted() const override { return {QSize(0, 0), {}}; }

    QAccessible::Role role() const override
    {
        return is("heading") ? QAccessible::Heading : QAccessible::ListItem;
    }

    QAccessible::State state() const override
    {
        QAccessible::State state = Widget::state();
        // The list has the focus.
        state.focusable = false;
        state.selectable = !is("heading") && !isDisabled();
        state.selected = is("selected");
        // Without a name, it is only some space.
        state.invisible = is("heading") && spoken().isEmpty();
        if (is("heading") && is("collapsible")) {
            state.expandable = true;
            state.collapsed = is("collapsed");
            state.expanded = !state.collapsed;
        }
        return state;
    }

    QString spokenValue() const override
    {
        QStringList all{text("detail"), text("count"), text("badge")};
        all.removeAll(QString());
        return all.join(QStringLiteral(", "));
    }

protected:
    /// What can be closed is pressed like an item, but other headings do nothing.
    int partAt(QPoint at) const override
    {
        return is("heading") && !is("collapsible") ? -1 : Widget::partAt(at);
    }
    void released(int, QPointF, bool) override {}
    int iconNeeded() const override { return is("heading") ? 0 : style()->pixelMetric(QStyle::PM_SmallIconSize); }

    void paint(QPainter &painter) override
    {
        const QStyleOptionViewItem option = look();
        if (is("heading")) {
            heading(painter, option);
            return;
        }
        style()->drawPrimitive(QStyle::PE_PanelItemViewItem, &option, &painter);
        icon(painter, option);
        if (!is("editing"))
            texts(painter, option);
        if (is("highlighted")) {
            QStyleOption drop;
            init(drop, option.rect, LIKE);
            style()->drawPrimitive(QStyle::PE_IndicatorItemViewItemDrop, &drop, &painter);
        }
    }

private:
    static constexpr const char *LIKE = "QListView";

    static QFont smallFont() { return QFontDatabase::systemFont(QFontDatabase::SmallestReadableFont); }

    QStyleOptionViewItem look() const
    {
        QStyleOptionViewItem option;
        init(option, QRect(QPoint(), size()), LIKE);
        option.font = font(LIKE);
        option.showDecorationSelected = true;
        option.viewItemPosition = QStyleOptionViewItem::OnlyOne;
        option.displayAlignment = Qt::AlignLeft | Qt::AlignVCenter;
        option.features = QStyleOptionViewItem::HasDisplay | QStyleOptionViewItem::HasDecoration;
        if (is("selected") && !is("editing"))
            option.state |= QStyle::State_Selected;
        // A sidebar has the color of the window, not that of lists.
        for (const auto group : {QPalette::Active, QPalette::Inactive, QPalette::Disabled}) {
            option.palette.setColor(group, QPalette::Text, option.palette.color(group, QPalette::WindowText));
            option.palette.setColor(group, QPalette::Base, option.palette.color(group, QPalette::Window));
        }
        return option;
    }

    /// The box with this name, as high as the row
    QRect box(const char *slot) const
    {
        const auto found = room(slot);
        if (!found)
            return {};
        const int left = qRound(found->rect.left()), right = qRound(found->rect.right());
        return {left, 0, qMax(right - left, 0), size().height()};
    }

    void icon(QPainter &painter, const QStyleOptionViewItem &option) const
    {
        const auto found = room("start");
        const QRect box = this->box("start");
        const QIcon icon = is("drawn-icon") ? QIcon() : Widget::icon();
        if (!found || !found->isEmpty || box.isEmpty() || icon.isNull())
            return;
        // Symbols are only sharp in the sizes that the style has for them.
        int side = box.width();
        for (const auto metric : {QStyle::PM_ListViewIconSize, QStyle::PM_SmallIconSize}) {
            const int usual = style()->pixelMetric(metric, &option);
            if (usual > 0 && usual <= box.width()) {
                side = usual;
                break;
            }
        }
        const QRect rect = QStyle::alignedRect(option.direction, Qt::AlignCenter, {side, side}, box);
        const bool isSelected = option.state & QStyle::State_Selected;
        const auto mode = isDisabled() ? QIcon::Disabled : isSelected ? QIcon::Selected : QIcon::Normal;
        icon.paint(&painter, rect, Qt::AlignCenter, mode);
    }

    /// Write one line at the start of a place, and shorten it if it is too long. Returns how wide it is.
    int line(QPainter &painter, const QStyleOptionViewItem &option, const QRect &rect, const QFont &font, const QString &text,
             double opacity) const
    {
        const QFontMetrics metrics(font);
        const QString shown = metrics.elidedText(text, Qt::ElideRight, rect.width());
        const bool isSelected = option.state & QStyle::State_Selected;
        const int flags = int(QStyle::visualAlignment(option.direction, Qt::AlignLeft) | Qt::AlignVCenter) | Qt::TextSingleLine;
        painter.save();
        painter.setFont(font);
        painter.setOpacity(painter.opacity() * opacity);
        style()->drawItemText(&painter, rect, flags, option.palette, !isDisabled(), shown,
                              isSelected ? QPalette::HighlightedText : QPalette::Text);
        painter.restore();
        return metrics.horizontalAdvance(shown);
    }

    void heading(QPainter &painter, const QStyleOptionViewItem &option) const
    {
        const QRect all = box("label");
        if (all.isEmpty())
            return;
        const QFont font = smallFont();
        const int gap = QFontMetrics(font).averageCharWidth();
        const int side = is("collapsible") ? qMin(style()->pixelMetric(QStyle::PM_SmallIconSize, &option), all.height()) : 0;
        const int room = side > 0 ? side + gap : 0;
        const auto visual = [&](const QRect &rect) { return QStyle::visualRect(option.direction, all, rect); };
        const int width = line(painter, option, visual(all.adjusted(0, 0, -room, 0)), font, text("label"), FAINT);
        if (side == 0)
            return;
        QStyleOption arrow;
        init(arrow, {}, LIKE);
        arrow.palette = option.palette;
        arrow.rect = visual({all.left() + (width > 0 ? width + gap : 0), (all.height() - side) / 2, side, side});
        arrow.state |= QStyle::State_Children;
        if (!is("collapsed"))
            arrow.state |= QStyle::State_Open;
        style()->drawPrimitive(QStyle::PE_IndicatorBranch, &arrow, &painter);
    }

    void texts(QPainter &painter, const QStyleOptionViewItem &option) const
    {
        const auto found = room("label");
        const QRect all = box("label");
        // The app can have something of its own there instead.
        if (!found || !found->isEmpty || all.isEmpty())
            return;
        const auto visual = [&](const QRect &rect) { return QStyle::visualRect(option.direction, all, rect); };
        const QFont small = smallFont();
        const QFontMetrics metrics(small);
        const int gap = metrics.averageCharWidth();
        QRect left = all;
        if (const QString text = this->text("badge"); !text.isEmpty()) {
            const int height = qMin(metrics.height() + 2, all.height());
            const int width = qMin(qMax(metrics.horizontalAdvance(text) + height / 2, height), left.width());
            const QRect rect(left.right() + 1 - width, (all.height() - height) / 2, width, height);
            badge(painter, option, visual(rect), small, text);
            left.setRight(rect.left() - 1 - gap);
        }
        if (const QString text = this->text("count"); !text.isEmpty()) {
            const int width = metrics.horizontalAdvance(text);
            if (width <= left.width()) {
                line(painter, option, visual({left.right() + 1 - width, 0, width, all.height()}), small, text, FAINT);
                left.setRight(left.right() - width - gap);
            }
        }
        if (left.width() <= 0)
            return;
        const QString detail = text("detail");
        if (detail.isEmpty()) {
            line(painter, option, visual(left), option.font, text("label"), 1);
            return;
        }
        const int first = option.fontMetrics.height(), second = metrics.height();
        const int top = (all.height() - first - second) / 2;
        line(painter, option, visual({left.left(), top, left.width(), first}), option.font, text("label"), 1);
        line(painter, option, visual({left.left(), top + first, left.width(), second}), small, detail, FAINT);
    }

    /// Styles have nothing for this, so it has the colors of what is selected, or the opposite on top of that.
    void badge(QPainter &painter, const QStyleOptionViewItem &option, const QRect &rect, const QFont &font, const QString &text) const
    {
        const bool isSelected = option.state & QStyle::State_Selected;
        const auto back = isSelected ? QPalette::HighlightedText : QPalette::Highlight;
        const auto front = isSelected ? QPalette::Highlight : QPalette::HighlightedText;
        painter.save();
        painter.setRenderHint(QPainter::Antialiasing);
        painter.setPen(Qt::NoPen);
        painter.setBrush(option.palette.color(back));
        painter.drawRoundedRect(rect, rect.height() / 2.0, rect.height() / 2.0);
        painter.setFont(font);
        style()->drawItemText(&painter, rect, int(Qt::AlignCenter) | int(Qt::TextSingleLine), option.palette, !isDisabled(), text, front);
        painter.restore();
    }
};

/// What is behind a row of any other list. All that is in it is from the app.
class ListItem : public Widget {
public:
    using Widget::Widget;

    bool isBehind() const override { return true; }
    bool isOnlyLook() const override { return true; }
    /// The list knows its size.
    Wanted wanted() const override { return {QSize(0, 0), {}}; }
    QAccessible::Role role() const override { return QAccessible::ListItem; }

protected:
    void released(int, QPointF, bool) override {}

    void paint(QPainter &painter) override
    {
        QStyleOptionViewItem option;
        init(option, QRect(QPoint(), size()), "QListView");
        option.showDecorationSelected = true;
        option.viewItemPosition = QStyleOptionViewItem::OnlyOne;
        if (is("selected"))
            option.state |= QStyle::State_Selected;
        style()->drawPrimitive(QStyle::PE_PanelItemViewItem, &option, &painter);
    }
};

} // namespace

std::unique_ptr<Widget> makeListItem(NodeId id, WidgetHost *host)
{
    return std::make_unique<ListItem>(id, host);
}

std::unique_ptr<Widget> makeSourceItem(NodeId id, WidgetHost *host)
{
    return std::make_unique<SourceItem>(id, host);
}
