#include "byo.h"
#include <assert.h>
#include <string.h>

/* Link the same host against either variant of the Trail Guide library. */
int main(void) {
    ByoApp *app = byo_app_new();
    ByoApp *second = byo_app_new();
    assert(app && second && app != second);
    assert(strstr(byo_native_batch(app), "Pick a trail"));
    const char route[] = "/ridge?tips=gear";
    const char *delta = byo_native_link(app, route, sizeof(route) - 1);
    assert(delta && strstr(delta, "Sunset Ridge") && strstr(delta, "Close packing list"));
    assert(strstr(byo_native_batch(second), "Pick a trail"));
    assert(!*byo_native_link(app, route, sizeof(route) - 1));
    assert(!*byo_native_link(app, "\xff", 1));
    assert(!*byo_native_control(app, 0, BYO_PRESS, NULL, 0));
    assert(!*byo_native_control(app, 1, UINT32_MAX, NULL, 0));
    assert(byo_native_drag(360, 80, 0) == BYO_PREVIEW);
    assert(byo_native_drag(360, 160, 0) == BYO_COMMIT);
    assert(byo_native_drag(360, 10, 80) == BYO_REJECT);
    byo_native_free(app);
    byo_native_free(second);
    byo_native_free(NULL);
    return 0;
}
