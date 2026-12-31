#include "pictures.h"

#include <cmath>

namespace {

constexpr int MOST = 32 << 20;

QImage tinted(const QImage &image, const QColor &tint)
{
    QImage all = image;
    const uint alpha = tint.alpha();
    // The colors of pixels are multiplied with their alpha already.
    const uint red = tint.red() * alpha, green = tint.green() * alpha, blue = tint.blue() * alpha;
    const auto times = [](uint value, uint by) { return (value * by + 32512) / 65025; };
    for (int y = 0; y < all.height(); ++y) {
        auto *row = reinterpret_cast<QRgb *>(all.scanLine(y));
        for (int x = 0; x < all.width(); ++x) {
            const QRgb p = row[x];
            row[x] = qRgba(times(qRed(p), red), times(qGreen(p), green), times(qBlue(p), blue), times(qAlpha(p), alpha * 255));
        }
    }
    return all;
}

} // namespace

Pictures::Pictures()
    : m_changed(MOST)
{
}

void Pictures::remove(ImageId id)
{
    m_all.remove(id);
    const QList<Key> keys = m_changed.keys();
    for (const Key &key : keys)
        if (key.id == id)
            m_changed.remove(key);
}

QImage Pictures::changed(ImageId id, const QColor &tint, const QSize &size)
{
    const QImage image = m_all.value(id);
    const bool isWhite = tint.rgba() == 0xffffffff;
    if (image.isNull() || (isWhite && size == image.size()))
        return image;
    const Key key{id, tint.rgba(), size};
    if (const QImage *known = m_changed.object(key))
        return *known;
    QImage now = size == image.size() ? image : image.scaled(size, Qt::IgnoreAspectRatio, Qt::SmoothTransformation);
    now = now.convertToFormat(QImage::Format_ARGB32_Premultiplied);
    if (!isWhite)
        now = tinted(now, tint);
    m_changed.insert(key, new QImage(now), now.sizeInBytes());
    return now;
}

void Pictures::draw(QPainter &painter, const ImageLook &look)
{
    const auto known = m_all.constFind(look.id);
    const QColor tint = look.tint.color();
    if (known == m_all.constEnd() || known->isNull() || tint.alpha() == 0)
        return;
    const QSize own = known->size();
    const QTransform all = painter.deviceTransform();
    const bool isUpright = all.type() <= QTransform::TxScale;

    painter.save();
    painter.setRenderHint(QPainter::SmoothPixmapTransform);
    if (look.parts.size() == 1 && isUpright) {
        const auto &[from, to] = look.parts[0];
        // Painters leave out pixels of pictures that get much smaller, so it is made smaller before.
        const QSizeF drawn = all.mapRect(to).size();
        const QSize size(qRound(drawn.width()), qRound(drawn.height()));
        const bool isWhole = from == QRectF(QPointF(), QSizeF(own));
        if (isWhole && !size.isEmpty() && (size.width() < 0.7 * own.width() || size.height() < 0.7 * own.height())) {
            const QImage small = changed(look.id, tint, size);
            painter.drawImage(to, small, QRectF(QPointF(), QSizeF(small.size())));
            painter.restore();
            return;
        }
    }
    const QImage image = changed(look.id, tint, own);
    // Between the parts of one picture, there must not be any lines.
    painter.setRenderHint(QPainter::Antialiasing, look.parts.size() == 1);
    for (const auto &[from, to] : look.parts) {
        if (from.isValid()) {
            painter.drawImage(to, image, from);
            continue;
        }
        const bool flipsX = from.width() < 0, flipsY = from.height() < 0;
        painter.save();
        painter.translate(to.center());
        painter.scale(flipsX ? -1 : 1, flipsY ? -1 : 1);
        painter.drawImage(QRectF(QPointF(-to.width() / 2, -to.height() / 2), to.size()), image, from.normalized());
        painter.restore();
    }
    painter.restore();
}
