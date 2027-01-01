#include "access.h"

#include "host.h"
#include "widgets/widget.h"
#include "window.h"

#include <QAccessible>
#include <QAccessibleWidget>
#include <QHash>
#include <QSet>

#include <utility>

namespace {

/// An element, and which of its options, or -1 for all of it
using Which = std::pair<NodeId, int>;

/// Those that someone has asked for. Qt deletes them if it is told to.
QHash<Which, QAccessible::Id> &known()
{
    static QHash<Which, QAccessible::Id> all;
    return all;
}

QAccessibleInterface *accessOf(Host &host, NodeId id, int option = -1);

/// What it says that it is, in the words of ARIA. Texts and others that say nothing are only read.
QAccessible::Role roleOf(const Element &element)
{
    static const QHash<QString, QAccessible::Role> roles = {
        {"button", QAccessible::Button},           {"checkbox", QAccessible::CheckBox},
        {"combobox", QAccessible::ComboBox},       {"dialog", QAccessible::Dialog},
        {"group", QAccessible::Grouping},          {"heading", QAccessible::Heading},
        {"img", QAccessible::Graphic},             {"link", QAccessible::Link},
        {"list", QAccessible::List},               {"listbox", QAccessible::List},
        {"listitem", QAccessible::ListItem},       {"option", QAccessible::ListItem},
        {"progressbar", QAccessible::ProgressBar}, {"radio", QAccessible::RadioButton},
        {"radiogroup", QAccessible::Grouping},     {"scrollbar", QAccessible::ScrollBar},
        {"separator", QAccessible::Separator},     {"slider", QAccessible::Slider},
        {"spinbutton", QAccessible::SpinBox},      {"switch", QAccessible::CheckBox},
        {"tab", QAccessible::PageTab},             {"tablist", QAccessible::PageTabList},
        {"textbox", QAccessible::EditableText},    {"toolbar", QAccessible::ToolBar},
    };
    const bool isText = std::holds_alternative<TextLook>(element.look);
    return roles.value(element.aria.value("role"), isText ? QAccessible::StaticText : QAccessible::Grouping);
}

void addState(QAccessible::State &state, const QHash<QString, QString> &aria)
{
    const auto is = [&](const char *name) { return aria.value(name) == "true"; };
    state.readOnly = !aria.contains("role");
    state.disabled = is("aria-disabled");
    state.checkable = aria.contains("aria-checked");
    state.checked = is("aria-checked");
    state.checkStateMixed = aria.value("aria-checked") == "mixed";
    state.selectable = aria.contains("aria-selected");
    state.selected = is("aria-selected");
    state.hasPopup = aria.contains("aria-haspopup");
}

class ElementAccess : public QAccessibleInterface, public QAccessibleActionInterface, public QAccessibleValueInterface {
public:
    ElementAccess(Host &host, NodeId id, int option)
        : m_host(host)
        , m_id(id)
        , m_option(option)
    {
    }

    bool isValid() const override
    {
        if (!m_host.tree().find(m_id))
            return false;
        return m_option < 0 || (widget() && m_option < widget()->optionCount());
    }

    QObject *object() const override { return nullptr; }
    QWindow *window() const override
    {
        const Window *window = m_host.windowOf(m_id);
        return window ? window->windowHandle() : nullptr;
    }

    QAccessibleInterface *parent() const override
    {
        if (m_option >= 0)
            return accessOf(m_host, m_id);
        Window *window = m_host.windowOf(m_id);
        return window ? QAccessible::queryAccessibleInterface(window) : nullptr;
    }

    int childCount() const override { return m_option < 0 && widget() ? widget()->optionCount() : 0; }
    QAccessibleInterface *child(int i) const override
    {
        return i >= 0 && i < childCount() ? accessOf(m_host, m_id, i) : nullptr;
    }
    int indexOfChild(const QAccessibleInterface *child) const override
    {
        for (int i = 0; i < childCount(); ++i)
            if (this->child(i) == child)
                return i;
        return -1;
    }
    QAccessibleInterface *childAt(int x, int y) const override
    {
        for (int i = 0; i < childCount(); ++i)
            if (child(i)->rect().contains(x, y))
                return child(i);
        return nullptr;
    }

    QString text(QAccessible::Text kind) const override
    {
        if (!isValid())
            return {};
        const Widget *widget = this->widget();
        if (!widget) {
            const Element &element = m_host.tree().find(m_id)->element;
            const auto *text = std::get_if<TextLook>(&element.look);
            switch (kind) {
            case QAccessible::Name: return text ? text->content : element.aria.value("aria-label");
            case QAccessible::Value: return element.aria.value("aria-valuenow");
            default: return {};
            }
        }
        switch (kind) {
        case QAccessible::Name: return m_option < 0 ? widget->spoken() : widget->optionName(m_option);
        case QAccessible::Value: return m_option < 0 ? widget->spokenValue() : QString();
        case QAccessible::Description: {
            // Nobody wants to hear its name twice.
            const QString hint = m_option < 0 ? widget->tooltip() : QString();
            return hint == widget->spoken() ? QString() : hint;
        }
        default: return {};
        }
    }
    void setText(QAccessible::Text, const QString &) override {}

    QRect rect() const override
    {
        const auto [window, rect] = m_host.place(m_id);
        if (!window)
            return {};
        QRectF own = rect;
        if (m_option >= 0 && isValid())
            own = QRectF(widget()->optionRect(m_option)).translated(rect.topLeft());
        return QRect(window->mapToGlobal(own.topLeft().toPoint()), own.size().toSize());
    }

    QAccessible::Role role() const override
    {
        if (!widget())
            return isValid() ? roleOf(m_host.tree().find(m_id)->element) : QAccessible::NoRole;
        return m_option < 0 ? widget()->role() : QAccessible::RadioButton;
    }

    QAccessible::State state() const override
    {
        QAccessible::State state;
        if (!isValid()) {
            state.invalid = true;
            return state;
        }
        if (widget())
            state = widget()->state();
        else
            addState(state, m_host.tree().find(m_id)->element.aria);
        if (m_option >= 0) {
            state.checkable = true;
            state.checked = widget()->isOptionOn(m_option);
            // The group has the focus, and arrows choose something in it.
            state.focused = state.focused && state.checked;
        }
        if (m_host.tree().visible(m_id).isEmpty())
            state.offscreen = true;
        return state;
    }

    void *interface_cast(QAccessible::InterfaceType type) override
    {
        if (type == QAccessible::ActionInterface && !actionNames().isEmpty())
            return static_cast<QAccessibleActionInterface *>(this);
        if (type == QAccessible::ValueInterface && m_option < 0 && widget() && widget()->hasValue())
            return static_cast<QAccessibleValueInterface *>(this);
        return nullptr;
    }

    QStringList actionNames() const override
    {
        if (!isValid() || !widget() || widget()->state().disabled)
            return {};
        return m_option < 0 ? widget()->actions() : QStringList{pressAction()};
    }
    void doAction(const QString &name) override
    {
        if (!actionNames().contains(name))
            return;
        if (m_option < 0)
            widget()->act(name);
        else
            widget()->chooseOption(m_option);
    }
    QStringList keyBindingsForAction(const QString &) const override { return {}; }

    QVariant currentValue() const override { return widget() ? widget()->value() : 0.0; }
    void setCurrentValue(const QVariant &value) override
    {
        if (widget() && !widget()->state().disabled)
            widget()->setValue(value.toDouble());
    }
    QVariant maximumValue() const override { return widget() ? widget()->maximum() : 0.0; }
    QVariant minimumValue() const override { return widget() ? widget()->minimum() : 0.0; }
    QVariant minimumStepSize() const override { return widget() ? widget()->step() : 0.0; }

private:
    Widget *widget() const
    {
        Widget *widget = m_host.tree().widget(m_id);
        return widget && !widget->isOnlyLook() ? widget : nullptr;
    }

    Host &m_host;
    NodeId m_id;
    int m_option;
};

QAccessibleInterface *accessOf(Host &host, NodeId id, int option)
{
    const Which which(id, option);
    if (const auto it = known().constFind(which); it != known().constEnd())
        return QAccessible::accessibleInterface(*it);
    auto *made = new ElementAccess(host, id, option);
    known().insert(which, QAccessible::registerAccessibleInterface(made));
    return made;
}

class WindowAccess : public QAccessibleWidget {
public:
    explicit WindowAccess(Window *window)
        : QAccessibleWidget(window, QAccessible::Window)
        , m_window(window)
    {
    }

    int childCount() const override { return int(all().size()) + (bar() ? 1 : 0); }
    QAccessibleInterface *child(int i) const override
    {
        // The menu bar is the first one.
        if (QAccessibleInterface *bar = this->bar(); bar && i-- == 0)
            return bar;
        const auto ids = all();
        return i >= 0 && i < int(ids.size()) ? accessOf(m_window->host(), ids[i]) : nullptr;
    }
    int indexOfChild(const QAccessibleInterface *child) const override
    {
        const QAccessibleInterface *bar = this->bar();
        if (bar && child && bar->object() == child->object())
            return 0;
        const auto ids = all();
        for (int i = 0; i < int(ids.size()); ++i)
            if (accessOf(m_window->host(), ids[i]) == child)
                return i + (bar ? 1 : 0);
        return -1;
    }
    QAccessibleInterface *childAt(int x, int y) const override
    {
        if (QAccessibleInterface *bar = this->bar(); bar && bar->rect().contains(x, y))
            return bar;
        // Those in front come last.
        const auto ids = all();
        for (auto it = ids.rbegin(); it != ids.rend(); ++it) {
            QAccessibleInterface *child = accessOf(m_window->host(), *it);
            if (child->rect().contains(x, y) && !child->state().offscreen)
                return child;
        }
        return nullptr;
    }
    QAccessibleInterface *focusChild() const override
    {
        if (QAccessibleInterface *bar = this->bar(); bar && m_window->bar()->hasFocus())
            return bar;
        for (const NodeId id : all())
            if (const Widget *widget = m_window->host().tree().widget(id); widget && widget->state().focused)
                return accessOf(m_window->host(), id);
        return nullptr;
    }

private:
    /// Null if there is none in the window
    QAccessibleInterface *bar() const
    {
        return m_window->above() > 0 ? QAccessible::queryAccessibleInterface(m_window->bar()) : nullptr;
    }
    std::vector<NodeId> all() const { return m_window->host().tree().readable(m_window->id()); }

    Window *m_window;
};

QAccessibleInterface *make(const QString &, QObject *object)
{
    auto *window = qobject_cast<Window *>(object);
    return window ? new WindowAccess(window) : nullptr;
}

/// What was said about a widget the last time
struct Said {
    QAccessible::State state;
    double value = 0;
};

QHash<NodeId, Said> &said()
{
    static QHash<NodeId, Said> all;
    return all;
}

} // namespace

void installAccess()
{
    QAccessible::installFactory(make);
}

void forgetAccess()
{
    for (const QAccessible::Id id : std::as_const(known()))
        QAccessible::deleteAccessibleInterface(id);
    known().clear();
    said().clear();
}

void tellAccess(Host &host, const std::vector<NodeId> &widgets, const std::vector<NodeId> &removed)
{
    for (const NodeId id : removed)
        said().remove(id);
    if (!known().isEmpty() && !removed.empty()) {
        const QSet<NodeId> gone(removed.begin(), removed.end());
        for (auto it = known().begin(); it != known().end();) {
            if (gone.contains(it.key().first)) {
                QAccessible::deleteAccessibleInterface(*it);
                it = known().erase(it);
            } else {
                ++it;
            }
        }
    }
    if (!QAccessible::isActive())
        return;
    for (const NodeId id : widgets) {
        const Widget *widget = host.tree().widget(id);
        if (!widget)
            continue;
        const Said now{widget->state(), widget->hasValue() ? widget->value() : 0};
        const bool isNew = !said().contains(id);
        const Said before = said().value(id);
        said().insert(id, now);
        QAccessible::State changed;
        changed.checked = now.state.checked != before.state.checked;
        changed.checkStateMixed = now.state.checkStateMixed != before.state.checkStateMixed;
        changed.disabled = now.state.disabled != before.state.disabled;
        changed.selected = now.state.selected != before.state.selected;
        changed.expanded = now.state.expanded != before.state.expanded;
        changed.collapsed = now.state.collapsed != before.state.collapsed;
        if (!isNew
            && (changed.checked || changed.checkStateMixed || changed.disabled || changed.selected || changed.expanded
                || changed.collapsed)) {
            QAccessibleStateChangeEvent event(accessOf(host, id), changed);
            QAccessible::updateAccessibility(&event);
        }
        if (!isNew && widget->hasValue() && now.value != before.value) {
            QAccessibleValueChangeEvent event(accessOf(host, id), now.value);
            QAccessible::updateAccessibility(&event);
        }
        if (now.state.focused && !before.state.focused) {
            QAccessibleEvent event(accessOf(host, id), QAccessible::Focus);
            QAccessible::updateAccessibility(&event);
        }
    }
}
