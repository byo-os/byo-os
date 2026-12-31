// Draws elements with a `QPainter`.
#pragma once

#include "glyphs.h"
#include "pictures.h"
#include "shadows.h"
#include "tree.h"

#include <QRegion>

class Drawing {
public:
    Glyphs glyphs;
    Pictures pictures;

    /// Draw what of a window is in `dirty`, which is in its logical pixels. The painter begins at its corner.
    void draw(QPainter &painter, const Tree &tree, NodeId window, const QRegion &dirty);

private:
    /// What is drawn now
    struct Canvas {
        QPainter &painter;
        const Tree &tree;
        /// In pixels of the painter's device
        QRegion dirty;

        bool needs(const QRectF &rect) const;
        QRect onDevice(const QRectF &rect) const;
    };

    void element(Canvas &canvas, const Node &node);
    void content(Canvas &canvas, const Node &node);
    void children(Canvas &canvas, const Node &node);
    void box(QPainter &painter, const Element &element, const BoxLook &look);
    void outlines(QPainter &painter, const Element &element, const BoxLook &look);
    void text(QPainter &painter, const TextLook &look);
    void widget(QPainter &painter, const Node &node);
    /// Draw into a picture of its own, which is then put on what is there.
    template <typename Draw, typename Finish>
    void group(Canvas &canvas, const QRectF &bounds, double opacity, Draw draw, Finish finish);

    Shadows m_shadows;
};
