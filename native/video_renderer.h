#pragma once

#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>

typedef struct UpVideoRenderer UpVideoRenderer;

typedef struct UpVideoCrop {
    int width, height;
    int left, top, right, bottom;
} UpVideoCrop;

// Rust chooses when small sources use integer scaling; zero means normal fit.
uint32_t up_video_integer_scale(double source_width, double source_height,
                                int sar_num, int sar_den, uint32_t rotation,
                                int width, int height);
// Rust trims the source rectangle to fill the viewport while preserving SAR.
void up_video_fill_crop(float rect[4], int sar_num, int sar_den, uint32_t rotation,
                        int width, int height);

// Borrowed A8 images and player-owned geometry, valid for one display call.
typedef struct UpOverlayImage {
    const uint8_t *pixels;
    int width, height;
    uint64_t serial;
} UpOverlayImage;

typedef struct UpOverlayPart {
    unsigned int texture; // 0: solid white, 1: controls, 2: title
    float src[4], dst[4], color[4];
} UpOverlayPart;

typedef struct UpOverlayFrame {
    UpOverlayImage text, title;
    const UpOverlayPart *parts;
    size_t count;
} UpOverlayFrame;

UpVideoRenderer *up_video_renderer_create(void *window);
int up_video_renderer_ready(const UpVideoRenderer *renderer);
// Optional borrowed FFmpeg hardware device. NULL selects software decoding.
void *up_video_renderer_device(UpVideoRenderer *renderer);
#ifdef __APPLE__
// The renderer owns the returned playback object; callers borrow it on the main thread.
void up_video_renderer_native_end(UpVideoRenderer *renderer);
void *up_video_renderer_native_begin(UpVideoRenderer *renderer, const char *path);
#endif
// Returns 0 on success, 1 if corner compositing is unavailable, -1 on failure.
int up_video_renderer_display(UpVideoRenderer *renderer, void *frame,
                              void *previous_pointer, void *next_pointer, int field,
                              int width, int height, const UpOverlayFrame *overlay,
                              const UpVideoCrop *crop, int fill,
                              const char *subtitle_text,
                              const uint8_t *subtitle_pixels,
                              int subtitle_width, int subtitle_height,
                              uint64_t subtitle_serial,
                              float corner_radius, const char *corner_shader);
int up_video_renderer_resize(UpVideoRenderer *renderer, int width, int height);
const char *up_video_renderer_error(const UpVideoRenderer *renderer);
void up_video_renderer_destroy(UpVideoRenderer *renderer);
#ifdef __APPLE__
void up_video_renderer_set_upscaling(UpVideoRenderer *renderer, bool enabled);
#else
// Keep in sync with src/upscale.rs.
enum UpUpscaler {
    UP_SCALE_AUTO,
    UP_SCALE_SHARP,
    UP_SCALE_FSR,
    UP_SCALE_NIS,
    UP_SCALE_NIS_DEBLOCK,
    UP_SCALE_LANCZOS,
    UP_SCALE_SPLINE36,
    UP_SCALE_BILINEAR,
    UP_SCALE_NEAREST,
};
void up_video_renderer_set_upscaler(UpVideoRenderer *renderer, uint32_t mode, uint32_t sharpness);
#endif
const char *up_video_renderer_upscaling_status(const UpVideoRenderer *renderer);
