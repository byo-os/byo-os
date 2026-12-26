/* Loaded into apps with GTK 3 and 4: finds the buttons in their title bars, hides them, and tells
   byo-wayland where they are, so that our own can be there. See ../TOOLKITS.md.

   It does nothing anywhere else than on Wayland, with a compositor that wants to know. */

#include <gtk/gtk.h>
#if GTK_MAJOR_VERSION >= 4
#include <gdk/wayland/gdkwayland.h>
#else
#include <gdk/gdkwayland.h>
#endif
#include <string.h>

#include "byo-window-controls-v1-client-protocol.h"

#define EXPORT __attribute__((visibility("default")))

static struct byo_window_controls_v1 *controls;

static void on_global(void *data, struct wl_registry *registry, uint32_t name,
                      const char *interface, uint32_t version) {
  if (strcmp(interface, byo_window_controls_v1_interface.name) == 0)
    controls = wl_registry_bind(registry, name, &byo_window_controls_v1_interface, 1);
}

static void on_global_remove(void *data, struct wl_registry *registry, uint32_t name) {}

static const struct wl_registry_listener listener = {on_global, on_global_remove};

/* Find out once whether anyone wants to know. */
static gboolean is_wanted(GdkDisplay *display) {
  static gboolean was_asked;
  if (was_asked || !GDK_IS_WAYLAND_DISPLAY(display))
    return controls != NULL;
  was_asked = TRUE;
  struct wl_display *wl = gdk_wayland_display_get_wl_display(display);
  /* GTK mustn't miss anything because of this. */
  struct wl_event_queue *queue = wl_display_create_queue(wl);
  struct wl_display *wrapped = wl_proxy_create_wrapper(wl);
  wl_proxy_set_queue((struct wl_proxy *)wrapped, queue);
  struct wl_registry *registry = wl_display_get_registry(wrapped);
  wl_proxy_wrapper_destroy(wrapped);
  wl_registry_add_listener(registry, &listener, NULL);
  wl_display_roundtrip_queue(wl, queue);
  wl_registry_destroy(registry);
  if (controls)
    wl_proxy_set_queue((struct wl_proxy *)controls, NULL);
  wl_event_queue_destroy(queue);
  return controls != NULL;
}

/* The buttons of a window that were found so far */
typedef struct {
  GdkRectangle place;
  gboolean has[3];
} Found;

static const char *const NAMES[3] = {"close", "minimize", "maximize"};

static gboolean has_class(GtkWidget *widget, const char *name) {
#if GTK_MAJOR_VERSION >= 4
  return gtk_widget_has_css_class(widget, name);
#else
  return gtk_style_context_has_class(gtk_widget_get_style_context(widget), name);
#endif
}

static void add_button(GtkWidget *button, GtkWidget *window, Found *found) {
  GdkRectangle place;
  if (!gtk_widget_get_mapped(button))
    return;
#if GTK_MAJOR_VERSION >= 4
  graphene_rect_t bounds;
  if (!gtk_widget_compute_bounds(button, window, &bounds))
    return;
  place = (GdkRectangle){bounds.origin.x + 0.5, bounds.origin.y + 0.5, bounds.size.width + 0.5,
                         bounds.size.height + 0.5};
#else
  if (!gtk_widget_translate_coordinates(button, window, 0, 0, &place.x, &place.y))
    return;
  place.width = gtk_widget_get_allocated_width(button);
  place.height = gtk_widget_get_allocated_height(button);
#endif
  gboolean is_known = FALSE, is_first = TRUE;
  for (int i = 0; i < 3; i++) {
    is_first = is_first && !found->has[i];
    if (has_class(button, NAMES[i]))
      is_known = found->has[i] = TRUE;
  }
  if (is_known && is_first)
    found->place = place;
  else if (is_known)
    gdk_rectangle_union(&found->place, &place, &found->place);
}

#if GTK_MAJOR_VERSION >= 4
/* Those of dialogs in a window, and of things that aren't shown, don't count. */
static void find(GtkWidget *widget, GtkWidget *window, Found *found) {
  if (!gtk_widget_get_mapped(widget) || (widget != window && GTK_IS_NATIVE(widget)))
    return;
  gboolean is_box = GTK_IS_WINDOW_CONTROLS(widget);
  for (GtkWidget *child = gtk_widget_get_first_child(widget); child;
       child = gtk_widget_get_next_sibling(child)) {
    if (is_box)
      add_button(child, window, found);
    else
      find(child, window, found);
  }
  if (is_box && gtk_widget_get_opacity(widget) > 0)
    gtk_widget_set_opacity(widget, 0);
}
#else
typedef struct {
  GtkWidget *window;
  Found *found;
} Search;

static void find(GtkWidget *widget, gpointer data) {
  Search *search = data;
  if (!gtk_widget_get_mapped(widget))
    return;
  if (GTK_IS_BUTTON(widget) && has_class(widget, "titlebutton")) {
    add_button(widget, search->window, search->found);
    if (gtk_widget_get_opacity(widget) > 0)
      gtk_widget_set_opacity(widget, 0);
  } else if (GTK_IS_CONTAINER(widget)) {
    gtk_container_forall(GTK_CONTAINER(widget), find, data);
  }
}
#endif

static struct wl_surface *surface_of(GtkWidget *window) {
#if GTK_MAJOR_VERSION >= 4
  GdkSurface *surface = gtk_native_get_surface(GTK_NATIVE(window));
  return surface ? gdk_wayland_surface_get_wl_surface(surface) : NULL;
#else
  GdkWindow *surface = gtk_widget_get_window(window);
  return surface ? gdk_wayland_window_get_wl_surface(surface) : NULL;
#endif
}

/* A frame was drawn, so things may be somewhere else. */
static void on_frame(GdkFrameClock *clock, gpointer data) {
  GtkWidget *window = data;
  struct wl_surface *surface = gtk_widget_get_mapped(window) ? surface_of(window) : NULL;
  if (!surface)
    return;
  Found found = {0};
#if GTK_MAJOR_VERSION >= 4
  double x = 0, y = 0;
  find(window, window, &found);
  gtk_native_get_surface_transform(GTK_NATIVE(window), &x, &y);
  found.place.x += (int)(x + 0.5);
  found.place.y += (int)(y + 0.5);
#else
  Search search = {window, &found};
  find(window, &search);
#endif
  GString *buttons = g_string_new(NULL);
  for (int i = 0; i < 3; i++)
    if (found.has[i])
      g_string_append_printf(buttons, "%s%s", buttons->len ? "," : "", NAMES[i]);
  if (!buttons->len)
    found.place = (GdkRectangle){0, 0, 0, 0};
  GdkRectangle place = found.place;
  char *told = g_strdup_printf("%p %d %d %d %d %s", (void *)surface, place.x, place.y, place.width,
                               place.height, buttons->str);
  if (g_strcmp0(told, g_object_get_data(G_OBJECT(window), "byo-controls")) != 0) {
    byo_window_controls_v1_set(controls, surface, place.x, place.y, place.width, place.height,
                               buttons->str);
    wl_display_flush(gdk_wayland_display_get_wl_display(gtk_widget_get_display(window)));
    g_object_set_data_full(G_OBJECT(window), "byo-controls", told, g_free);
  } else {
    g_free(told);
  }
  g_string_free(buttons, TRUE);
}

/* Some widget is shown. */
static gboolean on_map(GSignalInvocationHint *hint, guint count, const GValue *values,
                       gpointer data) {
  GtkWidget *window = g_value_get_object(&values[0]);
  if (!GTK_IS_WINDOW(window) || !is_wanted(gtk_widget_get_display(window)))
    return TRUE;
  GdkFrameClock *clock = gtk_widget_get_frame_clock(window);
  if (clock && g_object_get_data(G_OBJECT(window), "byo-clock") != clock) {
    g_signal_connect_object(clock, "after-paint", G_CALLBACK(on_frame), window, 0);
    g_object_set_data(G_OBJECT(window), "byo-clock", clock);
  }
  return TRUE;
}

static void start(void) {
  static gboolean has_started;
  if (has_started)
    return;
  has_started = TRUE;
  g_type_ensure(GTK_TYPE_WINDOW);
  gpointer class = g_type_class_ref(GTK_TYPE_WIDGET);
  g_signal_add_emission_hook(g_signal_lookup("map", GTK_TYPE_WIDGET), 0, on_map, NULL, NULL);
  g_type_class_unref(class);
}

#if GTK_MAJOR_VERSION >= 4
/* GTK looks for input methods in the folders of GTK_PATH, and loads what is there before there is
   any window. This isn't one, so it doesn't say that it is. */
EXPORT void g_io_module_load(GIOModule *module) {
  g_type_module_use(G_TYPE_MODULE(module));
  start();
}
EXPORT void g_io_module_unload(GIOModule *module) {}
EXPORT char **g_io_module_query(void) { return g_new0(char *, 1); }
#else
/* One of GTK_MODULES */
EXPORT void gtk_module_init(int *argc, char ***argv) { start(); }
EXPORT const char *g_module_check_init(GModule *module) {
  g_module_make_resident(module);
  return NULL;
}
#endif
