#include "widget.h"

#include <QActionGroup>
#include <QGuiApplication>
#include <QMenu>
#include <QPointer>
#include <QWidget>

namespace {

constexpr const char *LIKE = "QComboBox";

class Select : public Widget {
public:
    using Widget::Widget;

    ~Select() override { delete m_menu; }

    Wanted wanted() const override
    {
        QStyleOptionComboBox option = look({});
        // As `QComboBox::sizeHint`
        int width = option.fontMetrics.horizontalAdvance(text("placeholder"));
        for (const Option &each : m_options)
            width = qMax(width, option.fontMetrics.horizontalAdvance(each.label));
        if (!text("icons").isEmpty())
            width += option.iconSize.width() + 4;
        const int height = qMax(option.fontMetrics.height(), 14) + 2;
        option.rect.setSize({width, height});
        QSize wanted = style()->sizeFromContents(QStyle::CT_ComboBox, &option, {width, height});
        const int least = wanted.width() - width + qMin(width, 6 * option.fontMetrics.averageCharWidth());
        if (const auto own = number("width"); own && *own > 0)
            wanted.setWidth(qRound(qMin(*own, 16384.0)));
        return {wanted, qMin(least, wanted.width())};
    }

    QAccessible::Role role() const override { return QAccessible::ComboBox; }

    QAccessible::State state() const override
    {
        QAccessible::State state = Widget::state();
        state.hasPopup = true;
        state.expandable = true;
        state.expanded = isOpen();
        state.collapsed = !isOpen();
        return state;
    }

    QString spokenValue() const override
    {
        const Option *now = chosen();
        return now ? now->label : text("placeholder");
    }

    QStringList actions() const override { return {QAccessibleActionInterface::showMenuAction()}; }
    void act(const QString &) override { open(); }
    void key(const QString &key) override
    {
        if (!isDisabled() && (key == "Enter" || key == " " || key == "ArrowDown" || key == "ArrowUp"))
            open();
    }

protected:
    void changed() override
    {
        m_chosen.reset();
        m_options = optionsOf(text("options"));
        if (isDisabled() && m_menu)
            m_menu->close();
    }

    void paint(QPainter &painter) override
    {
        const QStyleOptionComboBox option = look(QRect(QPoint(), size()));
        painter.setFont(font(LIKE));
        style()->drawComplexControl(QStyle::CC_ComboBox, &option, &painter);
        style()->drawControl(QStyle::CE_ComboBoxLabel, &option, &painter);
    }

    // Like a real one, it opens as soon as it is pressed.
    void pressed(int, QPointF) override { open(); }
    void released(int, QPointF, bool) override {}

private:
    bool isOpen() const { return m_menu && m_menu->isVisible(); }

    const Option *chosen() const
    {
        const std::optional<QString> value = m_chosen ? m_chosen : given("value");
        if (!value)
            return nullptr;
        for (const Option &each : m_options)
            if (!each.isSeparator && each.value == *value)
                return &each;
        return nullptr;
    }

    /// The icon of an option. There is a line for each that isn't a separator.
    QIcon iconFor(const Option *wanted) const
    {
        const QStringList icons = text("icons").split(QLatin1Char('\n'));
        int line = 0;
        for (const Option &each : m_options) {
            if (&each == wanted)
                return iconOf(icons.value(line));
            line += each.isSeparator ? 0 : 1;
        }
        return {};
    }

    void open()
    {
        const auto [window, rect] = place();
        if (!window || isOpen())
            return;
        delete m_menu;
        m_menu = new QMenu(window);
        auto *group = new QActionGroup(m_menu);
        const Option *now = chosen();
        QAction *current = nullptr;
        for (const Option &each : m_options) {
            if (each.isSeparator) {
                m_menu->addSeparator();
                continue;
            }
            QAction *action = m_menu->addAction(iconFor(&each), plain(each.label));
            action->setCheckable(true);
            action->setData(each.value);
            group->addAction(action);
            if (&each == now) {
                action->setChecked(true);
                current = action;
            }
        }
        m_menu->setMinimumWidth(qRound(rect.width()));
        connect(m_menu, &QMenu::triggered, this, [this](QAction *action) {
            const QString value = action->data().toString();
            const Option *now = chosen();
            if (now && now->value == value)
                return;
            m_chosen = value;
            update();
            say(QStringLiteral("change"), {{QStringLiteral("value"), value}}, true);
        });
        connect(m_menu, &QMenu::aboutToHide, this, [this] {
            // It gets the release of the pointer, too.
            if (isDown())
                cancel();
            update();
        });
        // Some styles put the chosen one on top of the widget, others the menu below it.
        QStyleOptionComboBox option = look(QRect(QPoint(), size()));
        const bool isOver = style()->styleHint(QStyle::SH_ComboBox_Popup, &option);
        const QPointF at = isOver ? rect.topLeft() : rect.bottomLeft();
        m_menu->popup(window->mapToGlobal(at.toPoint()), isOver ? current : nullptr);
        update();
    }

    QStyleOptionComboBox look(const QRect &rect) const
    {
        QStyleOptionComboBox option;
        init(option, rect, LIKE);
        const Option *now = chosen();
        // Styles don't take this for a label with a letter to press.
        option.currentText = now ? now->label : text("placeholder");
        option.currentIcon = now ? iconFor(now) : QIcon();
        const int icon = style()->pixelMetric(QStyle::PM_SmallIconSize, &option);
        option.iconSize = {icon, icon};
        option.editable = false;
        option.frame = true;
        option.subControls = QStyle::SC_All;
        if (isOpen()) {
            option.state |= QStyle::State_On;
            option.activeSubControls = QStyle::SC_ComboBoxArrow;
        }
        if (!now) {
            const QColor pale = option.palette.color(QPalette::PlaceholderText);
            option.palette.setColor(QPalette::ButtonText, pale);
            option.palette.setColor(QPalette::Text, pale);
        }
        return option;
    }

    std::vector<Option> m_options;
    /// What someone has just chosen, until the daemon says what counts
    std::optional<QString> m_chosen;
    /// It belongs to the window, which can be gone first.
    QPointer<QMenu> m_menu;
};

} // namespace

std::unique_ptr<Widget> makeSelect(NodeId id, WidgetHost *host)
{
    return std::make_unique<Select>(id, host);
}
