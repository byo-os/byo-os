#include "glyphs.h"

#include <QDebug>

#include <algorithm>
#include <array>
#include <cmath>

#include FT_MULTIPLE_MASTERS_H
#include FT_OUTLINE_H

namespace {

/// Bytes of pictures that are kept
constexpr int MOST_LETTERS = 24 << 20;
constexpr int MOST_SHAPES = 512;
/// Larger ones are drawn as shapes, which takes no space.
constexpr double LARGEST = 160;
constexpr int SHAPE = 1000;

/// How bright a color is, as light
double brightness(const QColor &color)
{
    const auto light = [](double v) { return std::pow(v, 2.2); };
    return 0.2126 * light(color.redF()) + 0.7152 * light(color.greenF()) + 0.0722 * light(color.blueF());
}

/// How much of a color a pixel gets at the edge of a letter. The compositor mixes them as light, so dark letters are a bit thinner,
/// and bright ones bolder. What is behind them is taken to be the opposite.
const std::array<quint8, 256> &coverage(const QColor &color)
{
    constexpr int STEPS = 8;
    static const auto tables = [] {
        std::array<std::array<quint8, 256>, STEPS + 1> all{};
        for (int step = 0; step <= STEPS; ++step) {
            const double text = double(step) / STEPS;
            const double behind = text > 0.4 ? 0 : 1;
            const double from = behind, to = std::pow(text, 1 / 2.2);
            for (int i = 0; i < 256; ++i) {
                const double share = i / 255.0;
                const double mixed = std::pow(share * text + (1 - share) * behind, 1 / 2.2);
                all[step][i] = std::clamp(qRound(255 * (mixed - from) / (to - from)), 0, 255);
            }
        }
        return all;
    }();
    return tables[std::clamp(qRound(brightness(color) * STEPS), 0, STEPS)];
}

QPointF point(const FT_Vector *at)
{
    return {at->x / 64.0, -at->y / 64.0};
}

QPainterPath pathOf(FT_Outline &outline)
{
    QPainterPath path;
    path.setFillRule(Qt::WindingFill);
    FT_Outline_Funcs funcs{};
    funcs.move_to = [](const FT_Vector *to, void *path) {
        static_cast<QPainterPath *>(path)->moveTo(point(to));
        return 0;
    };
    funcs.line_to = [](const FT_Vector *to, void *path) {
        static_cast<QPainterPath *>(path)->lineTo(point(to));
        return 0;
    };
    funcs.conic_to = [](const FT_Vector *control, const FT_Vector *to, void *path) {
        static_cast<QPainterPath *>(path)->quadTo(point(control), point(to));
        return 0;
    };
    funcs.cubic_to = [](const FT_Vector *one, const FT_Vector *two, const FT_Vector *to, void *path) {
        static_cast<QPainterPath *>(path)->cubicTo(point(one), point(two), point(to));
        return 0;
    };
    FT_Outline_Decompose(&outline, &funcs, &path);
    path.closeSubpath();
    return path;
}

void setAxes(FT_Library library, FT_Face face, const std::vector<std::pair<QByteArray, double>> &axes)
{
    FT_MM_Var *known = nullptr;
    if (axes.empty() || FT_Get_MM_Var(face, &known) != 0)
        return;
    std::vector<FT_Fixed> places;
    for (FT_UInt i = 0; i < known->num_axis; ++i) {
        const FT_Var_Axis &axis = known->axis[i];
        FT_Fixed place = axis.def;
        for (const auto &[tag, value] : axes) {
            if (tag.size() == 4 && FT_MAKE_TAG(uchar(tag[0]), uchar(tag[1]), uchar(tag[2]), uchar(tag[3])) == axis.tag)
                place = std::clamp<FT_Fixed>(std::lround(value * 65536), axis.minimum, axis.maximum);
        }
        places.push_back(place);
    }
    FT_Set_Var_Design_Coordinates(face, places.size(), places.data());
    FT_Done_MM_Var(library, known);
}

} // namespace

Glyphs::Glyphs()
    : m_letters(MOST_LETTERS)
    , m_shapes(MOST_SHAPES)
{
    if (FT_Init_FreeType(&m_library) != 0)
        qFatal("FreeType can't be started.");
}

Glyphs::~Glyphs()
{
    for (const Font &font : std::as_const(m_fonts))
        FT_Done_Face(font.face);
    FT_Done_FreeType(m_library);
}

void Glyphs::add(FontId id, const FontData &data)
{
    if (m_fonts.contains(id))
        return;
    Font font{data.bytes, nullptr};
    const auto *bytes = reinterpret_cast<const FT_Byte *>(font.bytes.constData());
    if (const FT_Error error = FT_New_Memory_Face(m_library, bytes, font.bytes.size(), data.index, &font.face)) {
        qWarning() << "A font can't be read, so its letters are missing. FreeType says:" << error;
        return;
    }
    setAxes(m_library, font.face, data.axes);
    m_fonts.insert(id, font);
}

const Glyphs::Letter *Glyphs::letter(const Key &key, const QColor &color)
{
    if (const Letter *known = m_letters.object(key))
        return known;
    const auto font = m_fonts.constFind(key.font);
    if (font == m_fonts.constEnd())
        return nullptr;
    auto made = std::make_unique<Letter>();
    FT_Face face = font->face;
    // Without hinting, as in the compositor: a letter has the same shape everywhere.
    if (FT_Set_Char_Size(face, key.size, key.size, 72, 72) == 0
        && FT_Load_Glyph(face, key.glyph, FT_LOAD_NO_HINTING | FT_LOAD_NO_BITMAP) == 0
        && face->glyph->format == FT_GLYPH_FORMAT_OUTLINE) {
        FT_Outline_Translate(&face->glyph->outline, key.shift * 16, 0);
        if (FT_Render_Glyph(face->glyph, FT_RENDER_MODE_NORMAL) == 0) {
            const FT_Bitmap &bitmap = face->glyph->bitmap;
            const auto &share = coverage(color);
            const int alpha = color.alpha();
            const QRgb opaque = color.rgb();
            QImage image(bitmap.width, bitmap.rows, QImage::Format_ARGB32_Premultiplied);
            for (int y = 0; y < image.height(); ++y) {
                const uchar *from = bitmap.buffer + qptrdiff(y) * bitmap.pitch;
                auto *to = reinterpret_cast<QRgb *>(image.scanLine(y));
                for (int x = 0; x < image.width(); ++x)
                    to[x] = qPremultiply((opaque & 0x00ffffff) | (uint(share[from[x]] * alpha / 255) << 24));
            }
            made->image = image;
            made->offset = {face->glyph->bitmap_left, -face->glyph->bitmap_top};
        }
    }
    const qsizetype cost = 64 + made->image.sizeInBytes();
    if (!m_letters.insert(key, made.release(), cost))
        return nullptr;
    return m_letters.object(key);
}

const QPainterPath *Glyphs::shape(const Shape &key)
{
    if (const QPainterPath *known = m_shapes.object(key))
        return known;
    const auto font = m_fonts.constFind(key.font);
    if (font == m_fonts.constEnd())
        return nullptr;
    auto made = std::make_unique<QPainterPath>();
    FT_Face face = font->face;
    if (FT_Set_Char_Size(face, SHAPE * 64, SHAPE * 64, 72, 72) == 0
        && FT_Load_Glyph(face, key.glyph, FT_LOAD_NO_HINTING | FT_LOAD_NO_BITMAP) == 0
        && face->glyph->format == FT_GLYPH_FORMAT_OUTLINE)
        *made = pathOf(face->glyph->outline);
    m_shapes.insert(key, made.release());
    return m_shapes.object(key);
}

void Glyphs::draw(QPainter &painter, const GlyphRun &run, const std::optional<Rgba> &other)
{
    const QColor color = other.value_or(run.color).color();
    const QTransform all = painter.deviceTransform();
    const double scale = all.m11();
    const bool isPlain = all.type() <= QTransform::TxScale && scale > 0 && qFuzzyCompare(scale, all.m22());
    if (color.alpha() == 0 || run.size <= 0)
        return;
    if (!isPlain || run.size * scale > LARGEST) {
        const double by = run.size / SHAPE;
        for (const Glyph &glyph : run.glyphs) {
            const QPainterPath *path = shape({run.font, glyph.index});
            if (!path || path->isEmpty())
                continue;
            painter.save();
            painter.translate(glyph.at);
            painter.scale(by, by);
            painter.fillPath(*path, color);
            painter.restore();
        }
        return;
    }
    // Each pixel of a letter is one of the screen.
    painter.save();
    const QTransform toDevice = painter.worldTransform().inverted() * all;
    painter.setWorldTransform(toDevice.inverted());
    painter.setRenderHint(QPainter::SmoothPixmapTransform, false);
    const QRectF clip = painter.clipBoundingRect();
    const qint32 size = qRound(run.size * scale * 64);
    for (const Glyph &glyph : run.glyphs) {
        const QPointF at = all.map(glyph.at);
        const double quarters = std::floor(at.x() * 4 + 0.5);
        const int x = std::floor(quarters / 4);
        const int y = std::floor(at.y() + 0.5);
        if (!clip.isEmpty() && !clip.intersects(QRectF(x - 2 * LARGEST, y - 2 * LARGEST, 4 * LARGEST, 4 * LARGEST)))
            continue;
        const Key key{run.font, glyph.index, size, quint8(quarters - 4.0 * x), color.rgba()};
        const Letter *drawn = letter(key, color);
        if (drawn && !drawn->image.isNull())
            painter.drawImage(QPoint(x, y) + drawn->offset, drawn->image);
    }
    painter.restore();
}
