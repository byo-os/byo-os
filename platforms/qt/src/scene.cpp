#include "scene.h"

#include <QJsonArray>

#include <algorithm>
#include <cmath>

float asLight(float alpha)
{
    return 1 - std::pow(1 - std::clamp(alpha, 0.0f, 1.0f), 1 / 2.2f);
}

QColor Rgba::color() const
{
    const auto part = [](float v) { return std::clamp(v, 0.0f, 1.0f); };
    const bool isBlack = r <= 0 && g <= 0 && b <= 0;
    return QColor::fromRgbF(part(r), part(g), part(b), isBlack ? asLight(a) : part(a));
}

bool is(const Props &props, const char *flag)
{
    const QString value = props.value(QLatin1String(flag));
    return !value.isNull() && value != QLatin1String("false");
}

namespace {

// Limits what a wrong number can do, as painters don't check any.
double number(const QJsonValue &v)
{
    return std::clamp(v.toDouble(), -1e6, 1e6);
}

quint64 id(const QJsonValue &v)
{
    return static_cast<quint64>(v.toInteger());
}

Rgba rgba(const QJsonValue &v)
{
    const QJsonArray a = v.toArray();
    const auto at = [&](int i) { return static_cast<float>(number(a[i])); };
    return {at(0), at(1), at(2), at(3)};
}

QPointF point(const QJsonValue &v)
{
    const QJsonArray a = v.toArray();
    return {number(a[0]), number(a[1])};
}

QSizeF size(const QJsonValue &v)
{
    const QPointF p = point(v);
    return {p.x(), p.y()};
}

QRectF rect(const QJsonValue &v)
{
    const QJsonArray a = v.toArray();
    return {number(a[0]), number(a[1]), number(a[2]), number(a[3])};
}

std::array<double, 4> four(const QJsonValue &v)
{
    const QJsonArray a = v.toArray();
    return {number(a[0]), number(a[1]), number(a[2]), number(a[3])};
}

template <typename Read>
auto list(const QJsonValue &v, Read read)
{
    const QJsonArray a = v.toArray();
    std::vector<decltype(read(a[0]))> all;
    all.reserve(a.size());
    for (const QJsonValue one : a)
        all.push_back(read(one));
    return all;
}

std::optional<NodeId> maybeId(const QJsonValue &v)
{
    if (v.isNull() || v.isUndefined())
        return {};
    return id(v);
}

Shadow shadow(const QJsonValue &v)
{
    return {rgba(v["color"]), number(v["x"]), number(v["y"]), std::max(number(v["blur"]), 0.0),
            number(v["spread"])};
}

Gradient gradient(const QJsonValue &v)
{
    Gradient g;
    const QJsonValue shape = v["shape"];
    const QJsonValue radial = shape["radial"];
    g.isRadial = radial.isObject();
    if (g.isRadial) {
        g.from = point(radial["center"]);
        g.to = point(radial["radius"]);
    } else {
        g.from = point(shape["linear"]["from"]);
        g.to = point(shape["linear"]["to"]);
    }
    g.stops = list(v["stops"], [](const QJsonValue &stop) {
        return std::pair(number(stop[0]), rgba(stop[1]));
    });
    g.repeats = v["repeats"].toBool();
    return g;
}

ImageLook image(const QJsonValue &v)
{
    return {id(v["id"]), rgba(v["tint"]), list(v["parts"], [](const QJsonValue &part) {
                return std::pair(rect(part[0]), rect(part[1]));
            })};
}

BoxLook box(const QJsonValue &v)
{
    BoxLook look;
    look.shadows = list(v["shadows"], shadow);
    look.background = rgba(v["background"]);
    look.gradients = list(v["gradients"], gradient);
    if (v["image"].isObject())
        look.image = image(v["image"]);
    look.border = four(v["border"]);
    for (int i = 0; i < 4; ++i)
        look.borderColors[i] = rgba(v["border_colors"][i]);
    look.rings = list(v["rings"], [](const QJsonValue &ring) {
        return Ring{rgba(ring[0]), rgba(ring[1]), ring[2].toBool()};
    });
    look.outlines = list(v["outlines"], [](const QJsonValue &line) {
        return Outline{rgba(line["color"]), number(line["width"]), line["is_inside"].toBool()};
    });
    return look;
}

Mark mark(const QJsonValue &v)
{
    return {rect(v["rect"]), rgba(v["color"]), number(v["radius"])};
}

GlyphRun run(const QJsonValue &v)
{
    GlyphRun run;
    run.font = id(v["font"]);
    run.size = number(v["size"]);
    run.color = rgba(v["color"]);
    run.glyphs = list(v["glyphs"], [](const QJsonValue &glyph) {
        const QJsonArray a = glyph.toArray();
        return Glyph{static_cast<quint32>(a[0].toInt()), {number(a[1]), number(a[2])}};
    });
    return run;
}

TextLook text(const QJsonValue &v)
{
    TextLook look;
    look.content = v["content"].toString();
    look.below = list(v["below"], mark);
    look.runs = list(v["runs"], run);
    look.pictures = list(v["pictures"], [](const QJsonValue &p) {
        return ImageLook{id(p[0]), {1, 1, 1, 1}, {{rect(p[1]), rect(p[2])}}};
    });
    look.above = list(v["above"], mark);
    if (v["shadow"].isArray())
        look.shadow = std::pair(point(v["shadow"][0]), rgba(v["shadow"][1]));
    return look;
}

Props props(const QJsonValue &v)
{
    Props all;
    const QJsonObject props = v.toObject();
    for (auto it = props.begin(); it != props.end(); ++it)
        all.insert(it.key(), it.value().toString());
    return all;
}

WidgetLook widget(const QJsonValue &v)
{
    return {v["name"].toString(), props(v["props"]), v["has_focus"].toBool()};
}

MenuItem item(const QJsonValue &v)
{
    return {id(v["id"]), props(v["props"]), list(v["items"], item)};
}

Menu menu(const QJsonValue &v)
{
    return {id(v["id"]), id(v["window"]), v["is_bar"].toBool(), rect(v["at"]), props(v["props"]), list(v["items"], item)};
}

Dialog dialog(const QJsonValue &v)
{
    return {id(v["id"]), maybeId(v["window"]), v["kind"].toString(), props(v["props"]), list(v["items"], item)};
}

WindowState window(const QJsonValue &v)
{
    WindowState w;
    w.id = id(v["id"]);
    w.title = v["title"].toString();
    w.appId = v["app_id"].toString();
    w.decorations = v["decorations"].toString();
    w.size = size(v["size"]);
    w.min = size(v["min"]);
    if (v["max"][0].isDouble())
        w.maxWidth = number(v["max"][0]);
    if (v["max"][1].isDouble())
        w.maxHeight = number(v["max"][1]);
    w.parent = maybeId(v["parent"]);
    w.isResizable = v["is_resizable"].toBool(true);
    w.isModal = v["is_modal"].toBool();
    w.isNewSize = v["is_new_size"].toBool();
    return w;
}

WindowAsk ask(const QJsonValue &v)
{
    const QJsonValue what = v[1];
    if (what.isObject())
        return {id(v[0]), QStringLiteral("resize"), what["resize"].toString()};
    return {id(v[0]), what.toString(), {}};
}

QRectF around(const QRectF &r, double by)
{
    return r.adjusted(-by, -by, by, by);
}

} // namespace

Element Element::parse(const QJsonObject &json)
{
    Element e;
    e.id = ::id(json["id"]);
    e.hasName = json["name"].isString();
    e.parent = maybeId(json["parent"]);
    e.slot = json["slot"].toString();
    e.children = list(json["children"], ::id);
    e.rect = ::rect(json["rect"]);
    e.rect.setSize(e.rect.size().expandedTo({0, 0}));
    if (json["transform"].isArray()) {
        const auto [a, b, c, d] = four(json["transform"]);
        e.transform = QTransform(a, b, c, d, 0, 0);
    }
    e.opacity = std::clamp(json["opacity"].toDouble(1), 0.0, 1.0);
    e.clipsX = json["clips"].toArray()[0].toBool();
    e.clipsY = json["clips"].toArray()[1].toBool();
    e.clipsCorners = json["clips_corners"].toBool();
    e.radii = four(json["radii"]);
    e.isInert = json["is_inert"].toBool();
    const QJsonObject aria = json["aria"].toObject();
    for (auto it = aria.begin(); it != aria.end(); ++it)
        e.aria.insert(it.key(), it.value().toString());
    const QJsonValue look = json["look"];
    if (look["box"].isObject())
        e.look = ::box(look["box"]);
    else if (look["text"].isObject())
        e.look = ::text(look["text"]);
    else if (look["widget"].isObject())
        e.look = ::widget(look["widget"]);
    return e;
}

QTransform Element::toParent() const
{
    QTransform to = QTransform::fromTranslate(rect.x(), rect.y());
    if (transform) {
        const QPointF middle = box().center();
        const QTransform there = QTransform::fromTranslate(-middle.x(), -middle.y());
        const QTransform back = QTransform::fromTranslate(middle.x(), middle.y());
        to = there * *transform * back * to;
    }
    return to;
}

QRectF Element::childrenClip() const
{
    constexpr double FAR = 1e6;
    QRectF inside = box();
    if (const auto *look = std::get_if<BoxLook>(&this->look)) {
        const auto &[top, right, bottom, left] = look->border;
        inside.adjust(left, top, -right, -bottom);
    }
    if (!clipsX) {
        inside.setLeft(-FAR);
        inside.setRight(FAR);
    }
    if (!clipsY) {
        inside.setTop(-FAR);
        inside.setBottom(FAR);
    }
    return inside;
}

bool Element::hasRoundClip() const
{
    return clipsCorners && clipsX && clipsY && std::ranges::any_of(radii, [](double r) { return r > 0; });
}

QRectF Element::extent() const
{
    QRectF all;
    if (const auto *look = std::get_if<BoxLook>(&this->look)) {
        all = box();
        for (const Shadow &s : look->shadows)
            all |= around(box(), s.spread + 1.5 * s.blur + 1).translated(s.x, s.y);
        for (const Outline &line : look->outlines)
            if (!line.isInside)
                all |= around(box(), line.width);
        if (look->image)
            for (const auto &part : look->image->parts)
                all |= part.second;
    } else if (const auto *look = std::get_if<TextLook>(&this->look)) {
        for (const GlyphRun &run : look->runs) {
            if (run.glyphs.empty())
                continue;
            QPointF min = run.glyphs[0].at, max = min;
            for (const Glyph &g : run.glyphs) {
                min = {std::min(min.x(), g.at.x()), std::min(min.y(), g.at.y())};
                max = {std::max(max.x(), g.at.x()), std::max(max.y(), g.at.y())};
            }
            // How far letters go depends on the font. Very few are larger than this.
            QRectF letters(min, max);
            letters.adjust(-run.size, -1.5 * run.size, 2 * run.size, run.size);
            all |= letters;
            if (look->shadow)
                all |= letters.translated(look->shadow->first);
        }
        for (const ImageLook &p : look->pictures)
            for (const auto &part : p.parts)
                all |= part.second;
        for (const auto *marks : {&look->below, &look->above})
            for (const Mark &mark : *marks)
                all |= mark.rect;
    } else if (std::holds_alternative<WidgetLook>(this->look)) {
        // Some styles draw a glow around what has the focus.
        all = around(box(), 4);
    }
    return all;
}

bool Element::isSamePlace(const Element &other) const
{
    return parent == other.parent && rect == other.rect && transform == other.transform
        && opacity == other.opacity && clipsX == other.clipsX && clipsY == other.clipsY
        && clipsCorners == other.clipsCorners && radii == other.radii
        && childrenClip() == other.childrenClip();
}

bool Frame::isEmpty() const
{
    return windows.empty() && closed.empty() && asked.empty() && changed.empty() && removed.empty()
        && !cursor && !isDark && !isRtl && !typing && keys.empty() && menus.empty() && menusGone.empty()
        && dialogs.empty() && dialogsGone.empty();
}

Frame Frame::parse(const QJsonObject &json)
{
    Frame f;
    f.windows = list(json["windows"], ::window);
    f.closed = list(json["closed"], ::id);
    f.removed = list(json["removed"], ::id);
    f.asked = list(json["asked"], ::ask);
    f.changed = list(json["changed"], [](const QJsonValue &v) { return Element::parse(v.toObject()); });
    f.unused = list(json["unused"], ::id);
    if (json["cursor"].isString())
        f.cursor = json["cursor"].toString();
    if (json["is_dark"].isBool())
        f.isDark = json["is_dark"].toBool();
    if (json["is_rtl"].isBool())
        f.isRtl = json["is_rtl"].toBool();
    if (const QJsonValue typing = json["typing"]; typing.isObject())
        f.typing = Typing{typing["is_on"].toBool(), maybeId(typing["node"]), typing["caret"].isArray() ? std::optional(rect(typing["caret"])) : std::nullopt, typing["purpose"].toString()};
    for (const QJsonValue &key : json["keys"].toArray())
        if (!key["ctrl"].toBool() && !key["alt"].toBool() && !key["meta"].toBool())
            f.keys.push_back(key["key"].toString());
    f.menus = list(json["menus"], ::menu);
    f.menusGone = list(json["menus_gone"], ::id);
    f.dialogs = list(json["dialogs"], ::dialog);
    f.dialogsGone = list(json["dialogs_gone"], ::id);
    f.isMoving = json["is_moving"].toBool();
    return f;
}

Corners corners(const std::array<double, 4> &radii, const QSizeF &size)
{
    const double most = std::max(std::min(size.width(), size.height()) / 2, 0.0);
    Corners all;
    for (int i = 0; i < 4; ++i) {
        const double r = std::clamp(radii[i], 0.0, most);
        all[i] = {r, r};
    }
    return all;
}

QPainterPath roundedPath(const QRectF &rect, const Corners &corners)
{
    QPainterPath path;
    if (!rect.isValid())
        return path;
    const auto &[tl, tr, br, bl] = corners;
    const auto isRound = [](const QSizeF &c) { return c.width() > 0 && c.height() > 0; };
    const auto arc = [&](const QSizeF &c, double x, double y, double start) {
        path.arcTo(QRectF(x, y, 2 * c.width(), 2 * c.height()), start, -90);
    };
    path.moveTo(rect.left(), rect.top() + (isRound(tl) ? tl.height() : 0));
    if (isRound(tl))
        arc(tl, rect.left(), rect.top(), 180);
    if (isRound(tr))
        arc(tr, rect.right() - 2 * tr.width(), rect.top(), 90);
    else
        path.lineTo(rect.topRight());
    if (isRound(br))
        arc(br, rect.right() - 2 * br.width(), rect.bottom() - 2 * br.height(), 0);
    else
        path.lineTo(rect.bottomRight());
    if (isRound(bl))
        arc(bl, rect.left(), rect.bottom() - 2 * bl.height(), 270);
    else
        path.lineTo(rect.bottomLeft());
    path.closeSubpath();
    return path;
}
