#include "tree.h"

#include <QSet>

#include <algorithm>
#include <iterator>
#include <ranges>

namespace {

/// Whether those that are in both are in another order. All others are new or gone, and say so themselves.
bool isReordered(const std::vector<NodeId> &old, const std::vector<NodeId> &now)
{
    if (old == now)
        return false;
    const auto common = [](const std::vector<NodeId> &from, const std::vector<NodeId> &other) {
        const QSet<NodeId> there(other.begin(), other.end());
        std::vector<NodeId> both;
        std::ranges::copy_if(from, std::back_inserter(both), [&](NodeId id) { return there.contains(id); });
        return both;
    };
    return common(old, now) != common(now, old);
}

} // namespace

QHash<NodeId, QRectF> Tree::apply(std::vector<Element> &&changed, const std::vector<NodeId> &removed,
                                  WidgetHost &host)
{
    QHash<NodeId, QRectF> dirty;
    for (const NodeId id : removed)
        addDirty(dirty, id, false);
    QSet<NodeId> moved;
    for (const Element &now : changed) {
        const Node *old = find(now.id);
        if (!old)
            continue;
        const bool isMoved = !old->element.isSamePlace(now) || isReordered(old->element.children, now.children);
        if (isMoved)
            moved.insert(now.id);
        addDirty(dirty, now.id, isMoved);
    }

    for (const NodeId id : removed)
        m_nodes.erase(id);
    std::vector<NodeId> ids;
    ids.reserve(changed.size());
    for (Element &now : changed) {
        ids.push_back(now.id);
        Node &node = m_nodes[now.id];
        if (const auto *look = std::get_if<WidgetLook>(&now.look)) {
            if (!node.widget || !node.widget->canBe(*look))
                node.widget = Widget::make(*look, now.id, &host);
            if (node.widget)
                node.widget->set(*look, now.rect.size());
        } else {
            node.widget.reset();
        }
        node.extent = now.extent();
        node.element = std::move(now);
    }
    for (const NodeId id : ids) {
        addDirty(dirty, id, moved.contains(id));
        // A widget draws something where this is.
        const Element &e = m_nodes.at(id).element;
        if (!e.slot.isEmpty() && e.parent && widget(*e.parent))
            addDirty(dirty, *e.parent, false);
    }
    return dirty;
}

const Node *Tree::find(NodeId id) const
{
    const auto it = m_nodes.find(id);
    return it == m_nodes.end() ? nullptr : &it->second;
}

Widget *Tree::widget(NodeId id) const
{
    const Node *node = find(id);
    return node ? node->widget.get() : nullptr;
}

void Tree::key(const QString &key)
{
    for (const auto &[id, node] : m_nodes) {
        if (node.widget && node.widget->state().focused) {
            node.widget->key(key);
            return;
        }
    }
}

std::optional<Place> Tree::place(NodeId id) const
{
    std::vector<const Node *> way;
    for (const Node *node = find(id);; node = find(*node->element.parent)) {
        // Something it is in isn't there any more.
        if (!node)
            return {};
        way.push_back(node);
        if (!node->element.parent)
            break;
    }
    Place place{way.back()->element.id, {}, way.back()->element.box()};
    // A window begins at its corner, whatever its own place says.
    for (auto it = way.rbegin() + 1; it != way.rend(); ++it) {
        const Element &outer = (*std::prev(it))->element;
        if (outer.clipsX || outer.clipsY)
            place.clip &= place.toWindow.mapRect(outer.childrenClip());
        place.toWindow = (*it)->element.toParent() * place.toWindow;
    }
    return place;
}

QRectF Tree::visible(NodeId id) const
{
    const Node *node = find(id);
    const auto at = place(id);
    if (!node || !at)
        return {};
    return at->toWindow.mapRect(node->element.box()) & at->clip;
}

QRectF Tree::whole(const Node &node, const QTransform &toWindow, const QRectF &clip) const
{
    QRectF all = toWindow.mapRect(node.extent) & clip;
    const Element &e = node.element;
    QRectF inner = clip;
    if (e.clipsX || e.clipsY)
        inner &= toWindow.mapRect(e.childrenClip());
    if (inner.isEmpty())
        return all;
    for (const NodeId id : e.children)
        if (const Node *child = find(id))
            all |= whole(*child, child->element.toParent() * toWindow, inner);
    return all;
}

void Tree::addDirty(QHash<NodeId, QRectF> &dirty, NodeId id, bool withChildren) const
{
    const Node *node = find(id);
    const auto at = place(id);
    if (!node || !at)
        return;
    const QRectF drawn = withChildren ? whole(*node, at->toWindow, at->clip)
                                      : at->toWindow.mapRect(node->extent) & at->clip;
    if (!drawn.isEmpty())
        dirty[at->window] |= drawn;
}

std::optional<NodeId> Tree::hit(NodeId window, QPointF at) const
{
    const Node *node = find(window);
    return node ? hit(*node, at) : std::nullopt;
}

std::optional<NodeId> Tree::hit(const Node &node, QPointF at) const
{
    const Element &e = node.element;
    if (e.childrenClip().contains(at)) {
        for (const NodeId id : e.children | std::views::reverse) {
            const Node *child = find(id);
            if (!child)
                continue;
            bool canTurnBack = false;
            const QTransform inside = child->element.toParent().inverted(&canTurnBack);
            if (!canTurnBack)
                continue;
            if (const auto found = hit(*child, inside.map(at)))
                return found;
        }
    }
    const bool isThere = e.hasName || !std::holds_alternative<std::monostate>(e.look);
    if (isThere && !e.isInert && e.box().contains(at))
        return e.id;
    return {};
}

Widget *Tree::behind(NodeId window, QPointF at) const
{
    for (std::optional<NodeId> id = hit(window, at); id;) {
        const Node *node = find(*id);
        if (!node)
            return nullptr;
        if (node->widget && node->widget->isBehind())
            return node->widget.get();
        id = node->element.parent;
    }
    return nullptr;
}

std::optional<Room> Tree::room(NodeId id, const QString &slot) const
{
    const Node *node = find(id);
    if (!node)
        return {};
    for (const NodeId each : node->element.children)
        if (const Node *child = find(each); child && child->element.slot == slot)
            return Room{child->element.rect, child->element.children.empty()};
    return {};
}

std::vector<NodeId> Tree::readable(NodeId window) const
{
    std::vector<NodeId> all;
    if (const Node *node = find(window))
        readable(*node, all);
    return all;
}

void Tree::readable(const Node &node, std::vector<NodeId> &all) const
{
    const Element &e = node.element;
    if (!e.isInert) {
        const auto *text = std::get_if<TextLook>(&e.look);
        if (node.widget || e.aria.contains("role") || (text && !text->content.trimmed().isEmpty()))
            all.push_back(e.id);
    }
    for (const NodeId id : e.children)
        if (const Node *child = find(id))
            readable(*child, all);
}

void Tree::forEachWidget(const std::function<void(Widget &)> &run) const
{
    for (const auto &[id, node] : m_nodes)
        if (node.widget)
            run(*node.widget);
}
