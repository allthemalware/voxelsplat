#ifndef VOXELSPLAT_H
#define VOXELSPLAT_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef enum VsStatus {
    VS_OK = 0,
    VS_INVALID_ARGUMENT = 1,
    VS_JSON_ERROR = 2,
    VS_VALIDATION_ERROR = 3,
    VS_BUILD_ERROR = 4,
    VS_RENDER_ERROR = 5,
    VS_INTERNAL_PANIC = 99
} VsStatus;

typedef struct VsImage {
    uint32_t width;
    uint32_t height;
    uint8_t *rgba;
    size_t len;
    /* Pixel position of the scene origin from the top-left corner; may lie outside the image. */
    int32_t origin_x;
    int32_t origin_y;
} VsImage;

/* vs_render_scene_passes writes this many images, in this order. */
#define VS_PASS_COUNT 6
enum { VS_PASS_COLOR = 0, VS_PASS_NORMAL = 1, VS_PASS_DEPTH = 2, VS_PASS_PART_ID = 3, VS_PASS_EMISSION = 4, VS_PASS_SPECULAR = 5 };

typedef struct VsBytes {
    uint8_t *ptr;
    size_t len;
} VsBytes;

uint32_t vs_abi_version(void);
const char *vs_version(void);
int32_t vs_validate_scene_json(const uint8_t *json, size_t json_len);
int32_t vs_render_scene_json(const uint8_t *json, size_t json_len, VsImage *out);
int32_t vs_render_scene_png(const uint8_t *json, size_t json_len, uint32_t scale, VsBytes *out);
int32_t vs_scene_depth_range(const uint8_t *json, size_t json_len,
                             double *out_far, double *out_near, int32_t *out_found);
/* depth_range: NULL, or {far, near} (for example the union of every frame's range). */
int32_t vs_render_scene_passes(const uint8_t *json, size_t json_len,
                               const double *depth_range, VsImage out[VS_PASS_COUNT]);
void vs_image_free(VsImage *image);
void vs_bytes_free(VsBytes *bytes);
size_t vs_last_error_message(uint8_t *buf, size_t cap);

#ifdef __cplusplus
}
#endif

#endif /* VOXELSPLAT_H */
