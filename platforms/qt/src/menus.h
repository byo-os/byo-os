// The menus of the platform: those that open next to something, and the menu bars of windows. See “Menus” in
// `platforms/WIDGETS.md`.
#pragma once

#include "scene.h"

#include <QObject>
#include <QPointer>

#include <map>

class Host;
class QMenu;
class QWidget;
class Window;
struct Action;

class Menus : public QObject {
    Q_OBJECT

public:
    explicit Menus(Host &host)
        : m_host(host)
    {
    }

    void apply(const std::vector<Menu> &changed, const std::vector<NodeId> &gone);

protected:
    bool eventFilter(QObject *object, QEvent *event) override;

private:
    struct Shown {
        /// A `QMenu` or `QMenuBar`. It belongs to the window, which can be gone first.
        QPointer<QWidget> widget;
        NodeId window = 0;
    };

    QMenu *make(QWidget &in);
    void setBar(const Menu &menu, Window &window);
    void setMenu(const Menu &menu, Window &window);
    void open(QMenu &menu, const Menu &look, Window &window);
    void closed(NodeId id);
    void remove(NodeId id);
    /// Have exactly these in it. What was there before stays, so a menu can be open meanwhile.
    void fill(QWidget &into, const std::vector<MenuItem> &items, bool showsKeys);
    void set(Action &action, QWidget &in, const MenuItem &item, bool showsKeys);

    Host &m_host;
    std::map<NodeId, Shown> m_all;
    /// The menu that is open, or 0
    NodeId m_open = 0;
    /// Where someone has pressed next to it
    std::optional<QPointF> m_pressed;
};
