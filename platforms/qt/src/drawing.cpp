#include "drawing.h"

#include "lines.h"

#include <algorithm>
#include <cmath>

namespace {

/// More than any window is large
constexpr double FAR = 1e5;

QBrush brushOf(const Gradient &gradient)
{
    // Colors with a place outside of 0 to 1 are only possible if the shape is longer.
    double first = 0, last = 1;
    for (const auto &[at, color] : gradient.stops) {
        first = gradient.isRadial ? 0 : std::min(first, at);
        last = std::max(last, at);
    }
    QGradientStops stops;
    double before = -1;
    for (const auto &[at, color] : gradient.stops) {
        double place = std::clamp((at - first) / (last - first), 0.0, 1.0);
        // Qt only keeps the last of several at one place, but a hard edge has two.
        if (place <= before)
            place = std::min(before + 1e-5, 1.0);
        before = place;
        stops.append({place, color.color()});
    }
    const auto finish = [&](auto shape, const QTransform &turn) {
        shape.setStops(stops);
        shape.setSpread(gradient.repeats ? QGradient::RepeatSpread : QGradient::PadSpread);
        QBrush brush(shape);
        brush.setTransform(turn);
        return brush;
    };
    if (gradient.isRadial) {
        // An ellipse is a circle that is stretched.
        const double x = std::max(gradient.to.x() * last, 0.001), y = std::max(gradient.to.y() * last, 0.001);
        const QTransform stretch = QTransform::fromScale(1, y / x) * QTransform::fromTranslate(gradient.from.x(), gradient.from.y());
        return finish(QRadialGradient(QPointF(), x), stretch);
    }
    const QPointF way = gradient.to - gradient.from;
    return finish(QLinearGradient(gradient.from + way * first, gradient.from + way * last), {});
}

void mark(QPainter &painter, const Mark &mark)
{
    if (mark.color.isClear() || mark.rect.isEmpty())
        return;
    const double r = mark.radius;
    if (r > 0)
        painter.fillPath(roundedPath(mark.rect, corners({r, r, r, r}, mark.rect.size())), mark.color.color());
    else
        painter.fillRect(mark.rect, mark.color.color());
}

bool isRound(const Element &e)
{
    return std::ranges::any_of(e.radii, [](double r) { return r > 0; });
}

} // namespace

QRect Drawing::Canvas::onDevice(const QRectF &rect) const
{
    const QRectF all = painter.deviceTransform().mapRect(rect);
    const QRectF most(-FAR, -FAR, 2 * FAR, 2 * FAR);
    return (all & most).toAlignedRect();
}

bool Drawing::Canvas::needs(const QRectF &rect) const
{
    return !rect.isEmpty() && dirty.intersects(onDevice(rect));
}

void Drawing::draw(QPainter &painter, const Tree &tree, NodeId window, const QRegion &dirty)
{
    const Node *node = tree.find(window);
    if (!node)
        return;
    painter.save();
    painter.setRenderHints(QPainter::Antialiasing | QPainter::SmoothPixmapTransform);
    QRegion pixels;
    Canvas canvas{painter, tree, {}};
    for (const QRect &rect : dirty)
        pixels += canvas.onDevice(rect);
    canvas.dirty = pixels;
    // A window begins at its corner, whatever its own place says.
    content(canvas, *node);
    painter.restore();
}

void Drawing::element(Canvas &canvas, const Node &node)
{
    const Element &e = node.element;
    if (e.opacity <= 0)
        return;
    QPainter &painter = canvas.painter;
    painter.save();
    painter.setTransform(e.toParent(), true);
    // Single letters don't overlap, so they don't need a group. Neither does what has nothing in it.
    const auto *text = std::get_if<TextLook>(&e.look);
    const bool isSimple = e.children.empty() && text && text->above.empty() && text->below.empty() && !text->shadow;
    if (e.opacity >= 1) {
        content(canvas, node);
    } else if (isSimple) {
        painter.setOpacity(painter.opacity() * e.opacity);
        content(canvas, node);
    } else {
        const QRectF bounds = e.clipsX && e.clipsY ? node.extent | e.box() : QRectF(-FAR, -FAR, 2 * FAR, 2 * FAR);
        group(canvas, bounds, e.opacity, [&](Canvas &inner) { content(inner, node); }, [](QPainter &) {});
    }
    painter.restore();
}

void Drawing::content(Canvas &canvas, const Node &node)
{
    const Element &e = node.element;
    QPainter &painter = canvas.painter;
    const auto *look = std::get_if<BoxLook>(&e.look);
    const bool isSeen = canvas.needs(node.extent);
    if (isSeen) {
        if (look)
            box(painter, e, *look);
        else if (const auto *look = std::get_if<TextLook>(&e.look))
            text(painter, *look);
        else if (node.widget)
            widget(painter, node);
    }
    children(canvas, node);
    if (look && isSeen)
        outlines(painter, e, *look);
}

void Drawing::children(Canvas &canvas, const Node &node)
{
    const Element &e = node.element;
    if (e.children.empty())
        return;
    const auto all = [&](Canvas &on) {
        for (const NodeId id : e.children)
            if (const Node *child = on.tree.find(id))
                element(on, *child);
    };
    if (!e.clipsX && !e.clipsY) {
        all(canvas);
        return;
    }
    const QRectF inside = e.childrenClip();
    if (!canvas.needs(inside))
        return;
    QPainter &painter = canvas.painter;
    painter.save();
    painter.setClipRect(inside, Qt::IntersectClip);
    bool isCutRound = false;
    Corners inner;
    if (e.hasRoundClip()) {
        const auto *look = std::get_if<BoxLook>(&e.look);
        inner = innerCorners(corners(e.radii, e.rect.size()), look ? look->border : std::array<double, 4>{});
        // Clips of painters have hard edges, so round ones need a picture. Mostly, no corner has to be drawn again.
        const std::array<QRectF, 4> each{
            QRectF(inside.topLeft(), inner[0]),
            QRectF(inside.topRight() - QPointF(inner[1].width(), 0), inner[1]),
            QRectF(inside.bottomRight() - QPointF(inner[2].width(), inner[2].height()), inner[2]),
            QRectF(inside.bottomLeft() - QPointF(0, inner[3].height()), inner[3]),
        };
        isCutRound = std::ranges::any_of(each, [&](const QRectF &r) { return canvas.needs(r); });
    }
    if (isCutRound) {
        group(canvas, inside, 1, all, [&](QPainter &on) {
            QPainterPath outside;
            outside.addRect(inside.adjusted(-2, -2, 2, 2));
            outside.addPath(roundedPath(inside, inner));
            on.setCompositionMode(QPainter::CompositionMode_DestinationOut);
            on.fillPath(outside, Qt::black);
        });
    } else {
        all(canvas);
    }
    painter.restore();
}

template <typename Draw, typename Finish>
void Drawing::group(Canvas &canvas, const QRectF &bounds, double opacity, Draw draw, Finish finish)
{
    QPainter &painter = canvas.painter;
    QRect pixels = canvas.onDevice(bounds) & canvas.dirty.boundingRect();
    if (painter.hasClipping())
        pixels &= canvas.onDevice(painter.clipBoundingRect());
    if (pixels.isEmpty())
        return;
    const QTransform all = painter.deviceTransform();
    const double ratio = painter.device()->devicePixelRatioF();

    QImage picture(pixels.size(), QImage::Format_ARGB32_Premultiplied);
    picture.setDevicePixelRatio(ratio);
    picture.fill(0);
    {
        QPainter own(&picture);
        own.setRenderHints(painter.renderHints());
        // The painter multiplies with the ratio by itself.
        own.setWorldTransform(all * QTransform::fromTranslate(-pixels.x(), -pixels.y()) * QTransform::fromScale(1 / ratio, 1 / ratio));
        Canvas inner{own, canvas.tree, canvas.dirty.translated(-pixels.topLeft())};
        own.save();
        draw(inner);
        own.restore();
        finish(own);
    }
    picture.setDevicePixelRatio(1);
    painter.save();
    // Each of its pixels is one of the device.
    const QTransform toDevice = painter.worldTransform().inverted() * all;
    painter.setWorldTransform(toDevice.inverted());
    painter.setRenderHint(QPainter::SmoothPixmapTransform, false);
    painter.setOpacity(painter.opacity() * opacity);
    painter.drawImage(pixels.topLeft(), picture);
    painter.restore();
}

void Drawing::box(QPainter &painter, const Element &e, const BoxLook &look)
{
    const QRectF rect = e.box();
    const bool hasCorners = isRound(e);
    const Corners round = corners(e.radii, rect.size());
    const QPainterPath path = hasCorners ? roundedPath(rect, round) : QPainterPath();
    if (!look.shadows.empty()) {
        painter.save();
        if (look.background.a < 1) {
            // One could see it through the box, where there is none.
            QPainterPath around;
            around.addRect(e.extent().adjusted(-1, -1, 1, 1));
            if (hasCorners)
                around.addPath(path);
            else
                around.addRect(rect);
            painter.setClipPath(around, Qt::IntersectClip);
        }
        // The first one is in front.
        for (auto it = look.shadows.rbegin(); it != look.shadows.rend(); ++it)
            m_shadows.draw(painter, *it, rect, e.radii);
        painter.restore();
    }
    const auto fill = [&](const QBrush &brush) {
        if (hasCorners)
            painter.fillPath(path, brush);
        else
            painter.fillRect(rect, brush);
    };
    if (!look.background.isClear())
        fill(look.background.color());
    for (const Gradient &gradient : look.gradients)
        if (!gradient.stops.empty())
            fill(brushOf(gradient));
    if (look.image)
        pictures.draw(painter, *look.image);
    drawRings(painter, rect, e.radii, look);
    drawBorder(painter, rect, round, look);
}

void Drawing::outlines(QPainter &painter, const Element &e, const BoxLook &look)
{
    for (const Outline &line : look.outlines)
        drawOutline(painter, e.box(), e.radii, line);
}

void Drawing::text(QPainter &painter, const TextLook &look)
{
    for (const Mark &each : look.below)
        mark(painter, each);
    if (look.shadow) {
        painter.save();
        painter.translate(look.shadow->first);
        for (const GlyphRun &run : look.runs)
            glyphs.draw(painter, run, look.shadow->second);
        painter.restore();
    }
    for (const GlyphRun &run : look.runs)
        glyphs.draw(painter, run);
    for (const ImageLook &picture : look.pictures)
        pictures.draw(painter, picture);
    for (const Mark &each : look.above)
        mark(painter, each);
}

void Drawing::widget(QPainter &painter, const Node &node)
{
    painter.save();
    const QTransform all = painter.deviceTransform();
    if (all.type() <= QTransform::TxScale) {
        // Styles draw lines at whole numbers, which have to be whole pixels, too.
        const QPointF off(std::round(all.dx()) - all.dx(), std::round(all.dy()) - all.dy());
        painter.translate(off.x() / all.m11(), off.y() / all.m22());
    }
    painter.setRenderHint(QPainter::Antialiasing, false);
    node.widget->draw(painter);
    painter.restore();
}
