// A window of the platform, with one picture of all that is in it
#pragma once

#include "scene.h"

#include <QHash>
#include <QMenuBar>
#include <QPointer>
#include <QWidget>

#include <optional>

class Host;
class QTouchEvent;
class Widget;

class Window : public QWidget {
    Q_OBJECT

public:
    Window(Host &host, const WindowState &state);

    NodeId id() const { return m_id; }
    Host &host() const { return m_host; }
    void apply(const WindowState &state, Window *parent);
    /// The one it belongs to goes away.
    void leaveParent();
    void ask(const WindowAsk &ask);
    void drawAgain(const QRectF &rect);
    /// Another field takes text now, or none does.
    void typingChanged();
    /// Something else can be below the pointer now.
    void treeChanged();

    /// Have this menu bar above the content, or none. It belongs to the window.
    void setBar(QMenuBar *bar);
    QMenuBar *bar() const { return m_bar; }
    /// It can have another height now.
    void placeBar();
    /// How high what is above the content is. The engine only knows the content.
    int above() const { return m_above; }
    QSize contentSize() const { return {width(), height() - m_above}; }
    QPointF toContent(QPointF at) const { return at - QPointF(0, m_above); }
    /// From now on, a menu or dialog gets all that people do.
    void losesInput();

protected:
    void paintEvent(QPaintEvent *event) override;
    void resizeEvent(QResizeEvent *event) override;
    void closeEvent(QCloseEvent *event) override;
    void mouseMoveEvent(QMouseEvent *event) override;
    void mousePressEvent(QMouseEvent *event) override;
    void mouseReleaseEvent(QMouseEvent *event) override;
    void leaveEvent(QEvent *event) override;
    void wheelEvent(QWheelEvent *event) override;
    void keyPressEvent(QKeyEvent *event) override;
    void keyReleaseEvent(QKeyEvent *event) override;
    void focusOutEvent(QFocusEvent *event) override;
    void inputMethodEvent(QInputMethodEvent *event) override;
    QVariant inputMethodQuery(Qt::InputMethodQuery query) const override;
    bool focusNextPrevChild(bool) override { return false; }
    bool event(QEvent *event) override;
    bool eventFilter(QObject *object, QEvent *event) override;

private:
    /// A finger on a widget, until it is clear that it doesn't scroll
    struct Finger {
        int id = -1;
        NodeId widget = 0;
        QPointF start;
    };

    /// Move a dialog that has another size than before, so that its middle stays where it was. Once someone uses it, it stays.
    void stayInMiddle(const QRect &before);
    void setLimits();
    void sendSize();
    /// Whether it is minimized and so on
    void sendState();
    void key(QKeyEvent *event, bool isDown);
    /// The engine won't hear when they are up, so they are now.
    void releaseKeys();
    void releaseAll();
    void pointer(QPointF at);
    void button(Qt::MouseButton button, bool isDown);
    /// All others aren't pressed any more.
    void keepDown(Qt::MouseButtons down);
    void touch(QTouchEvent *event);
    void finger(int id, const char *phase, QPointF at);
    void cancelFingers();
    void pointerLeaves();
    void setHovered(QPointF at);
    /// `behind` is a widget that is only drawn behind what the pointer is on.
    void setHovered(NodeId id, NodeId behind);
    /// The widget at a point that gets what is done there, if nothing is on top of it
    Widget *widgetAt(QPointF at) const;
    /// A place in the window, in the coordinates of an element
    QPointF inside(NodeId id, QPointF at) const;

    Host &m_host;
    NodeId m_id;
    bool m_isShown = false;
    QPointer<QMenuBar> m_bar;
    int m_above = 0;
    /// How small and large the content can be
    QSize m_least, m_most;
    /// Someone has done something in it.
    bool m_isUsed = false;
    /// What the engine knows
    QSize m_sentSize;
    double m_sentRatio = 0;
    Qt::WindowStates m_sentState;
    /// Widgets that the mouse is on, and that it was pressed on. 0 if there is none.
    NodeId m_hovered = 0, m_pressed = 0;
    /// The one behind what the mouse is on, such as a row with a button in it
    NodeId m_behind = 0;
    std::optional<QPointF> m_mouse;
    /// Those that the engine knows to be down
    Qt::MouseButtons m_buttons;
    /// The same for keys: their `code` and `key`
    QHash<QString, QString> m_keys;
    Finger m_finger;
    /// Fingers that the engine knows about
    QHash<int, QPointF> m_fingers;
    /// The engine has unfinished text of an input method.
    bool m_isComposing = false;
    bool m_isExactScroll = false;
};
