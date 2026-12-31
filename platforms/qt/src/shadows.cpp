#include "shadows.h"

#include <algorithm>
#include <cmath>

namespace {

constexpr int MOST = 16 << 20;
/// Softer ones are made smaller, and enlarged again. Nobody can see that, and it takes a lot less time.
constexpr double SOFTEST = 6;
/// What is farther away than this many deviations is too weak to be seen.
constexpr double REACH = 3;

struct Plane {
    int width, height;
    std::vector<float> values;
};

/// Blur the rows, and turn the plane by its diagonal. After doing it twice, it is blurred in both directions, and as before.
Plane blurRows(const Plane &from, const std::vector<float> &weights)
{
    const int reach = int(weights.size()) - 1;
    Plane to{from.height, from.width, std::vector<float>(from.values.size())};
    for (int y = 0; y < from.height; ++y) {
        const float *row = from.values.data() + size_t(y) * from.width;
        for (int x = 0; x < from.width; ++x) {
            float sum = row[x] * weights[0];
            for (int i = 1; i <= reach; ++i)
                sum += weights[i] * ((x >= i ? row[x - i] : 0) + (x + i < from.width ? row[x + i] : 0));
            to.values[size_t(x) * to.width + y] = sum;
        }
    }
    return to;
}

/// The shadow of a box of this size, with `margin` pixels around it. `deviation` is in pixels, too.
QImage render(const QSizeF &size, const Corners &corners, double deviation, int margin, const Rgba &color)
{
    const int width = int(std::ceil(size.width())) + 2 * margin, height = int(std::ceil(size.height())) + 2 * margin;
    QImage shape(width, height, QImage::Format_ARGB32_Premultiplied);
    shape.fill(0);
    {
        QPainter painter(&shape);
        painter.setRenderHint(QPainter::Antialiasing);
        painter.fillPath(roundedPath(QRectF(QPointF(margin, margin), size), corners), Qt::black);
    }
    Plane plane{width, height, std::vector<float>(size_t(width) * height)};
    for (int y = 0; y < height; ++y) {
        const auto *row = reinterpret_cast<const QRgb *>(shape.constScanLine(y));
        for (int x = 0; x < width; ++x)
            plane.values[size_t(y) * width + x] = qAlpha(row[x]) / 255.0f;
    }
    if (deviation > 0.05) {
        std::vector<float> weights;
        double sum = 0;
        for (int i = 0; i <= int(std::ceil(REACH * deviation)); ++i) {
            const double weight = std::exp(-0.5 * i * i / (deviation * deviation));
            weights.push_back(float(weight));
            sum += i == 0 ? weight : 2 * weight;
        }
        for (float &weight : weights)
            weight /= float(sum);
        plane = blurRows(blurRows(plane, weights), weights);
    }
    const bool isBlack = color.r <= 0 && color.g <= 0 && color.b <= 0;
    const QColor opaque = Rgba{color.r, color.g, color.b, 1}.color();
    for (int y = 0; y < height; ++y) {
        auto *row = reinterpret_cast<QRgb *>(shape.scanLine(y));
        for (int x = 0; x < width; ++x) {
            const float alpha = plane.values[size_t(y) * width + x] * color.a;
            const float drawn = isBlack ? asLight(alpha) : std::clamp(alpha, 0.0f, 1.0f);
            row[x] = qPremultiply(qRgba(opaque.red(), opaque.green(), opaque.blue(), qRound(drawn * 255)));
        }
    }
    return shape;
}

} // namespace

Shadows::Shadows()
    : m_images(MOST)
{
}

void Shadows::draw(QPainter &painter, const Shadow &shadow, const QRectF &box, const std::array<double, 4> &radii)
{
    const QRectF cast = box.translated(shadow.x, shadow.y)
                            .adjusted(-shadow.spread, -shadow.spread, shadow.spread, shadow.spread);
    if (cast.isEmpty() || shadow.color.isClear())
        return;
    const QTransform all = painter.deviceTransform();
    const double pixels = std::sqrt(std::abs(all.determinant()));
    if (pixels <= 0)
        return;
    double deviation = shadow.blur / 2 * pixels;
    // Pixels of the picture for each unit
    double scale = pixels;
    if (deviation > SOFTEST) {
        scale *= SOFTEST / deviation;
        deviation = SOFTEST;
    }

    std::array<double, 4> spread = radii;
    double corner = 0;
    for (double &r : spread) {
        // Sharp corners stay sharp.
        r = r > 0 ? std::max(r + shadow.spread, 0.0) : 0;
        r = std::min(r, std::min(cast.width(), cast.height()) / 2) * scale;
        corner = std::max(corner, r);
    }
    const int margin = int(std::ceil(REACH * deviation)) + 1;
    // Where nothing of the corners is left any more, a single line of pixels is enough for the rest.
    const int edge = int(std::ceil(corner)) + margin;
    const QSizeF size = cast.size() * scale;
    const bool cutsX = size.width() > 2 * edge + 1, cutsY = size.height() > 2 * edge + 1;
    const QSizeF own(cutsX ? 2 * edge + 1 : size.width(), cutsY ? 2 * edge + 1 : size.height());

    const auto step = [](double v) { return qint32(qRound(v * 10)); };
    const auto part = [](float v) { return qint32(qRound(v * 255)); };
    const Rgba &color = shadow.color;
    const Key key{{step(own.width()), step(own.height()), step(spread[0]), step(spread[1]), step(spread[2]),
                  step(spread[3]), step(deviation), part(color.r), part(color.g), part(color.b), part(color.a)}};
    QImage image;
    if (const QImage *known = m_images.object(key)) {
        image = *known;
    } else {
        image = render(own, corners(spread, own), deviation, margin, color);
        m_images.insert(key, new QImage(image), image.sizeInBytes());
    }

    // Three parts in each direction: where they begin in the picture, and on what is drawn
    struct Cuts {
        std::array<double, 4> from, to;
        int count;
    };
    const auto cuts = [&](bool isCut, double begin, double length, double pixelsOfImage) -> Cuts {
        const double start = begin - margin / scale;
        if (!isCut)
            return {{0, pixelsOfImage}, {start, start + pixelsOfImage / scale}, 1};
        const double fixed = (edge + margin) / scale, end = begin + length + margin / scale;
        return {{0, double(edge + margin), double(edge + margin + 1), pixelsOfImage}, {start, start + fixed, end - fixed, end}, 3};
    };
    const Cuts x = cuts(cutsX, cast.x(), cast.width(), image.width());
    const Cuts y = cuts(cutsY, cast.y(), cast.height(), image.height());
    painter.save();
    // Otherwise there are lines between the parts.
    painter.setRenderHint(QPainter::Antialiasing, false);
    painter.setRenderHint(QPainter::SmoothPixmapTransform);
    for (int row = 0; row < y.count; ++row) {
        for (int column = 0; column < x.count; ++column) {
            const QRectF from(QPointF(x.from[column], y.from[row]), QPointF(x.from[column + 1], y.from[row + 1]));
            const QRectF to(QPointF(x.to[column], y.to[row]), QPointF(x.to[column + 1], y.to[row + 1]));
            painter.drawImage(to, image, from);
        }
    }
    painter.restore();
}
