#include "engine.h"

#include "byo_engine.h"

#include <QFontDatabase>
#include <QDebug>
#include <QJsonArray>
#include <QJsonDocument>

#include <algorithm>
#include <limits>

namespace {

QImage pictureOf(const ByoPicture &picture)
{
    if (picture.width == 0 || picture.height == 0 || picture.size < size_t(picture.width) * picture.height * 4)
        return {};
    const QImage own(picture.pixels, int(picture.width), int(picture.height), qsizetype(picture.width) * 4,
                     QImage::Format_RGBA8888);
    // This makes a copy.
    return own.convertToFormat(QImage::Format_ARGB32_Premultiplied);
}

} // namespace

Engine::Engine(Callbacks callbacks, const QByteArray &types)
    : m_callbacks(std::move(callbacks))
{
    ByoOptions options{};
    options.input = -1;
    options.output = -1;
    options.data = this;
    options.wake = [](void *data) { static_cast<Engine *>(data)->m_callbacks.wake(); };
    options.measure = [](void *data, const char *json, ByoMeasured *measured) {
        const QJsonObject asked = QJsonDocument::fromJson(QByteArray(json)).object();
        WidgetLook widget;
        widget.name = asked[QStringLiteral("name")].toString();
        const QJsonObject props = asked[QStringLiteral("props")].toObject();
        for (auto it = props.begin(); it != props.end(); ++it)
            widget.props.insert(it.key(), it.value().toString());
        const Measured wanted = static_cast<Engine *>(data)->m_callbacks.measure(widget);
        measured->width = float(wanted.size.width());
        measured->height = float(wanted.size.height());
        if (wanted.minWidth)
            measured->min_width = float(*wanted.minWidth);
        measured->insets[0] = float(wanted.insets.top());
        measured->insets[1] = float(wanted.insets.right());
        measured->insets[2] = float(wanted.insets.bottom());
        measured->insets[3] = float(wanted.insets.left());
    };
    options.types = types.constData();
    const QByteArray font = QFontDatabase::systemFont(QFontDatabase::GeneralFont).family().toUtf8();
    options.font = font.constData();
    m_engine = byo_engine_new(&options);
}

Engine::~Engine()
{
    byo_engine_free(m_engine);
}

void Engine::input(const QJsonObject &input)
{
    byo_engine_input(m_engine, QJsonDocument(input).toJson(QJsonDocument::Compact).constData());
}

Frame Engine::update()
{
    const char *json = byo_engine_update(m_engine);
    if (!json)
        return {};
    QJsonParseError error;
    const QJsonObject said = QJsonDocument::fromJson(QByteArray(json), &error).object();
    if (error.error != QJsonParseError::NoError) {
        qWarning() << "A frame of the engine isn't understood:" << error.errorString();
        return {};
    }
    Frame frame = Frame::parse(said);
    const auto idOf = [](const QJsonValue &v) { return static_cast<quint64>(v.toInteger()); };
    const QJsonArray images = said[QStringLiteral("images")].toArray();
    for (const QJsonValue one : images) {
        const ImageId id = idOf(one[0]);
        ByoPicture picture{};
        if (byo_engine_image(m_engine, id, &picture))
            frame.images.emplace_back(id, pictureOf(picture));
        byo_engine_free_image(m_engine, id);
    }
    const QJsonArray fonts = said[QStringLiteral("fonts")].toArray();
    for (const QJsonValue one : fonts) {
        const FontId id = idOf(one[0]);
        ByoFont bytes{};
        if (!byo_engine_font(m_engine, id, &bytes))
            continue;
        FontData font;
        // They stay in the engine, where all fonts of one file share them.
        font.bytes = QByteArray::fromRawData(reinterpret_cast<const char *>(bytes.bytes), qsizetype(bytes.size));
        font.index = one[1][QStringLiteral("index")].toInt();
        const QJsonArray axes = one[1][QStringLiteral("axes")].toArray();
        for (const QJsonValue axis : axes)
            font.axes.emplace_back(axis[0].toString().toLatin1(), axis[1].toDouble());
        frame.fonts.emplace_back(id, font);
    }
    return frame;
}

std::optional<int> Engine::next() const
{
    const int64_t left = byo_engine_next(m_engine);
    if (left < 0)
        return {};
    return int(std::min<int64_t>(left, std::numeric_limits<int>::max()));
}

bool Engine::isOver() const
{
    return byo_engine_is_over(m_engine);
}
