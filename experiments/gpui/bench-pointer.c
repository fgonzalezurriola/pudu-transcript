/* Drive a pointer on the benchmark's private Wayland display. */
#define _POSIX_C_SOURCE 200809L
#include <linux/input-event-codes.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#include <wayland-client.h>
#include "virtual-pointer.h"

static struct zwlr_virtual_pointer_manager_v1 *manager;

static void global(void *data, struct wl_registry *registry, uint32_t id,
                   const char *interface, uint32_t version)
{
    (void)data;
    (void)version;
    if (strcmp(interface, zwlr_virtual_pointer_manager_v1_interface.name) == 0) {
        manager = wl_registry_bind(registry, id,
                                   &zwlr_virtual_pointer_manager_v1_interface, 1);
    }
}

static void global_remove(void *data, struct wl_registry *registry, uint32_t id)
{
    (void)data;
    (void)registry;
    (void)id;
}

int main(void)
{
    struct wl_display *display = wl_display_connect(NULL);
    if (!display) {
        fputs("Cannot connect to benchmark Wayland display\n", stderr);
        return 1;
    }
    struct wl_registry *registry = wl_display_get_registry(display);
    const struct wl_registry_listener listener = {global, global_remove};
    wl_registry_add_listener(registry, &listener, NULL);
    if (wl_display_roundtrip(display) < 0 || !manager) {
        fputs("Compositor lacks wlr-virtual-pointer\n", stderr);
        return 1;
    }
    struct zwlr_virtual_pointer_v1 *pointer =
        zwlr_virtual_pointer_manager_v1_create_virtual_pointer(manager, NULL);
    if (wl_display_roundtrip(display) < 0)
        return 1;
    puts("ready");
    fflush(stdout);

    char action;
    unsigned x, y;
    while (scanf(" %c %u %u", &action, &x, &y) == 3) {
        struct timespec now;
        clock_gettime(CLOCK_MONOTONIC, &now);
        uint32_t ms = (uint32_t)((uint64_t)now.tv_sec * 1000 + now.tv_nsec / 1000000);
        zwlr_virtual_pointer_v1_motion_absolute(pointer, ms, x, y, 1280, 900);
        zwlr_virtual_pointer_v1_frame(pointer);

        if (action == 'c') {
            zwlr_virtual_pointer_v1_button(pointer, ms, BTN_LEFT, WL_POINTER_BUTTON_STATE_PRESSED);
            zwlr_virtual_pointer_v1_frame(pointer);
            zwlr_virtual_pointer_v1_button(pointer, ms, BTN_LEFT, WL_POINTER_BUTTON_STATE_RELEASED);
        } else if (action == 'm') {
            // Move only, for hover states and drags.
        } else if (action == 'p' || action == 'r') {
            // Press or release separately, to drag between windows.
            zwlr_virtual_pointer_v1_button(pointer, ms, BTN_LEFT,
                                           action == 'p' ? WL_POINTER_BUTTON_STATE_PRESSED
                                                         : WL_POINTER_BUTTON_STATE_RELEASED);
        } else if (action == 'd' || action == 'u') {
            int steps = action == 'd' ? 12 : -12;
            zwlr_virtual_pointer_v1_axis_source(pointer, WL_POINTER_AXIS_SOURCE_WHEEL);
            zwlr_virtual_pointer_v1_axis_discrete(pointer, ms, WL_POINTER_AXIS_VERTICAL_SCROLL,
                                                   wl_fixed_from_int(15 * steps), steps);
        } else {
            break;
        }

        zwlr_virtual_pointer_v1_frame(pointer);
        if (wl_display_flush(display) < 0)
            return 1;
    }

    zwlr_virtual_pointer_v1_destroy(pointer);
    zwlr_virtual_pointer_manager_v1_destroy(manager);
    wl_registry_destroy(registry);
    wl_display_disconnect(display);
    return 0;
}
