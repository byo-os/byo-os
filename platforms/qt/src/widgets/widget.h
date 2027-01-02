// A widget of the platform: drawn by the style that people have chosen, as a real one would be, but into our own picture. So it
// is cut off, covered and moved like everything around it. See `platforms/WIDGETS.md`.
#pragma once

#include "../scene.h"

#include <QAccessible>
#include <QIcon>
#include <QMargins>
#include <QObject>
#include <QPainter>
#include <QStyle>
#include <QStyleOption>

#include <memory>

/// Where something goes in a widget, as our layout has it
struct Room {
    /// In the coordinates of the widget
    QRectF rect;
    /// The app has nothing there, so the widget draws what belongs there.
    bool isEmpty = true;
};

/// Whoever shows widgets
class WidgetHost {
public:
    virtual ~WidgetHost() = default;
    virtual void repaint(NodeId id) = 0;
    /// Tell the daemon what someone has done. `isPressed`: with a pointer or finger.
    virtual void say(NodeId id, const QString &event, const Props &props, bool isPressed) = 0;
    /// The window with it, and where it is there
    virtual std::pair<QWidget *, QRectF> place(NodeId id) const = 0;
    /// What is directly in it with this `slot`
    virtual std::optional<Room> room(NodeId id, const QString &slot) const = 0;
};

/// How large something wants to be
struct Wanted {
    QSize size;
    std::optional<int> minWidth;
    /// What is around those that are in it
    QMargins insets = {};
};

class Widget : public QObject {
    Q_OBJECT

public:
    /// Those that there are, for `types` of `native-widgets`
    static const char *const TYPES;
    Widget(NodeId id, WidgetHost *host);
    /// Null if there is none of that name. Without a `host`, it can only be measured.
    static std::unique_ptr<Widget> make(const WidgetLook &look, NodeId id = 0, WidgetHost *host = nullptr);
    /// Whether it can also be this, or another one is needed
    bool canBe(const WidgetLook &look) const;

    /// What the daemon says counts, whatever was shown before.
    void set(const WidgetLook &look, const QSizeF &size);
    NodeId id() const { return m_id; }
    void draw(QPainter &painter);
    virtual Wanted wanted() const = 0;
    /// It is only drawn behind what is in it. It knows whether a pointer is on it, but all that is done there is for the engine.
    virtual bool isBehind() const { return false; }
    /// It says nothing about itself, so screen readers hear what the daemon says about it, as if it had no widget.
    virtual bool isOnlyLook() const { return false; }

    // What a pointer or finger does, in the coordinates of the widget. All positions are taken, also those outside.
    void hover(QPointF at);
    void leave();
    void press(QPointF at);
    void drag(QPointF at);
    void release(QPointF at);
    /// It was meant for something else.
    void cancel();
    bool isDown() const { return m_down >= 0; }
    /// A key that nobody else had a use for. Most widgets are moved and pressed by the daemon.
    virtual void key(const QString &) {}
    /// It needs the way that a finger goes, so that doesn't scroll.
    virtual bool isDragged() const { return false; }

    virtual QString tooltip() const { return text("tooltip"); }

    // For screen readers
    virtual QAccessible::Role role() const = 0;
    virtual QAccessible::State state() const;
    virtual QString spoken() const;
    virtual QString spokenValue() const { return {}; }
    /// The options of those that have some
    virtual int optionCount() const { return 0; }
    virtual QString optionName(int) const { return {}; }
    virtual QRect optionRect(int) const { return {}; }
    virtual bool isOptionOn(int) const { return false; }
    virtual void chooseOption(int) {}
    virtual QStringList actions() const { return {}; }
    virtual void act(const QString &) {}
    /// Whether it has a number. `setValue` is as if someone had done it.
    virtual bool hasValue() const { return false; }
    virtual double value() const { return 0; }
    virtual double minimum() const { return 0; }
    virtual double maximum() const { return 0; }
    virtual double step() const { return 0; }
    virtual void setValue(double) {}

public slots:
    /// Styles with animations call it by this name.
    void update();

protected:
    /// Draw it into a rectangle of `size()` at 0.
    virtual void paint(QPainter &painter) = 0;
    /// Which part of it is at a point, or -1 if that does nothing
    virtual int partAt(QPoint at) const;
    virtual void pressed(int, QPointF) {}
    virtual void dragged(QPointF) {}
    /// `isInside`: it was released where it was pressed.
    virtual void released(int part, QPointF at, bool isInside) = 0;
    virtual void cancelled() {}
    /// Something new was said.
    virtual void changed() {}
    /// How large its icon is, if one has to see that because there are no words instead. Otherwise 0
    virtual int iconNeeded() const { return 0; }
    /// That of its `icon`. If the system has none, ours is in the widget, and this is an empty one.
    QIcon icon() const;
    bool event(QEvent *event) override;

    QSize size() const { return m_size; }
    QString text(const char *name) const { return m_look.props.value(QLatin1String(name)); }
    /// Something that can be empty and still be there
    std::optional<QString> given(const char *name) const;
    bool is(const char *flag) const;
    std::optional<double> number(const char *name) const;
    bool isDisabled() const { return is("disabled"); }
    bool hasFocus() const { return m_look.hasFocus; }
    int hovered() const { return m_hovered; }
    int down() const { return m_down; }
    void say(const QString &event, const Props &props, bool isPressed);
    std::pair<QWidget *, QRectF> place() const;
    std::optional<Room> room(const char *slot) const;

    /// Fill in what all have. `like` is the class of Qt that it looks like. It is hovered and pressed if `part` is.
    void init(QStyleOption &option, const QRect &rect, const char *like, int part = 0) const;
    static QFont font(const char *like);
    /// How much space texts above it take, one at the start and one at the end of the line
    static int heightAbove(const QString &start, const QString &end);
    void paintAbove(QPainter &painter, const QString &start, const QString &end) const;
    static QStyle *style();

private:
    NodeId m_id;
    WidgetHost *m_host;
    WidgetLook m_look;
    QSize m_size;
    /// The icon that we have told the daemon about, as there is none
    QString m_missing;
    int m_hovered = -1;
    int m_down = -1;
    /// The pointer is still on the part that was pressed.
    bool m_isOnDown = false;
};

/// `&` would underline the letter after it.
QString plain(const QString &label);
/// The first of these names that there is, such as `fd:list-add`
QIcon iconOf(const QString &names);
/// A number as in the protocol
QString written(double value);

struct Option {
    QString value, label;
    bool isSeparator = false;
};
std::vector<Option> optionsOf(const QString &lines);

/// How large a button in a toolbar is that has only an icon
QSize toolSize();
/// How much space a toolbar has around what is in it
int toolbarMargin();

std::unique_ptr<Widget> makeButton(NodeId id, WidgetHost *host);
std::unique_ptr<Widget> makeToolButton(NodeId id, WidgetHost *host);
std::unique_ptr<Widget> makeToolBar(NodeId id, WidgetHost *host);
std::unique_ptr<Widget> makeButtonGroup(NodeId id, WidgetHost *host);
std::unique_ptr<Widget> makeSourceItem(NodeId id, WidgetHost *host);
std::unique_ptr<Widget> makeListItem(NodeId id, WidgetHost *host);
std::unique_ptr<Widget> makeCheckbox(NodeId id, WidgetHost *host);
std::unique_ptr<Widget> makeRadioGroup(NodeId id, WidgetHost *host);
std::unique_ptr<Widget> makeSegmented(NodeId id, WidgetHost *host);
std::unique_ptr<Widget> makeTabs(NodeId id, WidgetHost *host);
std::unique_ptr<Widget> makeSelect(NodeId id, WidgetHost *host);
std::unique_ptr<Widget> makeSlider(NodeId id, WidgetHost *host);
std::unique_ptr<Widget> makeDial(NodeId id, WidgetHost *host);
std::unique_ptr<Widget> makeScrollBar(NodeId id, WidgetHost *host);
std::unique_ptr<Widget> makeStepper(NodeId id, WidgetHost *host);
std::unique_ptr<Widget> makeProgressBar(NodeId id, WidgetHost *host);
std::unique_ptr<Widget> makeTextFrame(NodeId id, WidgetHost *host);
