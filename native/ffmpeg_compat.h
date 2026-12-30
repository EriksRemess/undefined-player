#pragma once

#include <stddef.h>
#include <stdint.h>

typedef struct UpAvFormat UpAvFormat;
typedef struct UpAvDecoder UpAvDecoder;
typedef struct UpAvPacket UpAvPacket;
typedef struct UpAvFrame UpAvFrame;
typedef struct UpAvAudioConverter UpAvAudioConverter;
typedef struct UpAvSubtitle UpAvSubtitle;
typedef int (*UpAvInterruptCallback)(void *opaque);

enum UpMediaType {
    UP_MEDIA_TYPE_VIDEO = 0,
    UP_MEDIA_TYPE_AUDIO,
    UP_MEDIA_TYPE_SUBTITLE,
};

enum UpHdrKind {
    UP_HDR_KIND_SDR = 0,
    UP_HDR_KIND_PQ,
    UP_HDR_KIND_HLG,
    UP_HDR_KIND_UNKNOWN,
};

enum UpSubtitleRectType {
    UP_SUBTITLE_RECT_OTHER = 0,
    UP_SUBTITLE_RECT_BITMAP,
    UP_SUBTITLE_RECT_TEXT,
    UP_SUBTITLE_RECT_ASS,
};

typedef struct UpVideoInfo {
    const char *codec;
    const char *profile;
    const char *pixel_format;
    const char *color_space;
    const char *color_primaries;
    const char *color_transfer;
    const char *color_range;
    int width;
    int height;
    int64_t declared_bitrate;
    int64_t metadata_bitrate;
    int64_t container_bitrate;
    double frame_rate;
    enum UpHdrKind hdr_kind;
    int color_space_assumed;
    int color_primaries_assumed;
    int color_transfer_assumed;
    int color_range_assumed;
} UpVideoInfo;

typedef struct UpSubtitleInfo {
    int64_t pts;
    uint32_t start_display_time;
    uint32_t end_display_time;
    unsigned int rect_count;
} UpSubtitleInfo;

typedef struct UpSubtitleRectView {
    enum UpSubtitleRectType type;
    int x;
    int y;
    int width;
    int height;
    int line_size;
    int color_count;
    const uint8_t *pixels;
    const uint8_t *palette;
    const char *text;
} UpSubtitleRectView;

/* Configure process-wide logging before starting media workers. */
void up_av_set_debug(int enabled);
int up_av_error_string(int code, char *buffer, size_t buffer_size);
int up_av_error_is_again(int code);
int up_av_error_is_eof(int code);
int up_av_error_is_invalid_data(int code);

int up_av_video_decoder_available(const char *name);

int up_av_format_open(UpAvFormat **format, const char *source, int network,
                      void *interrupt_opaque,
                      UpAvInterruptCallback interrupt_callback,
                      int select_hls, int *selected_hls);
// bytes must remain readable until up_av_format_close.
int up_av_subtitles_open(UpAvFormat **format, const char *name,
                         const uint8_t *bytes, size_t length);
int up_av_format_find_stream_info(UpAvFormat *format);
void up_av_format_close(UpAvFormat **format);
int up_av_select_video_stream(UpAvFormat *format, unsigned int rank);
void up_av_select_audio_stream(UpAvFormat *format, int stream_index);
int up_av_hls_finish_discovery(UpAvFormat *format, int video_index);
int up_av_find_best_stream(UpAvFormat *format, enum UpMediaType type,
                           int related_stream);
unsigned int up_av_stream_count(const UpAvFormat *format);
size_t up_av_stream_attached_picture(const UpAvFormat *format,
                                    unsigned int index, const uint8_t **data);
uint8_t *up_av_artwork_png(const UpAvFormat *format, unsigned int index,
                         size_t *png_size);
void up_av_artwork_free(uint8_t *data);
enum UpMediaType up_av_stream_type(const UpAvFormat *format,
                                   unsigned int stream_index);
int up_av_stream_is_default(const UpAvFormat *format,
                            unsigned int stream_index);
const char *up_av_stream_codec_name(const UpAvFormat *format,
                                    unsigned int stream_index);
const char *up_av_stream_metadata(const UpAvFormat *format,
                                  unsigned int stream_index,
                                  const char *key);
double up_av_format_duration(const UpAvFormat *format);
const char *up_av_format_metadata(const UpAvFormat *format, const char *key);
unsigned int up_av_chapter_count(const UpAvFormat *format);
// Seconds on the media timestamp axis; NAN for an invalid chapter.
double up_av_chapter_start(const UpAvFormat *format, unsigned int index);
const char *up_av_chapter_title(const UpAvFormat *format, unsigned int index);
int up_av_read_frame(UpAvFormat *format, UpAvPacket *packet);
int up_av_seek(UpAvFormat *format, int stream_index, double target_seconds);
UpAvDecoder *up_av_decoder_open(UpAvFormat *format, int stream_index,
                                void *hardware_device, int prefer_hardware);
const char *up_av_decoder_error(void);
void up_av_decoder_free(UpAvDecoder **decoder);
int up_av_decoder_stream_index(const UpAvDecoder *decoder);
double up_av_decoder_time_base(const UpAvDecoder *decoder);
double up_av_decoder_frame_duration(const UpAvDecoder *decoder);
int up_av_decoder_uses_hardware(const UpAvDecoder *decoder);
int up_av_decoder_width(const UpAvDecoder *decoder);
int up_av_decoder_height(const UpAvDecoder *decoder);
int up_av_decoder_send_packet(UpAvDecoder *decoder,
                              const UpAvPacket *packet);
int up_av_decoder_receive_frame(UpAvDecoder *decoder, UpAvFrame **frame);
void up_av_decoder_flush(UpAvDecoder *decoder);
void up_av_decoder_skip_nonkey(UpAvDecoder *decoder, int skip);

UpAvPacket *up_av_packet_alloc(void);
UpAvPacket *up_av_packet_clone(const UpAvPacket *packet);
int up_av_packet_size(const UpAvPacket *packet);
int up_av_packet_is_key(const UpAvPacket *packet);
void up_av_packet_free(UpAvPacket **packet);
void up_av_packet_unref(UpAvPacket *packet);
int up_av_packet_stream_index(const UpAvPacket *packet);
int64_t up_av_packet_pts(const UpAvPacket *packet);
int64_t up_av_packet_duration(const UpAvPacket *packet);

void up_av_frame_free(UpAvFrame **frame);
// 0 = progressive, 1 = top field first, 2 = bottom field first.
int up_av_frame_field(const UpAvFrame *frame);
void up_av_frame_dimensions(const UpAvFrame *frame, int *width, int *height);
UpAvFrame *up_av_frame_clone(const UpAvFrame *frame);
UpAvFrame *up_av_frame_black(void);
// Geometry/colour metadata only, for an external presentation engine. No pixels.
UpAvFrame *up_av_decoder_placeholder(const UpAvDecoder *decoder);
typedef struct UpLumaView {
    UpAvFrame *frame;
    const uint8_t *data;
    int width, height, stride, step, depth, shift, big_endian, full_range;
} UpLumaView;
int up_av_frame_luma(const UpAvFrame *frame, UpLumaView *view);
void up_av_frame_luma_free(UpLumaView *view);
#ifdef __linux__
int up_vulkan_crop_edges(const UpAvFrame *frame, uint8_t *edges, size_t size, int *full_range);
int up_vulkan_crop_grid(const UpAvFrame *frame, int x, int y, int w, int h, uint8_t grid[256]);
int up_vulkan_field_samples(const UpAvFrame *frame, uint8_t pixels[65536]);
#endif
int up_av_frame_is_hardware(const UpAvFrame *frame);
int64_t up_av_frame_timestamp(const UpAvFrame *frame);
int64_t up_av_frame_duration(const UpAvFrame *frame);
int up_av_video_info(const UpAvFormat *format, const UpAvDecoder *decoder,
                     const UpAvFrame *frame, UpVideoInfo *info);

double up_av_frame_audio_duration(const UpAvFrame *frame);
int up_av_audio_converter_matches(const UpAvAudioConverter *converter,
                                   const UpAvFrame *frame);
int up_av_audio_converter_drain_capacity(UpAvAudioConverter *converter);
int up_av_audio_converter_drain(UpAvAudioConverter *converter, float *output,
                                 int output_frames);
UpAvAudioConverter *up_av_audio_converter_create(const UpAvFrame *frame,
                                                  int output_rate,
                                                  int output_channels,
                                                  int *error);
void up_av_audio_converter_free(UpAvAudioConverter **converter);
int up_av_audio_converter_capacity(UpAvAudioConverter *converter,
                                   const UpAvFrame *frame);
int up_av_audio_converter_convert(UpAvAudioConverter *converter,
                                  const UpAvFrame *frame, float *output,
                                  int output_frames);

UpAvSubtitle *up_av_decode_subtitle(UpAvDecoder *decoder,
                                    const UpAvPacket *packet, int *result);
void up_av_subtitle_free(UpAvSubtitle **subtitle);
void up_av_subtitle_info(const UpAvSubtitle *subtitle, UpSubtitleInfo *info);
int up_av_subtitle_rect(const UpAvSubtitle *subtitle, unsigned int index,
                        UpSubtitleRectView *view);

int up_av_sha256(const uint8_t *data, size_t length, uint8_t *digest);
