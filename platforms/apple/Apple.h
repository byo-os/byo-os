#include <TargetConditionals.h>
#include <stddef.h>
#include <stdbool.h>
#include <stdint.h>
bool apple_webp(uint8_t *, size_t, size_t, void *, void (*)(void *, const uint8_t *, size_t));
typedef struct Session Session;
Session *apple_new(void);
void apple_free(Session *);
const char *apple_exchange(Session *, bool, const unsigned char *, size_t);
bool apple_run(const char *, const char *, const char *, int, int);
// Styles include the parent. Sizes are native ideal dimensions, in points.
typedef struct { double x, y, width, height; } AppleBox;
typedef struct FlexTree FlexTree;
FlexTree *apple_flex_new(const char *styles);
void apple_flex_free(FlexTree *);
bool apple_layout(FlexTree *tree, AppleBox *boxes, size_t count);
const char *apple_relay(Session *, unsigned int, const char *, const unsigned char *, size_t);
#include <sys/mman.h>
#include <fcntl.h>
#if TARGET_OS_OSX
static inline int apple_open_frame(const char *name) {
    return shm_open(name, O_RDONLY, 0);
}
#endif

// Packed, planar BYO 4:2:0, converted to a Core Graphics BGRA backing store.
#include <Accelerate/Accelerate.h>
static inline bool apple_decode_yuv(uint8_t *pixels, uint8_t *dest, size_t width,
                                    size_t height, bool full, bool hd) {
    const size_t plane = width * height;
    vImage_Buffer y = {pixels, height, width, width};
    vImage_Buffer cb = {pixels + plane, height/2, width/2, width/2};
    vImage_Buffer cr = {pixels + plane + plane/4, height/2, width/2, width/2};
    vImage_Buffer bgra = {dest, height, width, width * 4};
    const uint8_t order[4] = {3,2,1,0};
    vImage_YpCbCrPixelRange range = full
        ? (vImage_YpCbCrPixelRange){0,128,255,255,255,0,255,0}
        : (vImage_YpCbCrPixelRange){16,128,235,240,255,0,255,0};
    vImage_YpCbCrToARGB conversion;
    if (vImageConvert_YpCbCrToARGB_GenerateConversion(
        hd ? kvImage_YpCbCrToARGBMatrix_ITU_R_709_2 : kvImage_YpCbCrToARGBMatrix_ITU_R_601_4,
        &range, &conversion, kvImage420Yp8_Cb8_Cr8, kvImageARGB8888, kvImageNoFlags)) return false;
    return vImageConvert_420Yp8_Cb8_Cr8ToARGB8888(&y,&cb,&cr,&bgra,&conversion,
        order,255,kvImageNoFlags) == kvImageNoError;
}

ptrdiff_t apple_preview_text(const unsigned char *input, size_t length, unsigned char *output, size_t capacity);
bool apple_preview_checks(const unsigned char *pixels, unsigned int width, unsigned int height, bool small);

typedef void (*ApplePDFReceive)(void *, const uint8_t *, size_t);
typedef bool (*ApplePDFDraw)(const uint8_t *, size_t, uint32_t, uint8_t *, uint32_t *, uint32_t *);
bool apple_pdf_page(const uint8_t *, size_t, uint32_t, void *, ApplePDFReceive);
int32_t apple_pdf_save(const uint8_t *, size_t, const uint8_t *, size_t, void *, ApplePDFDraw, ApplePDFReceive);
