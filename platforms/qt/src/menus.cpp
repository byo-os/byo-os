#include "menus.h"

#include "host.h"
#include "window.h"

#include <QAction>
#include <QActionGroup>
#include <QCursor>
#include <QGuiApplication>
#include <QMenu>
#include <QMenuBar>
#include <QMouseEvent>
#include <QScreen>

#include <utility>

/// All that is in our menus
struct Action : QAction {
    Action(NodeId id, QObject *parent)
        : QAction(parent)
        , id(id)
    {
    }

    const NodeId id;
    /// The names of its icon
    QString iconNames;
    /// What the app says, whatever someone has pressed
    bool isOn = false;
};

namespace {

bool is(const Props &props, const char *flag)
{
    const QString value = props.value(QLatin1String(flag));
    return !value.isNull() && value != QLatin1String("false");
}

/// What comes after a tab would be at the right.
QString line(const QString &label)
{
    return plain(label).replace(QLatin1Char('\t'), QLatin1Char(' '));
}

/// It can be in the middle of something.
void dispose(QWidget *widget)
{
    widget->hide();
    widget->deleteLater();
}

} // namespace

void Menus::apply(const std::vector<Menu> &changed, const std::vector<NodeId> &gone)
{
    for (const NodeId id : gone)
        remove(id);
    for (const Menu &menu : changed) {
        Window *window = m_host.window(menu.window);
        if (!window)
            continue;
        if (menu.isBar)
            setBar(menu, *window);
        else
            setMenu(menu, *window);
    }
}

void Menus::remove(NodeId id)
{
    const auto it = m_all.find(id);
    if (it == m_all.end())
        return;
    const Shown shown = it->second;
    m_all.erase(it);
    // Nobody has to hear that it closes now.
    if (m_open == id)
        m_open = 0;
    if (!shown.widget)
        return;
    if (Window *window = m_host.window(shown.window); window && window->bar() == shown.widget)
        window->setBar(nullptr);
    dispose(shown.widget);
}

QMenu *Menus::make(QWidget &in)
{
    auto *menu = new QMenu(&in);
    // It may only be filled once it is open, and Wayland has no windows without a size.
    menu->setMinimumSize(48, 16);
    menu->installEventFilter(this);
    return menu;
}

void Menus::setBar(const Menu &menu, Window &window)
{
    if (const auto it = m_all.find(menu.id); it != m_all.end() && it->second.window != menu.window)
        remove(menu.id);
    Shown &shown = m_all[menu.id];
    auto *bar = qobject_cast<QMenuBar *>(shown.widget.data());
    if (!bar) {
        bar = new QMenuBar(&window);
        shown = {bar, menu.window};
    }
    // Desktops with one bar for all windows wouldn't put keys at the right.
    fill(*bar, menu.items, !bar->isNativeMenuBar());
    bar->setVisible(!menu.items.empty());
    window.setBar(bar);
}

void Menus::setMenu(const Menu &menu, Window &window)
{
    if (const auto it = m_all.find(menu.id); it != m_all.end()) {
        if (auto *old = qobject_cast<QMenu *>(it->second.widget.data()))
            fill(*old, menu.items, true);
        return;
    }
    QMenu *made = make(window);
    m_all[menu.id] = {made, menu.window};
    connect(made, &QMenu::aboutToHide, this, [this, id = menu.id] {
        // Qt only says after this what someone has chosen, which has to come first.
        QMetaObject::invokeMethod(this, [this, id] { closed(id); }, Qt::QueuedConnection);
    });
    fill(*made, menu.items, true);
    open(*made, menu, window);
}

void Menus::open(QMenu &menu, const Menu &look, Window &window)
{
    m_open = look.id;
    m_pressed.reset();
    window.menuOpens();

    QPoint at = QCursor::pos();
    if (!is(look.props, "at-pointer")) {
        const QPointF corner = look.at.topLeft() + QPointF(0, window.above());
        const QRect next(window.mapToGlobal(corner).toPoint(), look.at.size().toSize());
        at = next.topLeft();
        // Qt itself finds a place next to a point.
        if (!next.size().isNull()) {
            const QSize size = menu.sizeHint();
            const QScreen *screen = QGuiApplication::screenAt(next.center());
            const QRect all = (screen ? screen : window.screen())->availableGeometry();
            if (menu.isRightToLeft())
                at.setX(next.x() + next.width() - size.width());
            at.setY(next.y() + next.height());
            if (at.y() + size.height() > all.y() + all.height() && next.y() - size.height() >= all.y())
                at.setY(next.y() - size.height());
        }
    }
    // Pressing next to it only closes it. Otherwise, the button that it is from would open it again.
    menu.setAttribute(Qt::WA_NoMouseReplay);
    menu.popup(at);
    if (!menu.isVisible())
        closed(look.id);
}

void Menus::closed(NodeId id)
{
    if (m_open != id)
        return;
    m_open = 0;
    Props props;
    if (const auto at = std::exchange(m_pressed, {})) {
        props.insert(QStringLiteral("client-x"), QString::number(at->x(), 'f', 1));
        props.insert(QStringLiteral("client-y"), QString::number(at->y(), 'f', 1));
    }
    m_host.say(id, QStringLiteral("close"), props, false);
}

bool Menus::eventFilter(QObject *object, QEvent *event)
{
    // The menu that is in front gets all of these, wherever they are.
    const auto it = event->type() == QEvent::MouseButtonPress ? m_all.find(m_open) : m_all.end();
    const Window *window = it == m_all.end() ? nullptr : m_host.window(it->second.window);
    auto *menu = window ? qobject_cast<QMenu *>(it->second.widget.data()) : nullptr;
    if (!menu)
        return QObject::eventFilter(object, event);
    const QPointF global = static_cast<QMouseEvent *>(event)->globalPosition();
    QList<QMenu *> menus = menu->findChildren<QMenu *>();
    menus.append(menu);
    bool isInside = false;
    for (const QMenu *each : std::as_const(menus))
        isInside |= each->isVisible() && each->geometry().contains(global.toPoint());
    const QPointF at = window->toContent(window->mapFromGlobal(global));
    if (!isInside && QRectF(QPointF(), window->contentSize()).contains(at))
        m_pressed = at;
    return QObject::eventFilter(object, event);
}

void Menus::fill(QWidget &into, const std::vector<MenuItem> &items, bool showsKeys)
{
    QHash<NodeId, Action *> old;
    const QList<QAction *> before = into.actions();
    for (QAction *each : before) {
        auto *action = static_cast<Action *>(each);
        old.insert(action->id, action);
    }
    QList<Action *> now;
    for (const MenuItem &item : items) {
        Action *action = old.take(item.id);
        if (!action) {
            action = new Action(item.id, &into);
            connect(action, &QAction::triggered, this, [this, action] {
                // Qt has turned its mark over, but only the app knows whether it changes.
                if (action->isCheckable())
                    action->setChecked(action->isOn);
                m_host.say(action->id, QStringLiteral("press"), {}, false);
            });
        }
        set(*action, into, item, showsKeys);
        now.append(action);
    }
    for (Action *gone : std::as_const(old)) {
        into.removeAction(gone);
        if (QMenu *menu = gone->menu())
            dispose(menu);
        gone->deleteLater();
    }
    for (qsizetype i = 0; i < now.size(); ++i)
        if (QAction *there = into.actions().value(i); there != now[i])
            into.insertAction(there, now[i]);
}

void Menus::set(Action &action, QWidget &in, const MenuItem &item, bool showsKeys)
{
    const QString type = item.props.value(QStringLiteral("type"));
    action.setSeparator(type == QLatin1String("separator"));
    QString text = line(item.props.value(QStringLiteral("label")));
    // A real shortcut would take the keys away from the engine.
    if (const QString keys = item.props.value(QStringLiteral("shortcut")); showsKeys && !keys.isEmpty())
        text += QLatin1Char('\t') + line(keys);
    action.setText(text);
    action.setEnabled(!is(item.props, "disabled"));
    if (const QString names = item.props.value(QStringLiteral("icon")); names != action.iconNames) {
        action.iconNames = names;
        action.setIcon(iconOf(names));
    }

    const bool isRadio = type == QLatin1String("radio");
    action.isOn = is(item.props, "checked");
    action.setCheckable(isRadio || type == QLatin1String("checkbox") || action.isOn);
    // Styles draw another mark for those in a group. Each has its own, as the app says which of them are on.
    if (QActionGroup *group = action.actionGroup(); group && !isRadio) {
        action.setActionGroup(nullptr);
        delete group;
    } else if (!group && isRadio) {
        (new QActionGroup(&action))->addAction(&action);
    }
    action.setChecked(action.isOn);

    QMenu *menu = action.menu();
    const bool hasMenu = is(item.props, "submenu");
    if (hasMenu && !menu) {
        menu = make(in);
        connect(menu, &QMenu::aboutToShow, this,
                [this, id = item.id] { m_host.say(id, QStringLiteral("open-menu"), {}, false); });
        action.setMenu(menu);
    } else if (!hasMenu && menu) {
        action.setMenu(static_cast<QMenu *>(nullptr));
        dispose(std::exchange(menu, nullptr));
    }
    if (menu)
        fill(*menu, item.items, showsKeys);
}
