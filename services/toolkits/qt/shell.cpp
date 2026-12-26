#include "shell.h"

#include <QGuiApplication>
#include <QHash>
#include <QWindow>
#include <qpa/qplatformnativeinterface.h>

#ifdef BYO_WAYLAND
#include <cstring>
#include <memory>

#include "gtk-shell-client-protocol.h"
#include "xdg-foreign-unstable-v2-client-protocol.h"

namespace {

struct Globals {
    wl_display *display = nullptr;
    // Qt mustn't miss anything because of us.
    wl_event_queue *queue = nullptr;
    gtk_shell1 *shell = nullptr;
    zxdg_exporter_v2 *exporter = nullptr;
};

void onGlobal(void *data, wl_registry *registry, uint32_t name, const char *interface, uint32_t)
{
    auto *globals = static_cast<Globals *>(data);
    if (std::strcmp(interface, gtk_shell1_interface.name) == 0) {
        void *it = wl_registry_bind(registry, name, &gtk_shell1_interface, 1);
        globals->shell = static_cast<gtk_shell1 *>(it);
    } else if (std::strcmp(interface, zxdg_exporter_v2_interface.name) == 0) {
        void *it = wl_registry_bind(registry, name, &zxdg_exporter_v2_interface, 1);
        globals->exporter = static_cast<zxdg_exporter_v2 *>(it);
    }
}

void onGlobalRemove(void *, wl_registry *, uint32_t) {}

const wl_registry_listener registryListener = {onGlobal, onGlobalRemove};

Globals &globals()
{
    static Globals all;
    static bool wasAsked = false;
    if (wasAsked)
        return all;
    wasAsked = true;
    if (!QGuiApplication::platformName().startsWith(QLatin1String("wayland")))
        return all;
    auto *native = QGuiApplication::platformNativeInterface();
    all.display = static_cast<wl_display *>(native->nativeResourceForIntegration("wl_display"));
    if (!all.display)
        return all;
    all.queue = wl_display_create_queue(all.display);
    auto *wrapped = static_cast<wl_display *>(wl_proxy_create_wrapper(all.display));
    wl_proxy_set_queue(reinterpret_cast<wl_proxy *>(wrapped), all.queue);
    wl_registry *registry = wl_display_get_registry(wrapped);
    wl_proxy_wrapper_destroy(wrapped);
    wl_registry_add_listener(registry, &registryListener, &all);
    wl_display_roundtrip_queue(all.display, all.queue);
    wl_registry_destroy(registry);
    return all;
}

wl_surface *surfaceOf(QWindow *window)
{
    if (!window || !window->handle())
        return nullptr;
    auto *native = QGuiApplication::platformNativeInterface();
    return static_cast<wl_surface *>(native->nativeResourceForWindow("surface", window));
}

void onHandle(void *data, zxdg_exported_v2 *, const char *handle)
{
    *static_cast<QString *>(data) = QString::fromUtf8(handle);
}

const zxdg_exported_v2_listener exportedListener = {onHandle};

struct Exported {
    zxdg_exported_v2 *it;
    QString handle;
};

QHash<QWindow *, Exported> &known()
{
    static QHash<QWindow *, Exported> all;
    return all;
}

// The name works for as long as this object is there.
void forget(QWindow *window)
{
    const auto found = known().constFind(window);
    if (found != known().constEnd()) {
        zxdg_exported_v2_destroy(found->it);
        known().erase(found);
    }
}

QString exported(QWindow *window)
{
    const auto found = known().constFind(window);
    if (found != known().constEnd())
        return found->handle;
    Globals &all = globals();
    wl_surface *surface = surfaceOf(window);
    if (!all.exporter || !surface)
        return {};
    QString handle;
    zxdg_exported_v2 *it = zxdg_exporter_v2_export_toplevel(all.exporter, surface);
    zxdg_exported_v2_add_listener(it, &exportedListener, &handle);
    wl_display_roundtrip_queue(all.display, all.queue);
    known().insert(window, {it, handle});
    // It has another surface if it is shown again.
    auto once = std::make_shared<QMetaObject::Connection>();
    *once = QObject::connect(window, &QWindow::visibleChanged, window, [once, window](bool isVisible) {
        if (!isVisible) {
            forget(window);
            QObject::disconnect(*once);
        }
    });
    QObject::connect(window, &QObject::destroyed, [window] { forget(window); });
    return handle;
}

}
#endif

void Shell::setModal(QWindow *window)
{
#ifdef BYO_WAYLAND
    Globals &all = globals();
    wl_surface *surface = surfaceOf(window);
    if (!all.shell || !surface)
        return;
    gtk_surface1 *it = gtk_shell1_get_gtk_surface(all.shell, surface);
    gtk_surface1_set_modal(it);
    gtk_surface1_destroy(it);
#else
    Q_UNUSED(window);
#endif
}

QString Shell::nameFor(QWindow *window)
{
    if (!window)
        return {};
    if (QGuiApplication::platformName() == QLatin1String("xcb"))
        return QStringLiteral("x11:") + QString::number(window->winId(), 16);
#ifdef BYO_WAYLAND
    const QString handle = exported(window);
    if (!handle.isEmpty())
        return QStringLiteral("wayland:") + handle;
#endif
    return {};
}
