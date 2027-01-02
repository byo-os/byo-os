// Has the engine, the windows and all that is in them, and says when there is something to do.
#pragma once

#include "appearance.h"
#include "dialogs.h"
#include "drawing.h"
#include "engine.h"
#include "menus.h"
#include "tree.h"

#include <QCursor>
#include <QElapsedTimer>
#include <QObject>
#include <QTimer>

#include <atomic>
#include <map>
#include <memory>
#include <optional>

class Window;

class Host : public QObject, public WidgetHost {
    Q_OBJECT

public:
    Host();
    ~Host() override;
    /// False if the engine doesn't start, which it says itself.
    bool isValid() const { return m_engine->isValid(); }

    /// Something that someone has done in a window: `type` and all but the number of the window
    /// What takes text now
    const Typing &typing() const { return m_typing; }
    void input(NodeId window, const char *type, QJsonObject more = {});

    /// The desktop may be dark or light now, or have another accent color.
    void surroundingsChanged();

    const Tree &tree() const { return m_tree; }
    Drawing &drawing() { return m_drawing; }
    Window *window(NodeId id) const;
    /// The window with an element
    Window *windowOf(NodeId id) const;

    void repaint(NodeId id) override;
    void say(NodeId id, const QString &event, const Props &props, bool isPressed) override;
    std::pair<QWidget *, QRectF> place(NodeId id) const override;
    std::optional<Room> room(NodeId id, const QString &slot) const override { return m_tree.room(id, slot); }

private:
    /// Update the engine soon, but not more often than the screen shows something new.
    void updateSoon();
    void update();
    void apply(Frame &&frame);
    int frameTime() const;
    void takePicture();
    void tellSurroundings();

    // What draws with fonts of the engine has to end before it.
    std::unique_ptr<Engine> m_engine;
    Drawing m_drawing;
    std::map<NodeId, std::unique_ptr<Window>> m_windows;
    Tree m_tree;
    Menus m_menus{*this};
    Dialogs m_dialogs{*this};
    QTimer m_timer, m_pictureTimer;
    QElapsedTimer m_last, m_sinceFirst;
    std::atomic<bool> m_isWoken = false;
    bool m_isUpdating = false;
    /// Something has happened during an update.
    bool m_hasMore = false;
    Typing m_typing;
    QCursor m_cursor;
    /// What the engine knows
    std::optional<Surroundings> m_surroundings;
    QString m_picture;
    /// The first window
    NodeId m_pictured = 0;
};
