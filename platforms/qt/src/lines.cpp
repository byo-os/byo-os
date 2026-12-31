#include "lines.h"

#include <algorithm>
#include <cmath>

namespace {

/// What is between two boxes. The inner one goes the other way around, so that where edges of both are at the same place, what they
/// cover of a pixel is exactly nothing. With the usual rule, one would see a faint line there.
QPainterPath between(const QRectF &outer, const Corners &outerCorners, const QRectF &inner, const Corners &innerCorners)
{
    QPainterPath path = roundedPath(outer, outerCorners);
    path.addPath(roundedPath(inner, innerCorners).toReversed());
    path.setFillRule(Qt::WindingFill);
    return path;
}

QPainterPath polygon(const QPolygonF &points)
{
    QPainterPath path;
    path.addPolygon(points);
    path.closeSubpath();
    return path;
}

QRectF smaller(const QRectF &rect, double by)
{
    return rect.adjusted(by, by, -by, -by);
}

/// Those of a box that is larger by this much. Sharp ones stay sharp.
Corners larger(const std::array<double, 4> &radii, double by, const QSizeF &size)
{
    std::array<double, 4> all = radii;
    for (double &r : all)
        r = r > 0 ? std::max(r + by, 0.0) : 0;
    return corners(all, size);
}

} // namespace

Corners innerCorners(const Corners &outer, const std::array<double, 4> &border)
{
    const auto &[top, right, bottom, left] = border;
    const auto less = [](const QSizeF &corner, double x, double y) {
        return QSizeF(std::max(corner.width() - x, 0.0), std::max(corner.height() - y, 0.0));
    };
    return {less(outer[0], left, top), less(outer[1], right, top), less(outer[2], right, bottom), less(outer[3], left, bottom)};
}

void drawBorder(QPainter &painter, const QRectF &box, const Corners &corners, const BoxLook &look)
{
    const auto &[top, right, bottom, left] = look.border;
    if (top <= 0 && right <= 0 && bottom <= 0 && left <= 0)
        return;
    const QRectF inner = box.adjusted(left, top, -right, -bottom);
    const QPainterPath all = between(box, corners, inner, innerCorners(corners, look.border));
    std::optional<Rgba> same;
    bool isSame = true;
    for (int side = 0; side < 4; ++side) {
        if (look.border[side] <= 0)
            continue;
        isSame &= !same || *same == look.borderColors[side];
        same = look.borderColors[side];
    }
    if (isSame) {
        painter.fillPath(all, same->color());
        return;
    }
    // Sides meet on a line from the outer to the inner corner, which goes on to the middle where corners are round.
    const double reach = std::min(box.width(), box.height()) / 2;
    const auto toMiddle = [&](const QPointF &from, const QPointF &to) {
        const QPointF way = to - from;
        const double most = std::max(std::abs(way.x()), std::abs(way.y()));
        return most > 0 ? from + way * (reach / most) : from;
    };
    const QPointF tl = toMiddle(box.topLeft(), inner.topLeft()), tr = toMiddle(box.topRight(), inner.topRight()),
                  br = toMiddle(box.bottomRight(), inner.bottomRight()), bl = toMiddle(box.bottomLeft(), inner.bottomLeft());
    const std::array<QPolygonF, 4> sides{
        QPolygonF({box.topLeft(), box.topRight(), tr, tl}),
        QPolygonF({box.topRight(), box.bottomRight(), br, tr}),
        QPolygonF({box.bottomRight(), box.bottomLeft(), bl, br}),
        QPolygonF({box.bottomLeft(), box.topLeft(), tl, bl}),
    };
    for (int side = 0; side < 4; ++side)
        if (look.border[side] > 0 && !look.borderColors[side].isClear())
            painter.fillPath(all.intersected(polygon(sides[side])), look.borderColors[side].color());
}

void drawOutline(QPainter &painter, const QRectF &box, const std::array<double, 4> &radii, const Outline &line)
{
    if (line.width <= 0 || line.color.isClear())
        return;
    const double by = line.isInside ? -line.width : line.width;
    const QRectF other = smaller(box, -by);
    const Corners own = corners(radii, box.size()), others = larger(radii, by, other.size());
    painter.fillPath(line.isInside ? between(box, own, other, others) : between(other, others, box, own), line.color.color());
}

namespace {

/// Every other pixel, from the corner on
void drawDots(QPainter &painter, const QRectF &rect, const QPointF &corner, double unit, const QColor &start, const QColor &end)
{
    const int columns = qRound(rect.width() / unit), rows = qRound(rect.height() / unit);
    const int x0 = qRound((rect.x() - corner.x()) / unit), y0 = qRound((rect.y() - corner.y()) / unit);
    const auto dot = [&](int x, int y, const QColor &color) {
        if ((x0 + x + y0 + y) % 2 == 0)
            painter.fillRect(QRectF(rect.x() + x * unit, rect.y() + y * unit, unit, unit), color);
    };
    for (int x = 0; x + 1 < columns; ++x)
        dot(x, 0, start);
    for (int y = 1; y + 1 < rows; ++y)
        dot(0, y, start);
    for (int x = 0; x < columns; ++x)
        dot(x, rows - 1, end);
    for (int y = 0; y + 1 < rows; ++y)
        dot(columns - 1, y, end);
}

} // namespace

void drawRings(QPainter &painter, const QRectF &box, const std::array<double, 4> &radii, const BoxLook &look)
{
    if (look.rings.empty())
        return;
    // As many whole pixels as there are for a logical one
    const double pixels = std::sqrt(std::abs(painter.deviceTransform().determinant()));
    if (pixels <= 0)
        return;
    const double unit = std::max(std::round(pixels), 1.0) / pixels;
    // They are inside of a border, unless that is a frame, which has them at its outside. See `edges.wgsl`.
    const double most = std::min(double(look.rings.size()), 2.5) * unit;
    const bool isFrame = std::ranges::any_of(look.border, [&](double w) { return w > 2.5 * unit; });
    std::array<double, 4> border = look.border;
    for (double &width : border)
        width = isFrame || width > most ? 0 : width;
    const auto &[top, right, bottom, left] = border;
    const QRectF all = box.adjusted(left, top, -right, -bottom);
    const Corners round = innerCorners(corners(radii, box.size()), border);
    const bool hasCorners = std::ranges::any_of(round, [](const QSizeF &c) { return !c.isEmpty(); });

    for (size_t i = 0; i < look.rings.size(); ++i) {
        const Ring &ring = look.rings[i];
        const double by = double(i) * unit;
        const QRectF outer = smaller(all, by), inner = smaller(outer, unit);
        if (outer.width() < unit || outer.height() < unit)
            return;
        const QColor start = ring.start.color(), end = ring.end.color();
        if (ring.isDotted) {
            drawDots(painter, outer, all.topLeft(), unit, start, end);
        } else if (!hasCorners) {
            // Where two sides meet, the pixel belongs to the end.
            painter.fillRect(QRectF(outer.x(), outer.y(), outer.width() - unit, unit), start);
            painter.fillRect(QRectF(outer.x(), outer.y() + unit, unit, outer.height() - 2 * unit), start);
            painter.fillRect(QRectF(outer.x(), outer.bottom() - unit, outer.width(), unit), end);
            painter.fillRect(QRectF(outer.right() - unit, outer.y(), unit, outer.height() - unit), end);
        } else {
            const auto inset = [&](double more) { return innerCorners(round, {more, more, more, more}); };
            const QPainterPath line = between(outer, inset(by), inner, inset(by + unit));
            if (ring.start == ring.end) {
                painter.fillPath(line, start);
                continue;
            }
            const double half = std::min(outer.width(), outer.height()) / 2;
            const QPointF one = outer.topRight() + QPointF(-half, half), other = outer.bottomLeft() + QPointF(half, -half);
            const QPainterPath first = polygon({outer.topLeft(), outer.topRight(), one, other, outer.bottomLeft()});
            const QPainterPath last = polygon({outer.bottomRight(), outer.topRight(), one, other, outer.bottomLeft()});
            painter.fillPath(line.intersected(first), start);
            painter.fillPath(line.intersected(last), end);
        }
    }
}
