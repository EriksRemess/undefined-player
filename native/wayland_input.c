#include "wayland_input.h"
#include "input_geometry.h"

#include <SDL3/SDL.h>
#include <wayland-client.h>
#include "xdg-shell-client-protocol.h"

#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define BTN_LEFT 0x110
#define BTN_RIGHT 0x111
#define DOUBLE_CLICK_MS 400
#define DOUBLE_CLICK_DISTANCE 8.0

struct UpWaylandInput {
    SDL_Window *window;
    struct wl_display *display;
    struct wl_registry *registry;
    struct wl_compositor *compositor;
    struct wl_seat *seat;
    uint32_t seat_id;
    struct wl_pointer *pointer;
    struct wl_surface *surface;
    struct xdg_toplevel *toplevel;
    double x;
    double y;
    uint32_t last_click_time;
    double last_click_x;
    double last_click_y;
    bool focused;
    bool ready;
    char error[256];
};

static void pointer_enter(void *data, struct wl_pointer *pointer,
                          uint32_t serial, struct wl_surface *surface,
                          wl_fixed_t x, wl_fixed_t y)
{
    (void) pointer;
    (void) serial;
    UpWaylandInput *input = data;
    input->focused = surface == input->surface;
    input->x = wl_fixed_to_double(x);
    input->y = wl_fixed_to_double(y);
}

static void pointer_leave(void *data, struct wl_pointer *pointer,
                          uint32_t serial, struct wl_surface *surface)
{
    (void) pointer;
    (void) serial;
    UpWaylandInput *input = data;
    if (surface == input->surface)
        input->focused = false;
}

static void pointer_motion(void *data, struct wl_pointer *pointer,
                           uint32_t time, wl_fixed_t x, wl_fixed_t y)
{
    (void) pointer;
    (void) time;
    UpWaylandInput *input = data;
    input->x = wl_fixed_to_double(x);
    input->y = wl_fixed_to_double(y);
}

static void pointer_button(void *data, struct wl_pointer *pointer,
                           uint32_t serial, uint32_t time, uint32_t button,
                           uint32_t state)
{
    (void) pointer;
    UpWaylandInput *input = data;
    if (!input->focused || state != WL_POINTER_BUTTON_STATE_PRESSED)
        return;

    if (button == BTN_RIGHT) {
        input->last_click_time = 0;
        // Use the actual press serial and surface-local coordinates. The
        // compositor decides which actions to offer, or whether to show a menu.
        xdg_toplevel_show_window_menu(input->toplevel, input->seat, serial,
                                     (int32_t) input->x, (int32_t) input->y);
        return;
    }
    if (button != BTN_LEFT)
        return;

    // Rust owns the same close, resize, and scrubber regions used by SDL
    // and playback. Only content clicks may start a compositor window move.
    int width = 0, height = 0, pixel_width = 0, pixel_height = 0;
    if (!SDL_GetWindowSize(input->window, &width, &height) ||
        !SDL_GetWindowSizeInPixels(input->window, &pixel_width, &pixel_height) ||
        up_input_hit_test_rounded(input->x, input->y, width, height,
                           pixel_width, pixel_height,
                           SDL_GetFloatProperty(SDL_GetWindowProperties(input->window),
                                                UP_CORNER_RADIUS_PROPERTY, 0.0f)) != UP_HIT_CONTENT) {
        input->last_click_time = 0;
        return;
    }

    if (SDL_GetBooleanProperty(SDL_GetWindowProperties(input->window), UP_LAUNCHER_PROPERTY, false) &&
        up_launcher_hit(input->x, input->y, width, height, pixel_width, pixel_height)) {
        input->last_click_time = 0;
        return;
    }
    const uint32_t elapsed = time - input->last_click_time;
    const double dx = input->x - input->last_click_x;
    const double dy = input->y - input->last_click_y;
    const bool double_click = input->last_click_time &&
                              elapsed <= DOUBLE_CLICK_MS &&
                              hypot(dx, dy) <= DOUBLE_CLICK_DISTANCE;
    input->last_click_time = double_click ? 0 : time;
    input->last_click_x = input->x;
    input->last_click_y = input->y;

    if (!double_click)
        xdg_toplevel_move(input->toplevel, input->seat, serial);
}

static void pointer_axis(void *data, struct wl_pointer *pointer, uint32_t time,
                         uint32_t axis, wl_fixed_t value)
{
    (void) data; (void) pointer; (void) time; (void) axis; (void) value;
}

static void pointer_frame(void *data, struct wl_pointer *pointer)
{
    (void) data; (void) pointer;
}

static void pointer_axis_source(void *data, struct wl_pointer *pointer,
                                uint32_t source)
{
    (void) data; (void) pointer; (void) source;
}

static void pointer_axis_stop(void *data, struct wl_pointer *pointer,
                              uint32_t time, uint32_t axis)
{
    (void) data; (void) pointer; (void) time; (void) axis;
}

static void pointer_axis_discrete(void *data, struct wl_pointer *pointer,
                                  uint32_t axis, int32_t discrete)
{
    (void) data; (void) pointer; (void) axis; (void) discrete;
}

static void pointer_axis_value120(void *data, struct wl_pointer *pointer,
                                  uint32_t axis, int32_t value120)
{
    (void) data; (void) pointer; (void) axis; (void) value120;
}

static void pointer_axis_relative_direction(void *data,
                                             struct wl_pointer *pointer,
                                             uint32_t axis,
                                             uint32_t direction)
{
    (void) data; (void) pointer; (void) axis; (void) direction;
}

static const struct wl_pointer_listener pointer_listener = {
    .enter = pointer_enter,
    .leave = pointer_leave,
    .motion = pointer_motion,
    .button = pointer_button,
    .axis = pointer_axis,
    .frame = pointer_frame,
    .axis_source = pointer_axis_source,
    .axis_stop = pointer_axis_stop,
    .axis_discrete = pointer_axis_discrete,
    .axis_value120 = pointer_axis_value120,
    .axis_relative_direction = pointer_axis_relative_direction,
};

static void release_pointer(UpWaylandInput *input)
{
    if (!input->pointer)
        return;
    if (wl_pointer_get_version(input->pointer) >= WL_POINTER_RELEASE_SINCE_VERSION)
        wl_pointer_release(input->pointer);
    else
        wl_pointer_destroy(input->pointer);
    input->pointer = NULL;
    input->focused = false;
    input->last_click_time = 0;
}

static void seat_capabilities(void *data, struct wl_seat *seat,
                              uint32_t capabilities)
{
    UpWaylandInput *input = data;
    if (!(capabilities & WL_SEAT_CAPABILITY_POINTER)) {
        release_pointer(input);
    } else if (!input->pointer) {
        input->pointer = wl_seat_get_pointer(seat);
        if (input->pointer)
            wl_pointer_add_listener(input->pointer, &pointer_listener, input);
    }
}

static void seat_name(void *data, struct wl_seat *seat, const char *name)
{
    (void) data; (void) seat; (void) name;
}

static const struct wl_seat_listener seat_listener = {
    .capabilities = seat_capabilities,
    .name = seat_name,
};

static void registry_global(void *data, struct wl_registry *registry,
                            uint32_t name, const char *interface,
                            uint32_t version)
{
    UpWaylandInput *input = data;
    if (!input->compositor && !strcmp(interface, wl_compositor_interface.name))
        input->compositor = wl_registry_bind(registry, name, &wl_compositor_interface, 1);
    if (!input->seat && !strcmp(interface, wl_seat_interface.name)) {
        const uint32_t supported = version < 9 ? version : 9;
        input->seat = wl_registry_bind(registry, name, &wl_seat_interface,
                                       supported);
        if (input->seat) {
            input->seat_id = name;
            wl_seat_add_listener(input->seat, &seat_listener, input);
        }
    }
}

static void release_seat(UpWaylandInput *input)
{
    release_pointer(input);
    if (!input->seat)
        return;
    if (wl_seat_get_version(input->seat) >= WL_SEAT_RELEASE_SINCE_VERSION)
        wl_seat_release(input->seat);
    else
        wl_seat_destroy(input->seat);
    input->seat = NULL;
    input->seat_id = 0;
}

static void registry_remove(void *data, struct wl_registry *registry,
                            uint32_t name)
{
    (void) registry;
    UpWaylandInput *input = data;
    if (name == input->seat_id)
        release_seat(input);
}

static const struct wl_registry_listener registry_listener = {
    .global = registry_global,
    .global_remove = registry_remove,
};

UpWaylandInput *up_wayland_input_create(void *window_pointer)
{
    SDL_Window *window = window_pointer;
    UpWaylandInput *input = calloc(1, sizeof(*input));
    if (!input)
        return NULL;
    input->window = window;
    SDL_PropertiesID properties = SDL_GetWindowProperties(window);
    input->display = SDL_GetPointerProperty(
        properties, SDL_PROP_WINDOW_WAYLAND_DISPLAY_POINTER, NULL);
    input->surface = SDL_GetPointerProperty(
        properties, SDL_PROP_WINDOW_WAYLAND_SURFACE_POINTER, NULL);
    input->toplevel = SDL_GetPointerProperty(
        properties, SDL_PROP_WINDOW_WAYLAND_XDG_TOPLEVEL_POINTER, NULL);
    if (!input->display || !input->surface || !input->toplevel) {
        snprintf(input->error, sizeof(input->error),
                 "SDL did not expose the required Wayland window objects");
        return input;
    }

    input->registry = wl_display_get_registry(input->display);
    // Input regions work on keyboard-only seats. A pointer can appear later.
    if (!input->registry ||
        wl_registry_add_listener(input->registry, &registry_listener, input) < 0 ||
        wl_display_roundtrip(input->display) < 0 ||
        wl_display_roundtrip(input->display) < 0 || !input->compositor) {
        snprintf(input->error, sizeof(input->error),
                 "could not initialize Wayland window input");
        return input;
    }
    input->ready = true;
    return input;
}

bool up_wayland_input_ready(const UpWaylandInput *input)
{
    return input && input->ready;
}

bool up_wayland_input_set_region(UpWaylandInput *input, const int32_t *rectangles,
                                 size_t count, float radius)
{
    struct wl_region *region = NULL;
    if (count) {
        region = wl_compositor_create_region(input->compositor);
        if (!region)
            return false;
        for (size_t i = 0; i < count; i++) {
            const int32_t *rect = rectangles + i * 4;
            wl_region_add(region, rect[0], rect[1], rect[2], rect[3]);
        }
    }
    if (!SDL_SetFloatProperty(SDL_GetWindowProperties(input->window),
                              UP_CORNER_RADIUS_PROPERTY, radius)) {
        if (region)
            wl_region_destroy(region);
        return false;
    }
    // Applied with the next video-buffer commit, keeping pixels and input in sync.
    wl_surface_set_input_region(input->surface, region);
    if (region)
        wl_region_destroy(region);
    return true;
}

const char *up_wayland_input_error(const UpWaylandInput *input)
{
    if (!input || !input->error[0])
        return "unknown Wayland input error";
    return input->error;
}

void up_wayland_input_destroy(UpWaylandInput *input)
{
    if (!input)
        return;
    release_seat(input);
    if (input->registry)
        wl_registry_destroy(input->registry);
    if (input->compositor)
        wl_compositor_destroy(input->compositor);
    free(input);
}
