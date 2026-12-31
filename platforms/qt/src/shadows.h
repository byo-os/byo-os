// Soft shadows of boxes with round corners. Qt can only blur whole pictures, and only in a scene of its own.
#pragma once

#include "scene.h"

#include <QCache>
#include <QPainter>

class Shadows {
public:
    Shadows();
    /// Draw one below `box`, in the coordinates of the painter. What is below the box itself is drawn, too.
    void draw(QPainter &painter, const Shadow &shadow, const QRectF &box, const std::array<double, 4> &radii);

private:
    struct Key {
        /// The size of the picture, its corners and how soft it is, all in tenths of its pixels, then the color
        std::array<qint32, 11> all;
        bool operator==(const Key &) const = default;
    };
    friend size_t qHash(const Key &key, size_t seed) { return qHashRange(key.all.begin(), key.all.end(), seed); }

    QCache<Key, QImage> m_images;
};
