#include "widget.h"

#include <QApplication>
#include <QDebug>
#include <QEvent>
#include <QFontMetrics>
#include <QHash>
#include <QIcon>
#include <QIconEngine>
#include <QLocale>
#include <QPainter>
#include <QWidget>

#include <cmath>

const char *const Widget::TYPES = "window button checkbox radio-group segmented tabs select slider dial stepper progress-bar scroll-bar "
                                  "toolbar button-group source-item list-item text-frame menu menu-bar alert file-dialog "
                                  "color-dialog font-dialog";

namespace {

/// Another icon with left and right exchanged. Themes for Qt have no others for languages from right to left.
class Turned : public QIconEngine
{
public:
    explicit Turned(const QIcon &icon) : m_icon(icon) {}

    void paint(QPainter *painter, const QRect &rect, QIcon::Mode mode, QIcon::State state) override
    {
        painter->save();
        painter->translate(2 * rect.x() + rect.width(), 0);
        painter->scale(-1, 1);
        m_icon.paint(painter, rect, Qt::AlignCenter, mode, state);
        painter->restore();
    }

    QPixmap pixmap(const QSize &size, QIcon::Mode mode, QIcon::State state) override
    {
        return m_icon.pixmap(size, 1, mode, state).transformed(QTransform::fromScale(-1, 1));
    }

    QSize actualSize(const QSize &size, QIcon::Mode mode, QIcon::State state) override
    {
        return m_icon.actualSize(size, mode, state);
    }

    bool isNull() override { return m_icon.isNull(); }
    QIconEngine *clone() const override { return new Turned(m_icon); }

private:
    QIcon m_icon;
};

QIcon turned(const QIcon &icon) { return icon.isNull() ? icon : QIcon(new Turned(icon)); }

/// Buttons in toolbars have little in common with others, although they have the same name.
QString kindOf(const WidgetLook &look)
{
    const QString inBar = look.props.value(QStringLiteral("toolbar"));
    const bool isTool = look.name == QLatin1String("button") && !inBar.isNull() && inBar != QLatin1String("false");
    return isTool ? QStringLiteral("tool-button") : look.name;
}

} // namespace

std::unique_ptr<Widget> Widget::make(const WidgetLook &look, NodeId id, WidgetHost *host)
{
    using Make = std::unique_ptr<Widget> (*)(NodeId, WidgetHost *);
    static const QHash<QString, Make> all{
        {QStringLiteral("button"), makeButton},
        {QStringLiteral("tool-button"), makeToolButton},
        {QStringLiteral("toolbar"), makeToolBar},
        {QStringLiteral("button-group"), makeButtonGroup},
        {QStringLiteral("source-item"), makeSourceItem},
        {QStringLiteral("list-item"), makeListItem},
        {QStringLiteral("checkbox"), makeCheckbox},
        {QStringLiteral("radio-group"), makeRadioGroup},
        {QStringLiteral("segmented"), makeSegmented},
        {QStringLiteral("tabs"), makeTabs},
        {QStringLiteral("select"), makeSelect},
        {QStringLiteral("slider"), makeSlider},
        {QStringLiteral("dial"), makeDial},
        {QStringLiteral("stepper"), makeStepper},
        {QStringLiteral("scroll-bar"), makeScrollBar},
        {QStringLiteral("progress-bar"), makeProgressBar},
        {QStringLiteral("text-frame"), makeTextFrame},
    };
    const Make make = all.value(kindOf(look), nullptr);
    if (!make) {
        qWarning() << "There is no widget" << look.name;
        return nullptr;
    }
    auto widget = make(id, host);
    widget->m_look.name = look.name;
    return widget;
}

bool Widget::canBe(const WidgetLook &look) const
{
    return kindOf(m_look) == kindOf(look);
}

Widget::Widget(NodeId id, WidgetHost *host)
    : m_id(id)
    , m_host(host)
{
}

void Widget::set(const WidgetLook &look, const QSizeF &size)
{
    m_look = look;
    m_size = {qRound(size.width()), qRound(size.height())};
    if (isDisabled() && isDown())
        cancel();
    changed();
    const QString names = text("icon");
    const int needed = m_host && !names.isEmpty() && !is("drawn-icon") ? iconNeeded() : 0;
    if (needed <= 0 || !iconOf(names).isNull()) {
        m_missing.clear();
    } else if (m_missing != names) {
        m_missing = names;
        say(QStringLiteral("no-icon"), {{QStringLiteral("icon"), names}, {QStringLiteral("size"), QString::number(needed)}}, false);
    }
}

QIcon Widget::icon() const
{
    if (!is("drawn-icon"))
        return is("mirrored-icon") ? turned(iconOf(text("icon"))) : iconOf(text("icon"));
    QPixmap empty(1, 1);
    empty.fill(Qt::transparent);
    return empty;
}

void Widget::draw(QPainter &painter)
{
    if (m_size.isEmpty())
        return;
    painter.save();
    paint(painter);
    painter.restore();
}

int Widget::partAt(QPoint at) const
{
    return QRect(QPoint(), m_size).contains(at) ? 0 : -1;
}

void Widget::hover(QPointF at)
{
    const int part = isDisabled() ? -1 : partAt(at.toPoint());
    if (part == m_hovered)
        return;
    m_hovered = part;
    update();
}

void Widget::leave()
{
    if (m_hovered < 0)
        return;
    m_hovered = -1;
    update();
}

void Widget::press(QPointF at)
{
    if (isDisabled())
        return;
    m_down = m_hovered = partAt(at.toPoint());
    m_isOnDown = isDown();
    if (isDown())
        pressed(m_down, at);
    update();
}

void Widget::drag(QPointF at)
{
    hover(at);
    if (!isDown())
        return;
    const bool isOn = partAt(at.toPoint()) == m_down;
    if (isOn != m_isOnDown) {
        m_isOnDown = isOn;
        update();
    }
    dragged(at);
}

void Widget::release(QPointF at)
{
    if (!isDown())
        return;
    const int part = m_down;
    m_down = -1;
    hover(at);
    update();
    released(part, at, partAt(at.toPoint()) == part);
}

void Widget::cancel()
{
    m_down = m_hovered = -1;
    cancelled();
    update();
}

void Widget::update()
{
    if (m_host)
        m_host->repaint(m_id);
}

bool Widget::event(QEvent *event)
{
    // Animations of styles go on as long as someone takes these.
    if (event->type() == QEvent::StyleAnimationUpdate) {
        event->accept();
        update();
        return true;
    }
    return QObject::event(event);
}

bool Widget::is(const char *flag) const
{
    const QString value = text(flag);
    return !value.isNull() && value != QLatin1String("false");
}

std::optional<QString> Widget::given(const char *name) const
{
    const auto found = m_look.props.constFind(QLatin1String(name));
    return found == m_look.props.constEnd() ? std::nullopt : std::optional(*found);
}

std::optional<double> Widget::number(const char *name) const
{
    bool isNumber = false;
    const double value = text(name).toDouble(&isNumber);
    if (!isNumber || !std::isfinite(value))
        return {};
    return value;
}

void Widget::say(const QString &event, const Props &props, bool isPressed)
{
    if (m_host)
        m_host->say(m_id, event, props, isPressed);
}

std::pair<QWidget *, QRectF> Widget::place() const
{
    return m_host ? m_host->place(m_id) : std::pair<QWidget *, QRectF>();
}

std::optional<Room> Widget::room(const char *slot) const
{
    return m_host ? m_host->room(m_id, QLatin1String(slot)) : std::nullopt;
}

int Widget::heightAbove(const QString &start, const QString &end)
{
    return start.isEmpty() && end.isEmpty() ? 0 : QFontMetrics(font("QLabel")).height() + 2;
}

void Widget::paintAbove(QPainter &painter, const QString &start, const QString &end) const
{
    const int height = heightAbove(start, end);
    if (height == 0)
        return;
    QStyleOption option;
    init(option, QRect(0, 0, m_size.width(), height), "QLabel");
    painter.setFont(font("QLabel"));
    const int beside = end.isEmpty() ? 0 : option.fontMetrics.horizontalAdvance(end) + option.fontMetrics.averageCharWidth();
    const QString label = option.fontMetrics.elidedText(start, Qt::ElideRight, m_size.width() - beside);
    const auto draw = [&](Qt::Alignment side, const QString &text) {
        const int flags = int(QStyle::visualAlignment(option.direction, side) | Qt::AlignTop) | Qt::TextSingleLine;
        style()->drawItemText(&painter, option.rect, flags, option.palette, !isDisabled(), text, QPalette::WindowText);
    };
    draw(Qt::AlignLeft, label);
    draw(Qt::AlignRight, end);
}

QStyle *Widget::style()
{
    return QApplication::style();
}

QFont Widget::font(const char *like)
{
    return QApplication::font(like);
}

void Widget::init(QStyleOption &option, const QRect &rect, const char *like, int part) const
{
    option.rect = rect;
    option.direction = QGuiApplication::layoutDirection();
    option.fontMetrics = QFontMetrics(font(like));
    option.palette = QApplication::palette(like);
    // Animations need something that they belong to.
    option.styleObject = const_cast<Widget *>(this);
    option.state = QStyle::State_None;
    const QWidget *window = place().first;
    const bool isActive = !window || window->isActiveWindow();
    if (isActive)
        option.state |= QStyle::State_Active;
    if (isDisabled()) {
        option.palette.setCurrentColorGroup(QPalette::Disabled);
    } else {
        option.state |= QStyle::State_Enabled;
        option.palette.setCurrentColorGroup(isActive ? QPalette::Active : QPalette::Inactive);
        if (m_look.hasFocus)
            option.state |= QStyle::State_HasFocus | QStyle::State_KeyboardFocusChange;
        if (part >= 0 && m_hovered == part)
            option.state |= QStyle::State_MouseOver;
        if (part >= 0 && m_down == part && m_isOnDown)
            option.state |= QStyle::State_Sunken;
    }
}

QAccessible::State Widget::state() const
{
    QAccessible::State state;
    state.disabled = isDisabled();
    state.focusable = !isDisabled();
    state.focused = hasFocus();
    state.pressed = isDown();
    state.hotTracked = m_hovered >= 0;
    return state;
}

QString Widget::spoken() const
{
    const QString own = text("aria-label");
    return own.isEmpty() ? text("label") : own;
}

QString plain(const QString &label)
{
    return QString(label).replace(QLatin1Char('&'), QLatin1String("&&"));
}

QIcon iconOf(const QString &names)
{
    const QStringList all = names.split(QLatin1Char(' '), Qt::SkipEmptyParts);
    for (const QString &name : all) {
        if (!name.startsWith(QLatin1String("fd:")))
            continue;
        const QIcon icon = QIcon::fromTheme(name.mid(3));
        if (!icon.isNull())
            return icon;
        if (name == QLatin1String("fd:window-close"))
            return QApplication::style()->standardIcon(QStyle::SP_TitleBarCloseButton);
        if (name == QLatin1String("fd:pan-end"))
            return QApplication::style()->standardIcon(QStyle::SP_ToolBarHorizontalExtensionButton);
    }
    return {};
}

QString written(double value)
{
    // As few digits as needed, and never with an exponent
    return QString::number(value == 0 ? 0 : value, 'f', QLocale::FloatingPointShortest);
}

std::vector<Option> optionsOf(const QString &lines)
{
    std::vector<Option> all;
    const QStringList each = lines.split(QLatin1Char('\n'), Qt::SkipEmptyParts);
    for (const QString &line : each) {
        const qsizetype at = line.indexOf(QLatin1Char('='));
        if (at < 0)
            all.push_back({line, line, line == QLatin1String("-")});
        else
            all.push_back({line.left(at), line.mid(at + 1), false});
    }
    return all;
}
