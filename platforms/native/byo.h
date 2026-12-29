#ifndef BYO_NATIVE_H
#define BYO_NATIVE_H
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* One owner on the UI thread. No concurrent or reentrant calls.
 * Strings returned by Rust expire on the next mutation or free.
 * NULL means fatal error. An empty string means ignored input.
 * Non-empty replies are UTF-8 JSON. Check the error field before rendering.
 * Input may be NULL only when its byte count is zero. */
typedef struct ByoApp ByoApp;
enum ByoAction {
    BYO_PRESS, BYO_CLOSE, BYO_INPUT, BYO_CHANGE, BYO_ENTER, BYO_BACK, BYO_NAVIGATE,
    BYO_KEYDOWN, BYO_KEYUP, BYO_BLUR, BYO_PASTE, BYO_CONFIGURE,
    BYO_RANGE, BYO_SELECT, BYO_OPEN, BYO_DONE, BYO_CONTEXT
};
enum ByoDrag { BYO_PENDING, BYO_REJECT, BYO_PREVIEW, BYO_COMMIT };

/* Implemented by the linked application. */
ByoApp *byo_app_new(void);
/* Read the initial batch before sending events. */
const char *byo_native_batch(const ByoApp *app);
const char *byo_native_control(ByoApp *app, uint32_t handle, uint32_t action,
                               const char *utf8, size_t bytes);
const char *byo_native_link(ByoApp *app, const char *utf8, size_t bytes);
uint32_t byo_native_drag(double width, double dx, double dy);
void byo_native_free(ByoApp *app);

#ifdef __cplusplus
}
#endif
#endif
