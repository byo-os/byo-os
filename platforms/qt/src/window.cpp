#include "window.h"

#include "host.h"
#include "keys.h"
#include "widgets/widget.h"

#include <QCloseEvent>
#include <QGuiApplication>
#include <QHelpEvent>
#include <QInputMethodEvent>
#include <QLineF>
#include <QMouseEvent>
#include <QNativeGestureEvent>
#include <QPaintEvent>
#include <QPainter>
#include <QScreen>
#include <QTouchEvent>
#include <QToolTip>
#include <QWheelEvent>
#include <QWindow>

#include <algorithm>
#include <cmath>
#include <utility>

namespace {

Qt::WindowFlags flagsOf(const WindowState &state, bool hasParent)
{
    // Desktops put dialogs in the middle of their parent, and leave them out of their lists of windows. Those that aren't modal
    // are panels, which KDE also has as dialogs: windows for tools would go away with the focus there.
    Qt::WindowFlags flags = hasParent || state.isModal ? Qt::Dialog : Qt::Window;
    // Content below the title bar isn't possible with Qt 6.4, so there is an ordinary one with `overlay`.
    if (state.decorations == QLatin1String("none"))
        flags |= Qt::FramelessWindowHint;
    return flags;
}

QSize whole(const QSizeF &size)
{
    return {int(std::ceil(size.width())), int(std::ceil(size.height()))};
}

const char *nameOf(Qt::MouseButton button)
{
    switch (button) {
    case Qt::LeftButton: return "left";
    case Qt::RightButton: return "right";
    case Qt::MiddleButton: return "middle";
    case Qt::BackButton: return "back";
    case Qt::ForwardButton: return "forward";
    default: return nullptr;
    }
}

Qt::Edges edgesOf(const QString &name)
{
    Qt::Edges edges;
    if (name.contains(QLatin1String("top")))
        edges |= Qt::TopEdge;
    if (name.contains(QLatin1String("bottom")))
        edges |= Qt::BottomEdge;
    if (name.contains(QLatin1String("left")))
        edges |= Qt::LeftEdge;
    if (name.contains(QLatin1String("right")))
        edges |= Qt::RightEdge;
    return edges;
}

} // namespace

Window::Window(Host &host, const WindowState &state)
    : m_host(host)
    , m_id(state.id)
{
    if (state.decorations == QLatin1String("none"))
        setAttribute(Qt::WA_TranslucentBackground);
    setAttribute(Qt::WA_AcceptTouchEvents);
    setAttribute(Qt::WA_InputMethodEnabled);
    setMouseTracking(true);
    setFocusPolicy(Qt::StrongFocus);
}

void Window::apply(const WindowState &state, Window *parent)
{
    const Qt::WindowFlags flags = flagsOf(state, parent);
    const Qt::WindowModality modality = state.isModal ? (parent ? Qt::WindowModal : Qt::ApplicationModal) : Qt::NonModal;
    // All of these hide a window, so only do it if they have changed.
    if (parentWidget() != parent || !m_isShown)
        setParent(parent, flags);
    else if ((windowFlags() ^ flags) & (Qt::WindowType_Mask | Qt::FramelessWindowHint))
        setWindowFlags(flags);
    // It counts from the next time on that the window is shown.
    if (modality != windowModality()) {
        hide();
        setWindowModality(modality);
    }
    setWindowTitle(state.title);

    const QRect before = geometry();
    const QSize size = whole(state.size);
    const bool isLarge = windowState() & (Qt::WindowMaximized | Qt::WindowFullScreen);
    const QSize now = state.isNewSize && !isLarge ? size : contentSize();
    if (state.isResizable) {
        const auto most = [](const std::optional<double> &v) {
            return v ? std::min(int(std::ceil(*v)), QWIDGETSIZE_MAX) : QWIDGETSIZE_MAX;
        };
        m_least = whole(state.min);
        m_most = {most(state.maxWidth), most(state.maxHeight)};
    } else {
        m_least = m_most = now;
    }
    setLimits();
    if (now != contentSize())
        resize(now.width(), now.height() + m_above);
    if (m_isShown) {
        stayInMiddle(before);
    } else {
        m_isShown = true;
        // Without a window, it isn't known how many pixels it has.
        winId();
        connect(windowHandle(), &QWindow::screenChanged, this, [this] {
            placeBar();
            sendSize();
        });
        sendSize();
    }
    if (isHidden())
        show();
}

void Window::setLimits()
{
    setMinimumSize(m_least.width(), m_least.height() + m_above);
    setMaximumSize(m_most.width(), std::min(m_most.height() + m_above, QWIDGETSIZE_MAX));
}

void Window::setBar(QMenuBar *bar)
{
    if (bar && bar != m_bar) {
        // What is done in it isn't for the content, and neither is the cursor of that for the bar.
        bar->setAttribute(Qt::WA_NoMousePropagation);
        bar->setCursor(Qt::ArrowCursor);
        bar->setAutoFillBackground(testAttribute(Qt::WA_TranslucentBackground));
        bar->installEventFilter(this);
    }
    m_bar = bar;
    placeBar();
}

void Window::placeBar()
{
    int above = 0;
    // One that the desktop shows somewhere else takes no space.
    if (m_bar && !m_bar->isHidden() && !m_bar->isNativeMenuBar()) {
        m_bar->ensurePolished();
        above = std::max(m_bar->heightForWidth(width()), 0);
        // Otherwise, with sizes such as 1.25, lines of the content could be between two pixels.
        const auto isWhole = [this](int height) {
            const double pixels = height * devicePixelRatioF();
            return std::abs(pixels - std::round(pixels)) < 0.01;
        };
        for (int more = 0; more < 4; ++more) {
            if (isWhole(above + more)) {
                above += more;
                break;
            }
        }
        m_bar->setGeometry(0, 0, width(), above);
    }
    if (above == m_above)
        return;
    // The content stays as large as it is, unless the window can't be larger.
    const QSize wanted(width(), height() + above - m_above);
    m_above = above;
    setLimits();
    if (!(windowState() & (Qt::WindowMaximized | Qt::WindowFullScreen)))
        resize(wanted);
    sendSize();
    updateMicroFocus();
    QWidget::update();
}

void Window::stayInMiddle(const QRect &before)
{
    // Desktops put a dialog in the middle of its parent when it appears. But how high it is can depend on what is in it, which is
    // only known later.
    if (!parentWidget() || m_isUsed || size() == before.size())
        return;
    QRect now = frameGeometry();
    // Before it is on the screen, nobody has said where the desktop puts it.
    const bool isPlaced = windowHandle() && windowHandle()->isExposed();
    const QPoint middle = isPlaced ? before.center() : parentWidget()->geometry().center();
    now.translate(middle - geometry().center());
    // Its title has to stay on the screen.
    if (const QScreen *screen = this->screen()) {
        const QRect all = screen->availableGeometry();
        now.moveLeft(std::max(std::min(now.left(), all.right() + 1 - now.width()), all.left()));
        now.moveTop(std::max(std::min(now.top(), all.bottom() + 1 - now.height()), all.top()));
    }
    move(now.topLeft());
}

void Window::leaveParent()
{
    setParent(nullptr, (windowFlags() & ~Qt::WindowType_Mask) | Qt::Window);
    show();
}

void Window::ask(const WindowAsk &ask)
{
    if (ask.what == QLatin1String("minimize")) {
        showMinimized();
    } else if (ask.what == QLatin1String("maximize")) {
        showMaximized();
    } else if (ask.what == QLatin1String("restore")) {
        showNormal();
    } else if (ask.what == QLatin1String("fullscreen")) {
        showFullScreen();
    } else if (ask.what == QLatin1String("raise")) {
        if (isMinimized())
            setWindowState(windowState() & ~Qt::WindowMinimized);
        raise();
        activateWindow();
    } else if (ask.what == QLatin1String("move") || ask.what == QLatin1String("resize")) {
        const bool isMove = ask.what == QLatin1String("move");
        QWindow *window = windowHandle();
        const bool has = window && (isMove ? window->startSystemMove() : window->startSystemResize(edgesOf(ask.edge)));
        // From now on, the desktop has the pointer, and doesn't say when it is released.
        if (has && (m_buttons & Qt::LeftButton))
            button(Qt::LeftButton, false);
    }
}

void Window::drawAgain(const QRectF &rect)
{
    // Edges can be a bit soft.
    QWidget::update(rect.toAlignedRect().adjusted(-1, -1, 1, 1).translated(0, m_above));
}

void Window::treeChanged()
{
    if (m_pressed != 0 && !m_host.tree().widget(m_pressed))
        m_pressed = 0;
    if (m_finger.id >= 0 && !m_host.tree().widget(m_finger.widget))
        m_finger = {};
    if (m_mouse && m_pressed == 0)
        setHovered(*m_mouse);
}

void Window::paintEvent(QPaintEvent *event)
{
    // Qt only says since 6.6 that there are more or fewer pixels now.
    if (devicePixelRatioF() != m_sentRatio)
        sendSize();
    QPainter painter(this);
    const QRect content(QPoint(), contentSize());
    painter.translate(0, m_above);
    if (m_above > 0)
        painter.setClipRect(content);
    m_host.drawing().draw(painter, m_host.tree(), m_id, event->region().translated(0, -m_above) & content);
}

void Window::sendSize()
{
    const double ratio = devicePixelRatioF();
    const QSize size = contentSize();
    if (size == m_sentSize && ratio == m_sentRatio)
        return;
    m_sentSize = size;
    m_sentRatio = ratio;
    m_host.input(m_id, "resize", {{"width", size.width()}, {"height", size.height()}, {"scale", ratio}});
}

void Window::sendState()
{
    // `WindowActive` is in it, too.
    const Qt::WindowStates state = windowState() & (Qt::WindowMinimized | Qt::WindowMaximized | Qt::WindowFullScreen);
    if (state == m_sentState)
        return;
    m_sentState = state;
    m_host.input(m_id, "state",
                 {{"fullscreen", state.testFlag(Qt::WindowFullScreen)},
                  {"maximized", state.testFlag(Qt::WindowMaximized)},
                  {"minimized", state.testFlag(Qt::WindowMinimized)}});
}

void Window::resizeEvent(QResizeEvent *)
{
    if (m_bar && m_above > 0)
        m_bar->setGeometry(0, 0, width(), m_above);
    // Before it is ready, it has sizes that nobody has asked for.
    if (m_isShown)
        sendSize();
}

void Window::closeEvent(QCloseEvent *event)
{
    // It stays until its object is gone.
    event->ignore();
    m_host.input(m_id, "close");
}

Widget *Window::widgetAt(QPointF at) const
{
    const auto found = m_host.tree().hit(m_id, at);
    Widget *widget = found ? m_host.tree().widget(*found) : nullptr;
    return widget && !widget->isBehind() ? widget : nullptr;
}

QPointF Window::inside(NodeId id, QPointF at) const
{
    const auto place = m_host.tree().place(id);
    return place ? place->toWindow.inverted().map(at) : at;
}

void Window::setHovered(NodeId id, NodeId behind)
{
    const auto change = [this](NodeId &old, NodeId now) {
        if (old == now)
            return;
        if (Widget *widget = m_host.tree().widget(old))
            widget->leave();
        old = now;
    };
    change(m_hovered, id);
    change(m_behind, behind);
}

void Window::setHovered(QPointF at)
{
    Widget *widget = widgetAt(at);
    Widget *behind = m_host.tree().behind(m_id, at);
    setHovered(widget ? widget->id() : 0, behind ? behind->id() : 0);
    for (Widget *each : {widget, behind})
        if (each)
            each->hover(inside(each->id(), at));
}

void Window::pointer(QPointF at)
{
    m_mouse = at;
    m_host.input(m_id, "pointer", {{"x", at.x()}, {"y", at.y()}});
}

void Window::button(Qt::MouseButton button, bool isDown)
{
    const char *name = nameOf(button);
    if (!name || m_buttons.testFlag(button) == isDown)
        return;
    m_buttons.setFlag(button, isDown);
    m_host.input(m_id, "button", {{"button", name}, {"down", isDown}});
}

void Window::keepDown(Qt::MouseButtons down)
{
    if (!(down & Qt::LeftButton))
        m_pressed = 0;
    for (const Qt::MouseButton each : {Qt::LeftButton, Qt::RightButton, Qt::MiddleButton, Qt::BackButton, Qt::ForwardButton})
        if (!down.testFlag(each))
            button(each, false);
}

void Window::mouseMoveEvent(QMouseEvent *event)
{
    const QPointF at = toContent(event->position());
    // A menu that has opened since may have got the release.
    keepDown(event->buttons());
    if (Widget *widget = m_host.tree().widget(m_pressed)) {
        m_mouse = at;
        widget->drag(inside(m_pressed, at));
        return;
    }
    // While something of the engine is dragged, no widget is.
    if (m_buttons)
        setHovered(0, 0);
    else
        setHovered(at);
    pointer(at);
}

void Window::mousePressEvent(QMouseEvent *event)
{
    const QPointF at = toContent(event->position());
    m_isUsed = true;
    QToolTip::hideText();
    pointer(at);
    Widget *widget = m_buttons ? nullptr : widgetAt(at);
    if (widget && event->button() == Qt::LeftButton) {
        setHovered(at);
        m_pressed = widget->id();
        widget->press(inside(m_pressed, at));
        return;
    }
    button(event->button(), true);
}

void Window::mouseReleaseEvent(QMouseEvent *event)
{
    const QPointF at = toContent(event->position());
    if (m_pressed != 0 && event->button() == Qt::LeftButton) {
        const NodeId id = std::exchange(m_pressed, 0);
        if (Widget *widget = m_host.tree().widget(id))
            widget->release(inside(id, at));
        setHovered(at);
        pointer(at);
        return;
    }
    pointer(at);
    button(event->button(), false);
    if (!m_buttons)
        setHovered(at);
}

void Window::leaveEvent(QEvent *)
{
    if (m_pressed == 0 && !m_buttons)
        pointerLeaves();
}

void Window::pointerLeaves()
{
    // It can be a menu that it has left for, and then the window.
    if (!m_mouse)
        return;
    m_mouse.reset();
    setHovered(0, 0);
    m_host.input(m_id, "leave");
}

void Window::wheelEvent(QWheelEvent *event)
{
    // The numbers of pixels from X11 aren't reliable, as Qt says.
    static const bool isX11 = QGuiApplication::platformName() == QLatin1String("xcb");
    const Qt::ScrollPhase phase = event->phase();
    const bool hasPixels = !event->pixelDelta().isNull() && !isX11 && phase != Qt::NoScrollPhase;
    // The first and last ones often have no distance.
    if (hasPixels || phase == Qt::NoScrollPhase || !event->angleDelta().isNull())
        m_isExactScroll = hasPixels;
    const QPointF by = m_isExactScroll ? QPointF(event->pixelDelta()) : QPointF(event->angleDelta()) / 120;
    const char *name = "move";
    if (phase == Qt::ScrollBegin)
        name = "start";
    else if (phase == Qt::ScrollEnd)
        name = "end";
    pointer(toContent(event->position()));
    m_host.input(m_id, "scroll",
                 {{"x", by.x()}, {"y", by.y()}, {"is_exact", m_isExactScroll}, {"phase", name}});
    event->accept();
}

void Window::key(QKeyEvent *event, bool isDown)
{
    // X11 also has a release for each time that a key repeats.
    if (!isDown && event->isAutoRepeat())
        return;
    event->accept();
    // The menu bar passes on those that it has no use for.
    if (m_bar && m_bar->hasFocus())
        return;
    const QString name = keyOf(*event), code = codeOf(*event);
    if (isDown)
        m_keys.insert(code, name);
    else if (!m_keys.remove(code))
        // It was pressed in a menu, which has closed because of that.
        return;
    const QString text = textOf(*event);
    m_host.input(m_id, "key",
                 {{"key", name},
                  {"code", code},
                  {"text", isDown && !text.isEmpty() ? QJsonValue(text) : QJsonValue()},
                  {"down", isDown},
                  {"repeat", event->isAutoRepeat()}});
}

void Window::releaseKeys()
{
    const QHash<QString, QString> all = std::exchange(m_keys, {});
    for (auto it = all.begin(); it != all.end(); ++it)
        m_host.input(m_id, "key",
                     {{"key", it.value()}, {"code", it.key()}, {"text", QJsonValue()}, {"down", false}, {"repeat", false}});
}

void Window::releaseAll()
{
    releaseKeys();
    keepDown(Qt::NoButton);
    cancelFingers();
    pointerLeaves();
}

void Window::losesInput()
{
    // The button that opens a menu was pressed, and the menu gets the release.
    for (const NodeId id : {std::exchange(m_pressed, 0), std::exchange(m_finger, {}).widget})
        if (Widget *widget = m_host.tree().widget(id))
            widget->cancel();
    releaseAll();
}

void Window::focusOutEvent(QFocusEvent *event)
{
    // The window is still active then, so nobody else tells the engine.
    if (event->reason() == Qt::PopupFocusReason)
        releaseAll();
    else if (event->reason() == Qt::MenuBarFocusReason)
        releaseKeys();
    QWidget::focusOutEvent(event);
}

void Window::keyPressEvent(QKeyEvent *event)
{
    m_isUsed = true;
    key(event, true);
}

void Window::keyReleaseEvent(QKeyEvent *event)
{
    key(event, false);
}

void Window::inputMethodEvent(QInputMethodEvent *event)
{
    if (const QString text = event->commitString(); !text.isEmpty()) {
        m_host.input(m_id, "text", {{"text", text}});
        m_isComposing = false;
    }
    const QString unfinished = event->preeditString();
    if (m_isComposing || !unfinished.isEmpty()) {
        qsizetype caret = unfinished.size();
        for (const QInputMethodEvent::Attribute &each : event->attributes())
            if (each.type == QInputMethodEvent::Cursor)
                caret = std::clamp<qsizetype>(each.start, 0, unfinished.size());
        // The engine counts characters, not halves of them.
        const qsizetype characters = unfinished.left(caret).toUcs4().size();
        m_host.input(m_id, "compose", {{"text", unfinished}, {"caret", characters}});
        m_isComposing = !unfinished.isEmpty();
    }
    event->accept();
}

QVariant Window::inputMethodQuery(Qt::InputMethodQuery query) const
{
    const Typing &typing = m_host.typing();
    switch (query) {
    case Qt::ImEnabled:
        return typing.isOn;
    case Qt::ImCursorRectangle: {
        // Without a caret, what an input method shows is below the whole field.
        const auto [window, rect] = typing.node ? m_host.place(*typing.node) : std::pair<QWidget *, QRectF>();
        if (window != this)
            return QRectF();
        return typing.caret ? typing.caret->translated(rect.topLeft()) : rect;
    }
    case Qt::ImHints: {
        Qt::InputMethodHints hints = Qt::ImhNone;
        if (typing.purpose == "password")
            hints = Qt::ImhHiddenText | Qt::ImhSensitiveData | Qt::ImhNoPredictiveText | Qt::ImhNoAutoUppercase;
        else if (typing.purpose == "email")
            hints = Qt::ImhEmailCharactersOnly;
        else if (typing.purpose == "number")
            hints = Qt::ImhFormattedNumbersOnly;
        else if (typing.purpose == "url")
            hints = Qt::ImhUrlCharactersOnly;
        return QVariant::fromValue(hints);
    }
    default:
        return QWidget::inputMethodQuery(query);
    }
}

void Window::typingChanged()
{
    updateMicroFocus();
}

void Window::finger(int id, const char *phase, QPointF at)
{
    m_host.input(m_id, "touch", {{"finger", id}, {"phase", phase}, {"x", at.x()}, {"y", at.y()}});
}

void Window::cancelFingers()
{
    const QHash<int, QPointF> all = std::exchange(m_fingers, {});
    for (auto it = all.begin(); it != all.end(); ++it)
        finger(it.key(), "cancel", it.value());
}

void Window::touch(QTouchEvent *event)
{
    /// How far a finger can move and still press something
    constexpr double SLACK = 10;
    m_isUsed = true;
    const bool isCancelled = event->type() == QEvent::TouchCancel;
    for (const QEventPoint &point : event->points()) {
        const int id = point.id();
        const QPointF at = toContent(point.position());
        Widget *held = id == m_finger.id ? m_host.tree().widget(m_finger.widget) : nullptr;
        if (isCancelled) {
            if (held)
                held->cancel();
            continue;
        }
        switch (point.state()) {
        case QEventPoint::Pressed:
            if (Widget *widget = widgetAt(at); widget && m_finger.id < 0) {
                m_finger = {id, widget->id(), at};
                widget->press(inside(widget->id(), at));
            } else {
                m_fingers.insert(id, at);
                finger(id, "start", at);
            }
            break;
        case QEventPoint::Updated:
            if (held && !held->isDragged() && QLineF(m_finger.start, at).length() > SLACK) {
                // It scrolls, so the engine gets it as if it had been its own from the start.
                held->cancel();
                const QPointF start = m_finger.start;
                m_finger = {};
                m_fingers.insert(id, start);
                finger(id, "start", start);
                finger(id, "move", at);
            } else if (held) {
                held->drag(inside(held->id(), at));
            } else if (m_fingers.contains(id)) {
                m_fingers[id] = at;
                finger(id, "move", at);
            }
            break;
        case QEventPoint::Released:
            if (held) {
                m_finger = {};
                held->release(inside(held->id(), at));
                held->leave();
            } else if (m_fingers.remove(id)) {
                finger(id, "end", at);
            }
            break;
        default:
            break;
        }
    }
    if (isCancelled) {
        m_finger = {};
        cancelFingers();
    }
    event->accept();
}

bool Window::event(QEvent *event)
{
    switch (event->type()) {
    case QEvent::TouchBegin:
    case QEvent::TouchUpdate:
    case QEvent::TouchEnd:
    case QEvent::TouchCancel:
        touch(static_cast<QTouchEvent *>(event));
        return true;
    case QEvent::NativeGesture: {
        const auto *gesture = static_cast<QNativeGestureEvent *>(event);
        if (gesture->gestureType() != Qt::ZoomNativeGesture)
            break;
        m_host.input(m_id, "pinch", {{"by", gesture->value()}});
        return true;
    }
    case QEvent::ToolTip: {
        const auto *help = static_cast<QHelpEvent *>(event);
        const QPointF at = toContent(help->pos());
        const Widget *widget = at.y() < 0 ? nullptr : widgetAt(at);
        if (!widget && at.y() >= 0)
            widget = m_host.tree().behind(m_id, at);
        const QString hint = widget ? widget->tooltip() : QString();
        if (hint.isEmpty())
            QToolTip::hideText();
        else
            // It would show HTML otherwise.
            QToolTip::showText(help->globalPos(), hint.toHtmlEscaped(), this,
                               m_host.tree().visible(widget->id()).toAlignedRect().translated(0, m_above));
        return true;
    }
    case QEvent::WindowActivate:
    case QEvent::WindowDeactivate:
        // The engine lets go of all keys itself then.
        m_keys.clear();
        m_host.input(m_id, "focus", {{"is_focused", event->type() == QEvent::WindowActivate}});
        // Styles draw widgets differently then.
        QWidget::update();
        break;
    case QEvent::WindowStateChange:
        sendState();
        break;
    case QEvent::ApplicationPaletteChange:
    case QEvent::ThemeChange:
        m_host.surroundingsChanged();
        break;
    case QEvent::StyleChange:
        // Toolbars have another height then, and so has the menu bar, once it has the style, too.
        m_host.surroundingsChanged();
        QMetaObject::invokeMethod(this, &Window::placeBar, Qt::QueuedConnection);
        QWidget::update();
        break;
    case QEvent::LayoutRequest:
        placeBar();
        break;
    case QEvent::PaletteChange:
        QWidget::update();
        break;
    default:
        break;
    }
    return QWidget::event(event);
}

bool Window::eventFilter(QObject *object, QEvent *event)
{
    // Qt doesn't say that the pointer leaves a widget if it goes to one in it.
    if (object == m_bar && event->type() == QEvent::Enter && m_pressed == 0 && !m_buttons)
        pointerLeaves();
    return QWidget::eventFilter(object, event);
}
