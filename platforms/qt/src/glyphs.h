// Letters from the bytes of fonts. FreeType makes them, and not Qt: its fonts can't be told where they are on their axes before
// Qt 6.7, and ours are variable.
#pragma once

#include "scene.h"

#include <QCache>
#include <QHash>
#include <QPainter>

#include <ft2build.h>
#include FT_FREETYPE_H

class Glyphs {
public:
    Glyphs();
    ~Glyphs();
    Glyphs(const Glyphs &) = delete;
    Glyphs &operator=(const Glyphs &) = delete;

    void add(FontId id, const FontData &font);
    /// Draw letters in the coordinates of the painter. With `color`, all have that instead of their own, as in a shadow.
    void draw(QPainter &painter, const GlyphRun &run, const std::optional<Rgba> &color = {});

private:
    struct Font {
        /// The face reads from them.
        QByteArray bytes;
        FT_Face face = nullptr;
    };
    struct Key {
        FontId font;
        quint32 glyph;
        /// In 64ths of a physical pixel
        qint32 size;
        /// How many quarters of a pixel it is to the right
        quint8 shift;
        QRgb color;
        bool operator==(const Key &) const = default;
    };
    struct Letter {
        QImage image;
        /// From where it stands on the baseline, in physical pixels
        QPoint offset;
    };
    struct Shape {
        FontId font;
        quint32 glyph;
        bool operator==(const Shape &) const = default;
    };

    friend size_t qHash(const Key &key, size_t seed)
    {
        return qHashMulti(seed, key.font, key.glyph, key.size, key.shift, key.color);
    }
    friend size_t qHash(const Shape &key, size_t seed) { return qHashMulti(seed, key.font, key.glyph); }

    const Letter *letter(const Key &key, const QColor &color);
    /// As large as a font whose size is `SHAPE`
    const QPainterPath *shape(const Shape &key);

    FT_Library m_library = nullptr;
    QHash<FontId, Font> m_fonts;
    QCache<Key, Letter> m_letters;
    QCache<Shape, QPainterPath> m_shapes;
};
