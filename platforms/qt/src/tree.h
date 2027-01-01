// All elements that there are, where they are, and what has to be drawn again.
#pragma once

#include "scene.h"
#include "widgets/widget.h"

#include <QHash>

#include <functional>
#include <memory>
#include <unordered_map>

struct Node {
    Element element;
    /// See `Element::extent`
    QRectF extent;
    /// Only for those that are widgets
    std::unique_ptr<Widget> widget;
};

/// Where something is in its window
struct Place {
    NodeId window = 0;
    QTransform toWindow;
    /// What those that it is in don't cut off
    QRectF clip;
};

class Tree {
public:
    /// Take in what is new. Returns what of which window has to be drawn again.
    QHash<NodeId, QRectF> apply(std::vector<Element> &&changed, const std::vector<NodeId> &removed,
                                WidgetHost &host);

    const Node *find(NodeId id) const;
    /// A key that nobody had a use for goes to the widget with the focus.
    void key(const QString &key);
    Widget *widget(NodeId id) const;
    std::optional<Place> place(NodeId id) const;
    /// What one sees of an element, in its window
    QRectF visible(NodeId id) const;
    /// What is at a point of a window
    std::optional<NodeId> hit(NodeId window, QPointF at) const;
    /// The closest widget below a point that is only behind what is in it, or null
    Widget *behind(NodeId window, QPointF at) const;
    /// What is directly in a widget with this `slot`
    std::optional<Room> room(NodeId id, const QString &slot) const;
    /// Those in a window that say something to screen readers, in their order
    std::vector<NodeId> readable(NodeId window) const;
    void forEachWidget(const std::function<void(Widget &)> &run) const;

private:
    QRectF whole(const Node &node, const QTransform &toWindow, const QRectF &clip) const;
    void addDirty(QHash<NodeId, QRectF> &dirty, NodeId id, bool withChildren) const;
    std::optional<NodeId> hit(const Node &node, QPointF at) const;
    void readable(const Node &node, std::vector<NodeId> &all) const;

    std::unordered_map<NodeId, Node> m_nodes;
};
