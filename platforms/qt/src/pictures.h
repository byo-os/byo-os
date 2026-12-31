// The pictures of the engine, and copies of them in other colors and sizes
#pragma once

#include "scene.h"

#include <QCache>
#include <QHash>
#include <QPainter>

class Pictures {
public:
    Pictures();
    void add(ImageId id, const QImage &image) { m_all.insert(id, image); }
    void remove(ImageId id);
    void draw(QPainter &painter, const ImageLook &look);

private:
    struct Key {
        ImageId id;
        QRgb tint;
        QSize size;
        bool operator==(const Key &) const = default;
    };
    friend size_t qHash(const Key &key, size_t seed)
    {
        return qHashMulti(seed, key.id, key.tint, key.size.width(), key.size.height());
    }

    /// One in a color and size, if it isn't as it was given
    QImage changed(ImageId id, const QColor &tint, const QSize &size);

    QHash<ImageId, QImage> m_all;
    QCache<Key, QImage> m_changed;
};
