#include "host.h"

#include "access.h"
#include "cursor.h"
#include "window.h"

#include <QCoreApplication>
#include <QDebug>
#include <QGuiApplication>
#include <QIcon>
#include <QJsonArray>
#include <QPixmap>
#include <QScreen>

#include <algorithm>
#include <utility>

namespace {

/// Once nothing has changed for so long, a picture for tests is taken.
constexpr int CALM = 700;
/// But it never waits longer than this, as some things always move.
constexpr int PATIENCE = 10000;

QString numbers(const QRectF &r)
{
    QStringList all;
    for (const double v : {r.x(), r.y(), r.width(), r.height()})
        all.append(QString::number(v, 'g', 8));
    return all.join(QLatin1Char(' '));
}

} // namespace

Host::Host()
    : m_picture(qEnvironmentVariable("BYO_HOST_SHOT"))
{
    m_timer.setSingleShot(true);
    m_timer.setTimerType(Qt::PreciseTimer);
    m_timer.callOnTimeout(this, [this] { update(); });
    m_pictureTimer.setSingleShot(true);
    m_pictureTimer.setInterval(CALM);
    m_pictureTimer.callOnTimeout(this, [this] { takePicture(); });

    Engine::Callbacks callbacks;
    callbacks.wake = [this] {
        // This is another thread.
        if (!m_isWoken.exchange(true))
            QMetaObject::invokeMethod(this, [this] { updateSoon(); }, Qt::QueuedConnection);
    };
    callbacks.measure = [](const WidgetLook &look) -> Measured {
        const auto widget = Widget::make(look);
        if (!widget)
            return {};
        widget->set(look, {});
        const Wanted wanted = widget->wanted();
        return {QSizeF(wanted.size), wanted.minWidth ? std::optional<double>(*wanted.minWidth) : std::nullopt,
                QMarginsF(wanted.insets)};
    };
    m_engine = std::make_unique<Engine>(std::move(callbacks), Widget::TYPES);
    if (m_engine->isValid()) {
        tellSurroundings();
        updateSoon();
    }
}

Host::~Host()
{
    forgetAccess();
    // Qt deletes those that belong to another one with it.
    for (const auto &[id, window] : m_windows)
        window->setParent(nullptr);
    // They still say something while they go away, when nobody may find them any more.
    const auto last = std::exchange(m_windows, {});
}

void Host::input(NodeId window, const char *type, QJsonObject more)
{
    more.insert(QStringLiteral("type"), QString::fromLatin1(type));
    more.insert(QStringLiteral("window"), Engine::number(window));
    m_engine->input(more);
    updateSoon();
}

void Host::surroundingsChanged()
{
    // Each window says so, also in the middle of an update, which can cause this itself.
    QMetaObject::invokeMethod(this, [this] { tellSurroundings(); }, Qt::QueuedConnection);
}

void Host::tellSurroundings()
{
    const Surroundings now = surroundings();
    if (m_surroundings == now)
        return;
    m_surroundings = now;
    m_engine->input({
        {QStringLiteral("type"), QStringLiteral("surroundings")},
        {QStringLiteral("is_dark"), now.isDark},
        {QStringLiteral("accent"), now.accent},
        {QStringLiteral("palette"), now.palette},
    });
    updateSoon();
}

Window *Host::window(NodeId id) const
{
    const auto it = m_windows.find(id);
    return it == m_windows.end() ? nullptr : it->second.get();
}

Window *Host::windowOf(NodeId id) const
{
    const auto at = m_tree.place(id);
    return at ? window(at->window) : nullptr;
}

void Host::repaint(NodeId id)
{
    if (Window *window = windowOf(id))
        // Some styles draw a glow around what has the focus.
        window->drawAgain(m_tree.visible(id).adjusted(-4, -4, 4, 4));
}

void Host::say(NodeId id, const QString &event, const Props &props, bool isPressed)
{
    QJsonArray all;
    for (auto it = props.begin(); it != props.end(); ++it)
        all.append(QJsonArray{it.key(), it.value()});
    // For the engine, a menu bar isn't in the window.
    if (const Window *window = windowOf(id); window && isPressed)
        all.append(QJsonArray{QStringLiteral("from"), numbers(place(id).second.translated(0, -window->above()))});
    m_engine->input({
        {QStringLiteral("type"), QStringLiteral("widget")},
        {QStringLiteral("node"), Engine::number(id)},
        {QStringLiteral("event"), event},
        {QStringLiteral("props"), all},
    });
    updateSoon();
}

std::pair<QWidget *, QRectF> Host::place(NodeId id) const
{
    const Node *node = m_tree.find(id);
    const auto at = m_tree.place(id);
    if (!node || !at)
        return {nullptr, QRectF()};
    Window *window = this->window(at->window);
    const QRectF rect = at->toWindow.mapRect(node->element.box());
    return {window, rect.translated(0, window ? window->above() : 0)};
}

int Host::frameTime() const
{
    const QScreen *screen = QGuiApplication::primaryScreen();
    for (const auto &[id, window] : m_windows)
        if (window->isActiveWindow())
            screen = window->screen();
    const double rate = screen ? screen->refreshRate() : 60;
    return int(1000 / std::clamp(rate, 24.0, 240.0));
}

void Host::updateSoon()
{
    // While an update is running, the next one is planned at its end.
    if (m_isUpdating) {
        m_hasMore = true;
        return;
    }
    const qint64 left = m_last.isValid() ? frameTime() - m_last.elapsed() : 0;
    const int wait = int(std::max<qint64>(left, 0));
    if (!m_timer.isActive() || m_timer.remainingTime() > wait)
        m_timer.start(wait);
}

void Host::update()
{
    m_isUpdating = true;
    // Whatever comes from now on needs another one.
    m_isWoken = false;
    m_last.start();
    Frame frame = m_engine->update();
    const bool isMoving = frame.isMoving;
    if (!frame.isEmpty() && !m_picture.isEmpty()) {
        if (!m_sinceFirst.isValid())
            m_sinceFirst.start();
        // Some things always move.
        if (!m_pictureTimer.isActive() || !m_sinceFirst.hasExpired(PATIENCE))
            m_pictureTimer.start();
    }
    apply(std::move(frame));
    m_isUpdating = false;

    if (m_engine->isOver()) {
        // `quit` would ask all windows first.
        QCoreApplication::exit(0);
        return;
    }
    if (isMoving || m_hasMore) {
        m_hasMore = false;
        updateSoon();
    } else if (const auto next = m_engine->next()) {
        m_timer.start(*next);
    }
}

void Host::apply(Frame &&frame)
{
    // Windows that are made in this frame begin with it.
    if (frame.isDark)
        setDark(*frame.isDark);
    if (frame.isRtl)
        QGuiApplication::setLayoutDirection(*frame.isRtl ? Qt::RightToLeft : Qt::LeftToRight);
    for (const auto &[id, font] : frame.fonts)
        m_drawing.glyphs.add(id, font);
    for (const auto &[id, image] : frame.images)
        m_drawing.pictures.add(id, image);

    for (const WindowState &state : frame.windows) {
        auto &window = m_windows[state.id];
        if (!window) {
            if (m_pictured == 0)
                m_pictured = state.id;
            // Desktops know programs by this name. It has to be known before the first window.
            if (!state.appId.isEmpty() && m_windows.size() == 1) {
                QCoreApplication::setApplicationName(state.appId);
                QGuiApplication::setDesktopFileName(state.appId);
                QGuiApplication::setWindowIcon(QIcon::fromTheme(state.appId));
            }
            window = std::make_unique<Window>(*this, state);
            window->setCursor(m_cursor);
        }
        window->apply(state, state.parent ? this->window(*state.parent) : nullptr);
    }
    m_menus.apply(frame.menus, frame.menusGone);

    std::vector<NodeId> widgets;
    for (const Element &e : frame.changed)
        if (std::holds_alternative<WidgetLook>(e.look))
            widgets.push_back(e.id);
    const bool isTreeNew = !frame.changed.empty() || !frame.removed.empty();
    const auto dirty = m_tree.apply(std::move(frame.changed), frame.removed, *this);
    for (auto it = dirty.begin(); it != dirty.end(); ++it)
        if (Window *window = this->window(it.key()))
            window->drawAgain(it.value());
    if (isTreeNew)
        for (const auto &[id, window] : m_windows)
            window->treeChanged();
    tellAccess(*this, widgets, frame.removed);
    if (frame.typing) {
        m_typing = *frame.typing;
        for (const auto &[id, window] : m_windows)
            window->typingChanged();
    }
    for (const QString &key : frame.keys)
        m_tree.key(key);

    for (const NodeId id : frame.closed) {
        const auto it = m_windows.find(id);
        if (it == m_windows.end())
            continue;
        m_dialogs.windowCloses(id);
        // Qt would delete those that belong to it.
        for (const auto &[other, window] : m_windows)
            if (window->parentWidget() == it->second.get())
                window->leaveParent();
        m_windows.erase(it);
    }
    m_dialogs.apply(frame.dialogs, frame.dialogsGone);
    for (const ImageId id : frame.unused)
        m_drawing.pictures.remove(id);
    for (const WindowAsk &ask : frame.asked)
        if (Window *window = this->window(ask.window))
            window->ask(ask);
    if (frame.cursor) {
        const QCursor cursor = cursorOf(*frame.cursor);
        for (const auto &[id, window] : m_windows)
            window->setCursor(cursor);
        m_cursor = cursor;
    }
}

void Host::takePicture()
{
    const Node *node = m_tree.find(m_pictured);
    Window *first = window(m_pictured);
    if (!first || !node || node->element.children.empty())
        return;
    if (!first->grab().save(m_picture))
        qWarning() << "The picture can't be written to" << m_picture;
    m_picture.clear();
    if (qEnvironmentVariable("BYO_HOST_SHOT_EXIT") == QLatin1String("1"))
        QCoreApplication::exit(0);
}
