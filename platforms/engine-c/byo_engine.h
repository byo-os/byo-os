// The engine of the compositor for hosts that aren't written in Rust. system/compositor/ENGINE.md says how a host works
// with it, and system/compositor/src/engine has what is in the JSON: `Frame` in scene.rs, `Input` in input.rs.
//
// One thread has the engine, and all functions with a `ByoEngine *` are called there. They do nothing with a null pointer,
// and say no. All texts are UTF-8 and end with a zero.
//
// A host should ignore SIGPIPE, or it ends silently if the orchestrator does.

#ifndef BYO_ENGINE_H
#define BYO_ENGINE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct ByoEngine ByoEngine;

// How large a widget wants to be, in logical pixels
typedef struct ByoMeasured {
    float width;
    float height;
    // It can be narrower than `width`, but not less than this. Below zero, it can't.
    float min_width;
    // What is around the content of one with something in it: top, right, bottom and left
    float insets[4];
} ByoMeasured;

typedef struct ByoOptions {
    // Where the orchestrator writes to, and where it reads the answers: file descriptors, or a HANDLE on Windows. The engine
    // closes them. Below zero, they are stdin and stdout.
    intptr_t input;
    intptr_t output;
    // Given to both functions
    void *data;
    // There is something to do, so call `byo_engine_update` soon. This comes from other threads, and must not call the engine
    // itself. After `byo_engine_free`, it isn't called any more.
    void (*wake)(void *data);
    // How large a widget wants to be: `{"node": 1, "name": "button", "props": {"label": "Save"}}`. Called during
    // `byo_engine_update`, so it must not call the engine. All in `measured` is zero before, and `min_width` is -1.
    // Without it, widgets have no size.
    void (*measure)(void *data, const char *widget, ByoMeasured *measured);
    // Which widgets there are, with spaces between them, as in platforms/WIDGETS.md. Null is the same as none.
    const char *types;
    // The folder `assets` with our fonts, or null for the usual place
    const char *assets;
    // The font that the platform uses for its own windows, `system-ui` to ask it, or null for ours. With our own look, it isn't used.
    const char *font;
} ByoOptions;

typedef struct ByoPicture {
    uint32_t width;
    uint32_t height;
    // Red, green, blue and alpha with 8 bits each, which isn't multiplied in, from the top left. There is nothing between rows.
    const uint8_t *pixels;
    size_t size;
} ByoPicture;

typedef struct ByoFont {
    // The file as it is. Which font in it and its axes are in the frame.
    const uint8_t *bytes;
    size_t size;
} ByoFont;

// Null if something is wrong with the options, which is logged to stderr.
ByoEngine *byo_engine_new(const ByoOptions *options);
void byo_engine_free(ByoEngine *engine);

// Something that someone has done, such as `{"type": "pointer", "window": 1, "x": 2, "y": 3}`. False if it isn't understood.
bool byo_engine_input(ByoEngine *engine, const char *json);

// Do all that there is to do. Returns a `Frame`, which is there until the next update. Null if the engine is broken, which it
// stays then. Numbers of elements can have all 64 bits, so don't read them as floating-point numbers.
const char *byo_engine_update(ByoEngine *engine);

// After how many milliseconds an update is needed even if nothing happens, or -1 if none is
int64_t byo_engine_next(const ByoEngine *engine);

// The orchestrator is gone, or the engine is broken, so the host should end.
bool byo_engine_is_over(const ByoEngine *engine);

// The pixels of a picture in `images` of a frame. They are there until it is freed, or until the update after the one that had
// it in `unused`. False if there is no such picture.
bool byo_engine_image(const ByoEngine *engine, uint64_t id, ByoPicture *picture);
void byo_engine_free_image(ByoEngine *engine, uint64_t id);

// The bytes of a font in `fonts` of a frame. They are there until it is freed. Several fonts can have the same ones. Free it
// only if you have a copy, as each font is only told once.
bool byo_engine_font(const ByoEngine *engine, uint64_t id, ByoFont *font);
void byo_engine_free_font(ByoEngine *engine, uint64_t id);

#ifdef __cplusplus
}
#endif

#endif
