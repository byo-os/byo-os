// What the engine says has to be drawn. The same as in `system/compositor/src/engine/scene.rs`.
#pragma once

#include <QHash>
#include <QColor>
#include <QImage>
#include <QJsonObject>
#include <QMap>
#include <QPainterPath>
#include <QRectF>
#include <QTransform>

#include <array>
#include <memory>
#include <optional>
#include <variant>
#include <vector>

using NodeId = quint64;
using ImageId = quint64;
using FontId = quint64;

/// Red, green, blue and alpha, each up to 1
struct Rgba {
    float r = 0, g = 0, b = 0, a = 0;

    bool isClear() const { return a <= 0; }
    bool operator==(const Rgba &) const = default;
    /// For a painter. See `asLight`.
    QColor color() const;
};

/// The compositor mixes colors as light, and painters mix their numbers, so translucent black would be much darker here. With
/// this alpha, it is the same on any color.
float asLight(float alpha);

struct Shadow {
    Rgba color;
    double x = 0, y = 0, blur = 0, spread = 0;
};

struct Outline {
    Rgba color;
    double width = 0;
    bool isInside = false;
};

struct Gradient {
    bool isRadial = false;
    /// The start and the end, or the center and the radius
    QPointF from, to;
    std::vector<std::pair<double, Rgba>> stops;
    bool repeats = false;
};

struct ImageLook {
    ImageId id = 0;
    Rgba tint;
    /// What of it goes where. The width of the first one is negative if it is flipped.
    std::vector<std::pair<QRectF, QRectF>> parts;
};

struct Ring {
    Rgba start, end;
    bool isDotted = false;
};

struct BoxLook {
    std::vector<Shadow> shadows;
    Rgba background;
    std::vector<Gradient> gradients;
    std::optional<ImageLook> image;
    /// Top, right, bottom, left
    std::array<double, 4> border{};
    std::array<Rgba, 4> borderColors{};
    std::vector<Ring> rings;
    std::vector<Outline> outlines;
};

struct Mark {
    QRectF rect;
    Rgba color;
    double radius = 0;
};

struct Glyph {
    quint32 index = 0;
    QPointF at;
};

struct GlyphRun {
    FontId font = 0;
    double size = 0;
    Rgba color;
    std::vector<Glyph> glyphs;
};

struct TextLook {
    QString content;
    std::vector<Mark> below, above;
    std::vector<GlyphRun> runs;
    std::vector<ImageLook> pictures;
    std::optional<std::pair<QPointF, Rgba>> shadow;
};

using Props = QMap<QString, QString>;
/// Whether a flag is there, and not `false`
bool is(const Props &props, const char *flag);

struct WidgetLook {
    QString name;
    Props props;
    bool hasFocus = false;
};

struct Element {
    NodeId id = 0;
    std::optional<NodeId> parent;
    std::vector<NodeId> children;
    /// What it is in the widget that it is in, or nothing
    QString slot;
    QRectF rect;
    /// Around its center
    std::optional<QTransform> transform;
    double opacity = 1;
    bool clipsX = false, clipsY = false, clipsCorners = false;
    /// Top left, top right, bottom right, bottom left
    std::array<double, 4> radii{};
    bool isInert = false;
    /// It is an object, not only a part of one.
    bool hasName = false;
    /// `role` and `aria-…`
    QHash<QString, QString> aria;
    std::variant<std::monostate, BoxLook, TextLook, WidgetLook> look;

    static Element parse(const QJsonObject &json);

    QRectF box() const { return {QPointF(), rect.size()}; }
    /// From its own coordinates to those of its parent
    QTransform toParent() const;
    /// What is inside of the border. What it doesn't cut off has no end.
    QRectF childrenClip() const;
    bool hasRoundClip() const;
    /// All that is drawn for it, without what is in it
    QRectF extent() const;
    /// Whether it is as large, at the same place and with the same effects
    bool isSamePlace(const Element &other) const;
};

struct WindowState {
    NodeId id = 0;
    QString title, appId, decorations;
    QSizeF size, min;
    std::optional<double> maxWidth, maxHeight;
    std::optional<NodeId> parent;
    bool isResizable = true, isModal = false, isNewSize = false;
};

struct MenuItem {
    NodeId id = 0;
    Props props;
    /// What is in its submenu
    std::vector<MenuItem> items;
};

/// A menu, or the menu bar of a window
struct Menu {
    NodeId id = 0, window = 0;
    bool isBar = false;
    /// What it opens next to, in the content of the window. A point has no size.
    QRectF at;
    Props props;
    std::vector<MenuItem> items;
};

/// A question, or a dialog for choosing files
struct Dialog {
    NodeId id = 0;
    /// The one that it is about, if there is one
    std::optional<NodeId> window;
    /// `alert` or `files`
    QString kind;
    Props props;
    /// The buttons of a question
    std::vector<MenuItem> items;
};

struct WindowAsk {
    NodeId window = 0;
    QString what;
    /// Only for `resize`
    QString edge;
};

struct FontData {
    /// FreeType reads it as long as the font is there.
    QByteArray bytes;
    int index = 0;
    std::vector<std::pair<QByteArray, double>> axes;
};

/// Whether something that takes text has the focus, and what for, such as `password`
struct Typing {
    bool isOn = false;
    std::optional<NodeId> node;
    /// Where the caret is in that
    std::optional<QRectF> caret;
    QString purpose;
};

struct Frame {
    std::vector<WindowState> windows;
    std::vector<NodeId> closed, removed;
    std::vector<WindowAsk> asked;
    std::vector<Element> changed;
    std::vector<std::pair<ImageId, QImage>> images;
    std::vector<std::pair<FontId, FontData>> fonts;
    std::vector<ImageId> unused;
    std::optional<QString> cursor;
    std::optional<bool> isDark;
    std::optional<bool> isRtl;
    std::optional<Typing> typing;
    /// Those without Ctrl and so on that nobody had a use for
    std::vector<QString> keys;
    /// Those that are new or different, each with all that is in it
    std::vector<Menu> menus;
    std::vector<NodeId> menusGone;
    std::vector<Dialog> dialogs;
    std::vector<NodeId> dialogsGone;
    bool isMoving = false;

    bool isEmpty() const;
    /// Everything but `images` and `fonts`, whose data is not in the JSON
    static Frame parse(const QJsonObject &json);
};

/// The four sizes of round corners, from the top left one clockwise
using Corners = std::array<QSizeF, 4>;
Corners corners(const std::array<double, 4> &radii, const QSizeF &size);
QPainterPath roundedPath(const QRectF &rect, const Corners &corners);
