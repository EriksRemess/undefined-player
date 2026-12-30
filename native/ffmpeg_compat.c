#include "ffmpeg_compat.h"
#include "read_ahead.h"

#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/avstring.h>
#include <libavutil/channel_layout.h>
#include <libavutil/dict.h>
#include <libavutil/hwcontext.h>
#include <libavutil/pixdesc.h>
#include <libavutil/samplefmt.h>
#include <libavutil/sha.h>
#include <libswresample/swresample.h>
#include <libswscale/swscale.h>
#ifdef __linux__
#include "vulkan_decode.h"
#endif
#ifdef __APPLE__
#include <VideoToolbox/VideoToolbox.h>
#include "macos_logging.h"
#include "video_decoder_macos.h"
#endif

#if LIBAVFORMAT_VERSION_MAJOR < 62 || LIBAVCODEC_VERSION_MAJOR < 62 || \
    LIBAVUTIL_VERSION_MAJOR < 60
#error "undefined-player requires FFmpeg 8 or newer development headers"
#endif

#include <errno.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

struct UpAvDecoder {
    AVCodecContext *context;
#ifdef __linux__
    struct UpVulkanSampler *sampler;
#endif
#ifdef __APPLE__
    UpAsyncDecoder *async;
#endif
    int stream_index;
    AVRational time_base;
    int uses_hardware;
    double frame_duration;
};

struct UpAvAudioConverter {
    SwrContext *context;
    AVChannelLayout output_layout;
    AVChannelLayout input_layout;
    enum AVSampleFormat input_format;
    int input_rate;
    int output_rate;
};

struct UpAvSubtitle {
    AVSubtitle value;
};

static _Thread_local char decoder_error[256];

int up_av_frame_field(const UpAvFrame *pointer)
{
    const AVFrame *frame = (const AVFrame *) pointer;
    if (!(frame->flags & AV_FRAME_FLAG_INTERLACED))
        return 0;
    return frame->flags & AV_FRAME_FLAG_TOP_FIELD_FIRST ? 1 : 2;
}

void up_av_frame_dimensions(const UpAvFrame *pointer, int *width, int *height)
{
    const AVFrame *frame = (const AVFrame *) pointer;
    *width = frame->width;
    *height = frame->height;
}

UpAvFrame *up_av_frame_clone(const UpAvFrame *frame)
{
    return (UpAvFrame *) av_frame_clone((const AVFrame *) frame);
}

#include "ffmpeg_luma.h"

int up_av_frame_luma(const UpAvFrame *frame, UpLumaView *view)
{
    return up_luma_view((const AVFrame *) frame, view);
}

void up_av_frame_luma_free(UpLumaView *view)
{
    up_luma_view_free(view);
}

#define FORMAT(value) ((AVFormatContext *) (value))
#define PACKET(value) ((AVPacket *) (value))
#define FRAME(value) ((AVFrame *) (value))

static const AVCodec *preferred_decoder(enum AVCodecID id)
{
    // Registry order can put a hardware wrapper (such as CUVID) first even
    // when no usable GPU is present. This path must work without a device;
    // the requested Vulkan/VideoToolbox decoder is selected separately.
    const AVCodec *codec = avcodec_find_decoder(id);
    if (codec && !(codec->capabilities & (AV_CODEC_CAP_HARDWARE | AV_CODEC_CAP_HYBRID)))
        return codec;
    void *iterator = NULL;
    while ((codec = av_codec_iterate(&iterator))) {
        if (av_codec_is_decoder(codec) && codec->id == id &&
            !(codec->capabilities & (AV_CODEC_CAP_HARDWARE | AV_CODEC_CAP_HYBRID |
                                    AV_CODEC_CAP_EXPERIMENTAL)))
            return codec;
    }
    return NULL;
}

static AVStream *stream_at(const UpAvFormat *format, unsigned int index)
{
    AVFormatContext *native = FORMAT(format);
    return native && index < native->nb_streams ? native->streams[index] : NULL;
}

static enum AVMediaType media_type(enum UpMediaType type)
{
    switch (type) {
    case UP_MEDIA_TYPE_AUDIO:
        return AVMEDIA_TYPE_AUDIO;
    case UP_MEDIA_TYPE_SUBTITLE:
        return AVMEDIA_TYPE_SUBTITLE;
    default:
        return AVMEDIA_TYPE_VIDEO;
    }
}

size_t up_av_stream_attached_picture(const UpAvFormat *format,
                                    unsigned int index, const uint8_t **data)
{
    const AVStream *stream = stream_at(format, index);
    *data = NULL;
    if (!stream || !(stream->disposition & AV_DISPOSITION_ATTACHED_PIC) ||
        !stream->attached_pic.data || stream->attached_pic.size <= 0)
        return 0;
    *data = stream->attached_pic.data;
    return (size_t) stream->attached_pic.size;
}

uint8_t *up_av_artwork_png(const UpAvFormat *format, unsigned int index,
                         size_t *png_size)
{
    *png_size = 0;
    const AVStream *stream = stream_at(format, index);
    if (!stream || !(stream->disposition & AV_DISPOSITION_ATTACHED_PIC))
        return NULL;
    const AVCodec *decoder_codec = preferred_decoder(stream->codecpar->codec_id);
    const AVCodec *encoder_codec = avcodec_find_encoder(AV_CODEC_ID_PNG);
    if (!decoder_codec || !encoder_codec)
        return NULL;
    AVCodecContext *decoder = avcodec_alloc_context3(decoder_codec);
    AVCodecContext *encoder = avcodec_alloc_context3(encoder_codec);
    AVFrame *source = av_frame_alloc(), *canvas = av_frame_alloc();
    AVFrame *scaled = av_frame_alloc();
    AVPacket *packet = av_packet_alloc();
    struct SwsContext *scale = NULL;
    uint8_t *result = NULL;
    if (!decoder || !encoder || !source || !canvas || !scaled || !packet ||
        avcodec_parameters_to_context(decoder, stream->codecpar) < 0)
        goto out;
    decoder->thread_count = 1;
    decoder->max_pixels = 16 * 1024 * 1024;
    if (avcodec_open2(decoder, decoder_codec, NULL) < 0 ||
        avcodec_send_packet(decoder, &stream->attached_pic) < 0 ||
        avcodec_receive_frame(decoder, source) < 0 || source->width <= 0 || source->height <= 0)
        goto out;
    double aspect = (double) source->width / source->height;
    if (source->sample_aspect_ratio.num > 0 && source->sample_aspect_ratio.den > 0)
        aspect *= av_q2d(source->sample_aspect_ratio);
    const int width = aspect >= 1.0 ? 512 : FFMAX(1, (int) lrint(512 * aspect));
    const int height = aspect <= 1.0 ? 512 : FFMAX(1, (int) lrint(512 / aspect));
    canvas->format = AV_PIX_FMT_RGBA;
    canvas->width = canvas->height = 512;
    if (av_frame_get_buffer(canvas, 0) < 0)
        goto out;
    memset(canvas->data[0], 0, (size_t) canvas->linesize[0] * 512);
    scaled->format = AV_PIX_FMT_RGBA;
    scaled->width = width;
    scaled->height = height;
    if (av_frame_get_buffer(scaled, 0) < 0)
        goto out;
    enum AVPixelFormat pixel_format = source->format;
    // YUVJ formats are deprecated aliases for full-range YUV. Normalize the
    // format while retaining the range explicitly for the scaler.
    switch (pixel_format) {
    case AV_PIX_FMT_YUVJ420P: pixel_format = AV_PIX_FMT_YUV420P; break;
    case AV_PIX_FMT_YUVJ422P: pixel_format = AV_PIX_FMT_YUV422P; break;
    case AV_PIX_FMT_YUVJ444P: pixel_format = AV_PIX_FMT_YUV444P; break;
    case AV_PIX_FMT_YUVJ440P: pixel_format = AV_PIX_FMT_YUV440P; break;
    case AV_PIX_FMT_YUVJ411P: pixel_format = AV_PIX_FMT_YUV411P; break;
    default: break;
    }
    const int full_range = source->color_range == AVCOL_RANGE_JPEG ||
                           pixel_format != source->format;
    scale = sws_getContext(source->width, source->height, pixel_format,
                          width, height, AV_PIX_FMT_RGBA, SWS_BILINEAR, NULL, NULL, NULL);
    if (!scale)
        goto out;
    const int *coefficients = sws_getCoefficients(source->colorspace);
    if (sws_setColorspaceDetails(scale, coefficients, full_range,
                                 coefficients, 1, 0, 1 << 16, 1 << 16) < 0)
        goto out;
    if (sws_scale(scale, (const uint8_t *const *) source->data, source->linesize,
                  0, source->height, scaled->data, scaled->linesize) != height)
        goto out;
    // Keep scaler row padding separate from the visible transparent canvas.
    for (int row = 0; row < height; row++)
        memcpy(canvas->data[0] + (row + (512 - height) / 2) * canvas->linesize[0] +
               ((512 - width) / 2) * 4,
               scaled->data[0] + row * scaled->linesize[0], (size_t) width * 4);
    encoder->width = encoder->height = 512;
    encoder->pix_fmt = AV_PIX_FMT_RGBA;
    encoder->time_base = (AVRational) {1, 1};
    encoder->thread_count = 1;
    if (avcodec_open2(encoder, encoder_codec, NULL) < 0 ||
        avcodec_send_frame(encoder, canvas) < 0 ||
        avcodec_receive_packet(encoder, packet) < 0 || packet->size <= 0)
        goto out;
    result = malloc((size_t) packet->size);
    if (result) {
        memcpy(result, packet->data, (size_t) packet->size);
        *png_size = (size_t) packet->size;
    }
out:
    sws_freeContext(scale);
    av_packet_free(&packet);
    av_frame_free(&canvas);
    av_frame_free(&source);
    av_frame_free(&scaled);
    avcodec_free_context(&encoder);
    avcodec_free_context(&decoder);
    return result;
}

void up_av_artwork_free(uint8_t *data)
{
    free(data);
}

static enum UpMediaType up_media_type(enum AVMediaType type)
{
    switch (type) {
    case AVMEDIA_TYPE_AUDIO:
        return UP_MEDIA_TYPE_AUDIO;
    case AVMEDIA_TYPE_SUBTITLE:
        return UP_MEDIA_TYPE_SUBTITLE;
    default:
        return UP_MEDIA_TYPE_VIDEO;
    }
}

static enum AVPixelFormat choose_hardware_format(AVCodecContext *context,
                                                const enum AVPixelFormat *formats)
{
    for (const enum AVPixelFormat *format = formats;
         format && *format != AV_PIX_FMT_NONE; format++) {
        const AVHWDeviceContext *device = (const AVHWDeviceContext *) context->hw_device_ctx->data;
        if ((device->type == AV_HWDEVICE_TYPE_VULKAN && *format == AV_PIX_FMT_VULKAN) ||
            (device->type == AV_HWDEVICE_TYPE_VIDEOTOOLBOX && *format == AV_PIX_FMT_VIDEOTOOLBOX))
            return *format;
    }
    return AV_PIX_FMT_NONE;
}

static int decoder_supports_hardware(const AVCodec *codec, const AVBufferRef *reference,
                                     const AVCodecParameters *parameters)
{
    (void) parameters;
    const AVHWDeviceContext *device = (const AVHWDeviceContext *) reference->data;
#ifdef __APPLE__
    if (device->type == AV_HWDEVICE_TYPE_VIDEOTOOLBOX) {
        if (codec->id == AV_CODEC_ID_HEVC && parameters->profile != AV_PROFILE_UNKNOWN &&
            parameters->profile != AV_PROFILE_HEVC_MAIN && parameters->profile != AV_PROFILE_HEVC_MAIN_10 &&
            parameters->profile != AV_PROFILE_HEVC_MAIN_STILL_PICTURE)
            return 0;
        CMVideoCodecType type = 0;
        switch (codec->id) {
        case AV_CODEC_ID_H264: type = kCMVideoCodecType_H264; break;
        case AV_CODEC_ID_HEVC: type = kCMVideoCodecType_HEVC; break;
        case AV_CODEC_ID_VP9: type = kCMVideoCodecType_VP9; break;
        case AV_CODEC_ID_AV1: type = kCMVideoCodecType_AV1; break;
        default: return 0;
        }
        if (__builtin_available(macOS 11.0, *))
            VTRegisterSupplementalVideoDecoderIfAvailable(type);
        // In particular, VideoToolbox can silently use software for HEVC.
        // Do not label that path hardware accelerated on unsupported Macs.
        if (!VTIsHardwareDecodeSupported(type)) return 0;
    }
#endif
    for (int index = 0;; index++) {
        const AVCodecHWConfig *config = avcodec_get_hw_config(codec, index);
        if (!config)
            return 0;
        if (config->device_type == device->type &&
            (config->methods & AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX))
            return 1;
    }
}

static void set_decoder_error(const char *context, int error)
{
    char detail[128] = "unknown error";
    if (error < 0)
        av_strerror(error, detail, sizeof(detail));
    snprintf(decoder_error, sizeof(decoder_error), "%s: %s", context, detail);
}

int up_av_error_string(int code, char *buffer, size_t buffer_size)
{
    return av_strerror(code, buffer, buffer_size);
}

int up_av_error_is_again(int code)
{
    return code == AVERROR(EAGAIN);
}

int up_av_error_is_eof(int code)
{
    return code == AVERROR_EOF;
}

int up_av_error_is_invalid_data(int code)
{
    return code == AVERROR_INVALIDDATA;
}

static int buffered_read(void *reader, uint8_t *buffer, int size)
{
    int result = up_read_ahead_read(reader, buffer, size);
    return result == 0 ? AVERROR_EOF : result;
}

static int64_t buffered_seek(void *reader, int64_t offset, int whence)
{
    if (whence == AVSEEK_SIZE)
        return up_read_ahead_size(reader);
    return up_read_ahead_seek(reader, offset, whence & ~AVSEEK_FORCE);
}

static void buffered_close(AVIOContext **io)
{
    up_read_ahead_close((*io)->opaque);
    av_freep(&(*io)->buffer);
    avio_context_free(io);
}

static int hls_video_candidate(const AVStream *stream)
{
    return stream->codecpar->codec_type == AVMEDIA_TYPE_VIDEO &&
           !(stream->disposition & AV_DISPOSITION_ATTACHED_PIC) &&
           preferred_decoder(stream->codecpar->codec_id);
}

static int compare_frame_rates(AVRational candidate, AVRational selected)
{
    int candidate_valid = candidate.num > 0 && candidate.den > 0;
    int selected_valid = selected.num > 0 && selected.den > 0;
    if (candidate_valid != selected_valid)
        return candidate_valid ? 1 : -1;
    return candidate_valid ? av_cmp_q(candidate, selected) : 0;
}

static int64_t hls_variant_bitrate(const AVStream *stream)
{
    const AVDictionaryEntry *entry = av_dict_get(stream->metadata,
                                                  "variant_bitrate", NULL, 0);
    if (entry) {
        char *end = NULL;
        int64_t bitrate = strtoll(entry->value, &end, 10);
        if (end != entry->value && !*end && bitrate > 0)
            return bitrate;
    }
    return FFMAX(stream->codecpar->bit_rate, 0);
}

static int compare_hls_video_quality(const AVStream *candidate,
                                     const AVStream *selected)
{
    const AVCodecParameters *candidate_parameters = candidate->codecpar;
    const AVCodecParameters *selected_parameters = selected->codecpar;
    int64_t candidate_pixels = (int64_t) candidate_parameters->width *
                               candidate_parameters->height;
    int64_t selected_pixels = (int64_t) selected_parameters->width *
                              selected_parameters->height;
    if (candidate_pixels != selected_pixels)
        return candidate_pixels > selected_pixels ? 1 : -1;
    int frame_rate = compare_frame_rates(candidate->avg_frame_rate,
                                         selected->avg_frame_rate);
    if (frame_rate)
        return frame_rate;
    int64_t candidate_bitrate = hls_variant_bitrate(candidate);
    int64_t selected_bitrate = hls_variant_bitrate(selected);
    return (candidate_bitrate > selected_bitrate) -
           (candidate_bitrate < selected_bitrate);
}

static int select_hls_video(AVFormatContext *native, unsigned int rank)
{
    if (!native || !native->iformat ||
        !av_match_name("hls", native->iformat->name))
        return -1;
    for (unsigned int index = 0; index < native->nb_streams; index++) {
        AVStream *candidate = native->streams[index];
        if (!hls_video_candidate(candidate))
            continue;
        unsigned int better = 0;
        for (unsigned int other_index = 0; other_index < native->nb_streams;
             other_index++) {
            AVStream *other = native->streams[other_index];
            if (!hls_video_candidate(other))
                continue;
            int comparison = compare_hls_video_quality(other, candidate);
            if (comparison > 0 || (comparison == 0 && other_index < index))
                better++;
        }
        if (better != rank)
            continue;
        for (unsigned int index = 0; index < native->nb_streams; index++) {
            AVStream *stream = native->streams[index];
            if (stream->codecpar->codec_type == AVMEDIA_TYPE_VIDEO &&
                !(stream->disposition & AV_DISPOSITION_ATTACHED_PIC))
                stream->discard = index == (unsigned int) candidate->index ?
                                  AVDISCARD_DEFAULT : AVDISCARD_ALL;
        }
        return candidate->index;
    }
    return -1;
}

#include "hls_input.h"

void up_av_set_debug(int enabled)
{
#ifdef __APPLE__
    up_macos_configure_logging(enabled);
#endif
    av_log_set_level(enabled ? AV_LOG_DEBUG : AV_LOG_QUIET);
}

int up_av_video_decoder_available(const char *name)
{
    const AVCodecDescriptor *codec = avcodec_descriptor_get_by_name(name);
    return codec && preferred_decoder(codec->id);
}

int up_av_format_open(UpAvFormat **format, const char *source, int network,
                      void *interrupt_opaque,
                      UpAvInterruptCallback interrupt_callback,
                      int select_hls, int *selected_hls)
{
    *format = NULL;
    *selected_hls = 0;
    if (network) {
        AVFormatContext *native = avformat_alloc_context();
        if (!native)
            return AVERROR(ENOMEM);
        native->interrupt_callback = (AVIOInterruptCB) {
            interrupt_callback, interrupt_opaque
        };
        AVDictionary *options = NULL;
        network_options(&options);
        int result = network_open(&native, source, select_hls, selected_hls, &options);
        av_dict_free(&options);
        *format = (UpAvFormat *) native;
        return result;
    }
    AVFormatContext *native = avformat_alloc_context();
    if (!native)
        return AVERROR(ENOMEM);
    native->interrupt_callback = (AVIOInterruptCB) {
        interrupt_callback, interrupt_opaque
    };
    int result = 0;
    void *reader = up_read_ahead_open(source, &result);
    if (!reader) {
        avformat_free_context(native);
        return result;
    }
    const int buffer_size = 64 * 1024;
    uint8_t *buffer = av_malloc(buffer_size);
    AVIOContext *io = buffer ? avio_alloc_context(buffer, buffer_size, 0,
                         reader, buffered_read, NULL, buffered_seek) : NULL;
    if (!io) {
        av_free(buffer);
        up_read_ahead_close(reader);
        avformat_free_context(native);
        return AVERROR(ENOMEM);
    }
    native->pb = io;
    native->flags |= AVFMT_FLAG_CUSTOM_IO;
    result = avformat_open_input(&native, source, NULL, NULL);
    if (result < 0)
        buffered_close(&io);
    *format = (UpAvFormat *) native;
    return result;
}

int up_av_format_find_stream_info(UpAvFormat *format)
{
    return avformat_find_stream_info(FORMAT(format), NULL);
}

// Subtitle files are bounded in Rust. Force the requested text demuxer and
// expose only the supplied bytes, even if they look like another media type.
struct SubtitleInput {
    const uint8_t *bytes;
    size_t remaining;
};

static int subtitle_read(void *opaque, uint8_t *buffer, int size)
{
    struct SubtitleInput *input = opaque;
    if (!input->remaining)
        return AVERROR_EOF;
    size_t count = FFMIN(input->remaining, (size_t) size);
    memcpy(buffer, input->bytes, count);
    input->bytes += count;
    input->remaining -= count;
    return (int) count;
}

static void subtitle_close(AVIOContext **io)
{
    av_freep(&(*io)->opaque);
    av_freep(&(*io)->buffer);
    avio_context_free(io);
}

int up_av_subtitles_open(UpAvFormat **format, const char *name,
                         const uint8_t *bytes, size_t length)
{
    *format = NULL;
    const AVInputFormat *demuxer = av_find_input_format(name);
    if (!demuxer)
        return AVERROR_DEMUXER_NOT_FOUND;
    AVFormatContext *native = avformat_alloc_context();
    struct SubtitleInput *input = av_malloc(sizeof(*input));
    uint8_t *buffer = av_malloc(4096);
    AVIOContext *io = native && input && buffer ?
        avio_alloc_context(buffer, 4096, 0, input, subtitle_read, NULL, NULL) : NULL;
    if (!io) {
        av_free(input);
        av_free(buffer);
        avformat_free_context(native);
        return AVERROR(ENOMEM);
    }
    *input = (struct SubtitleInput) {bytes, length};
    native->pb = io;
    native->flags |= AVFMT_FLAG_CUSTOM_IO;
    int result = avformat_open_input(&native, NULL, demuxer, NULL);
    if (result < 0)
        subtitle_close(&io);
    *format = (UpAvFormat *) native;
    return result;
}

void up_av_format_close(UpAvFormat **format)
{
    if (!*format)
        return;
    AVFormatContext *native = FORMAT(*format);
    AVIOContext *io = native->pb;
    int custom_io = native->flags & AVFMT_FLAG_CUSTOM_IO;
    avformat_close_input(&native);
    if (custom_io && io->read_packet == hls_manifest_read) {
        hls_input_free(io->opaque);
        av_freep(&io->buffer);
        avio_context_free(&io);
    } else if (custom_io && io->read_packet == subtitle_read) {
        subtitle_close(&io);
    } else if (custom_io) {
        buffered_close(&io);
    }
    *format = (UpAvFormat *) native;
}

int up_av_select_video_stream(UpAvFormat *format, unsigned int rank)
{
    AVFormatContext *native = FORMAT(format);
    int selected = select_hls_video(native, rank);
    if (selected >= 0 || rank > 0)
        return selected;
    return av_find_best_stream(native, AVMEDIA_TYPE_VIDEO, -1, -1, NULL, 0);
}

int up_av_find_best_stream(UpAvFormat *format, enum UpMediaType type,
                           int related_stream)
{
    if (type == UP_MEDIA_TYPE_VIDEO)
        return up_av_select_video_stream(format, 0);
    return av_find_best_stream(FORMAT(format), media_type(type), -1,
                               related_stream, NULL, 0);
}

unsigned int up_av_stream_count(const UpAvFormat *format)
{
    return format ? FORMAT(format)->nb_streams : 0;
}

enum UpMediaType up_av_stream_type(const UpAvFormat *format,
                                   unsigned int stream_index)
{
    AVStream *stream = stream_at(format, stream_index);
    return stream ? up_media_type(stream->codecpar->codec_type) : UP_MEDIA_TYPE_VIDEO;
}

int up_av_stream_is_default(const UpAvFormat *format,
                            unsigned int stream_index)
{
    AVStream *stream = stream_at(format, stream_index);
    return stream && (stream->disposition & AV_DISPOSITION_DEFAULT);
}

const char *up_av_stream_codec_name(const UpAvFormat *format,
                                    unsigned int stream_index)
{
    AVStream *stream = stream_at(format, stream_index);
    return stream ? avcodec_get_name(stream->codecpar->codec_id) : "unknown";
}

const char *up_av_stream_metadata(const UpAvFormat *format,
                                  unsigned int stream_index,
                                  const char *key)
{
    AVStream *stream = stream_at(format, stream_index);
    if (!stream || !key)
        return NULL;
    const AVDictionaryEntry *entry = av_dict_get(stream->metadata, key, NULL, 0);
    return entry ? entry->value : NULL;
}

double up_av_format_duration(const UpAvFormat *format)
{
    const int64_t duration = format ? FORMAT(format)->duration : AV_NOPTS_VALUE;
    return duration != AV_NOPTS_VALUE && duration > 0
        ? (double) duration / AV_TIME_BASE : NAN;
}

unsigned int up_av_chapter_count(const UpAvFormat *format)
{
    return format ? FORMAT(format)->nb_chapters : 0;
}

const char *up_av_format_metadata(const UpAvFormat *format, const char *key)
{
    const AVDictionaryEntry *entry = format && key
        ? av_dict_get(FORMAT(format)->metadata, key, NULL, 0) : NULL;
    return entry ? entry->value : NULL;
}

double up_av_chapter_start(const UpAvFormat *format, unsigned int index)
{
    if (index >= up_av_chapter_count(format))
        return NAN;
    const AVChapter *chapter = FORMAT(format)->chapters[index];
    if (!chapter || chapter->start == AV_NOPTS_VALUE ||
        chapter->time_base.num <= 0 || chapter->time_base.den <= 0)
        return NAN;
    return (double) chapter->start * av_q2d(chapter->time_base);
}

const char *up_av_chapter_title(const UpAvFormat *format, unsigned int index)
{
    if (index >= up_av_chapter_count(format) || !FORMAT(format)->chapters[index])
        return NULL;
    const AVDictionaryEntry *title = av_dict_get(
        FORMAT(format)->chapters[index]->metadata, "title", NULL, 0);
    return title ? title->value : NULL;
}

void up_av_select_audio_stream(UpAvFormat *format, int stream_index)
{
    AVFormatContext *native = FORMAT(format);
    if (!native->iformat || !av_match_name("hls", native->iformat->name))
        return;
    for (unsigned int i = 0; i < native->nb_streams; i++) {
        AVStream *stream = native->streams[i];
        if (stream->codecpar->codec_type == AVMEDIA_TYPE_AUDIO)
            stream->discard = stream->index == stream_index ?
                              AVDISCARD_DEFAULT : AVDISCARD_ALL;
    }
}

int up_av_hls_finish_discovery(UpAvFormat *format, int video_index)
{
    AVFormatContext *native = FORMAT(format);
    if (!native->pb || native->pb->read_packet != hls_manifest_read)
        return 0;
    struct HlsInput *input = native->opaque;
    int error = atomic_load(&input->http_error);
    if (!error)
        return 0;
    /* Discovery probes every rendition, including unused audio. If it saw a
     * rejected request, replay with the selected streams so only failures in
     * those streams affect playback. Healthy startup needs no extra seek. */
    double start = native->start_time == AV_NOPTS_VALUE ? 0.0 :
                   (double) native->start_time / AV_TIME_BASE;
    int result = up_av_seek(format, video_index, start);
    /* A broken rendition can make the full master unseekable. Preserve the
     * actual media failure instead of replacing it with a misleading EPERM. */
    return result < 0 && result != AVERROR_EXIT ? error : result;
}

int up_av_read_frame(UpAvFormat *format, UpAvPacket *packet)
{
    AVFormatContext *native = FORMAT(format);
    int result = av_read_frame(native, PACKET(packet));
    /* HLS can skip rejected segments and report EOF. Preserve the HTTP error
     * so an expired signed URL is not mistaken for a completed video. */
    if (result == AVERROR_EOF && native->pb &&
        native->pb->read_packet == hls_manifest_read) {
        struct HlsInput *input = native->opaque;
        int error = atomic_load(&input->http_error);
        if (error < 0)
            return error;
    }
    return result;
}

int up_av_seek(UpAvFormat *format, int stream_index, double target_seconds)
{
    AVStream *stream = stream_at(format, (unsigned int) stream_index);
    if (!stream || stream->time_base.num <= 0 || stream->time_base.den <= 0)
        return AVERROR(EINVAL);
    double ticks = target_seconds * stream->time_base.den / stream->time_base.num;
    // INT64_MIN is FFmpeg's sentinel for a missing timestamp.
    if (!isfinite(ticks) || ticks <= (double) INT64_MIN || ticks >= (double) INT64_MAX)
        return AVERROR(EINVAL);
    // A backward seek must not round up to a keyframe after the target.
    int64_t timestamp = (int64_t) floor(ticks);
    AVFormatContext *native = FORMAT(format);
    int result = av_seek_frame(native, stream_index, timestamp, AVSEEK_FLAG_BACKWARD);
    // Seeking loads the relevant fragment's sample index. MOV indexes by DTS,
    // so a nearby keyframe can be presented after the requested picture.
    if (result >= 0 && stream->codecpar->video_delay > 0 &&
        av_match_name("mov", native->iformat->name)) {
        int sample = av_index_search_timestamp(stream, timestamp,
                                               AVSEEK_FLAG_BACKWARD | AVSEEK_FLAG_ANY);
        int key = av_index_search_timestamp(stream, timestamp, AVSEEK_FLAG_BACKWARD);
        if (key > 0 && sample >= key && sample - key < stream->codecpar->video_delay) {
            const AVIndexEntry *entry = avformat_index_get_entry(stream, key);
            if (entry && entry->timestamp > INT64_MIN + 1)
                result = av_seek_frame(native, stream_index, entry->timestamp - 1,
                                       AVSEEK_FLAG_BACKWARD);
        }
    }
    if (result >= 0 && native->pb &&
        native->pb->read_packet == hls_manifest_read) {
        struct HlsInput *input = native->opaque;
        atomic_store(&input->http_error, 0);
    }
    return result;
}

UpAvDecoder *up_av_decoder_open(UpAvFormat *format, int stream_index,
                                void *hardware_device, int prefer_hardware)
{
    decoder_error[0] = '\0';
    AVStream *stream = stream_at(format, (unsigned int) stream_index);
    if (!stream) {
        snprintf(decoder_error, sizeof(decoder_error), "invalid stream index");
        return NULL;
    }
    AVCodecParameters *parameters = stream->codecpar;
    const AVCodec *codec = preferred_decoder(parameters->codec_id);
#ifdef __linux__
    const UpVulkanDevice *vulkan = hardware_device;
    AVBufferRef *reference = vulkan ? vulkan->ref : NULL;
    if (prefer_hardware && reference) {
        const AVHWDeviceContext *device = (const AVHWDeviceContext *) reference->data;
        prefer_hardware = vulkan_can_decode(device->hwctx, parameters);
    }
#else
    AVBufferRef *reference = hardware_device;
#endif
    if (prefer_hardware && reference) {
        const AVCodec *native = avcodec_find_decoder_by_name(avcodec_get_name(parameters->codec_id));
        if (native && decoder_supports_hardware(native, reference, parameters))
            codec = native;
    }
    if (!codec) {
        snprintf(decoder_error, sizeof(decoder_error),
                 "no decoder is available for the selected stream");
        return NULL;
    }

    UpAvDecoder *decoder = calloc(1, sizeof(*decoder));
    if (!decoder) {
        snprintf(decoder_error, sizeof(decoder_error), "out of memory");
        return NULL;
    }
    decoder->context = avcodec_alloc_context3(codec);
    decoder->stream_index = stream_index;
    decoder->time_base = stream->time_base;
    AVRational rate = av_guess_frame_rate(FORMAT(format), stream, NULL);
    decoder->frame_duration = rate.num > 0 && rate.den > 0
        ? (double) rate.den / rate.num : 1.0 / 60.0;
    if (!decoder->context) {
        snprintf(decoder_error, sizeof(decoder_error), "out of memory");
        free(decoder);
        return NULL;
    }
    int result = avcodec_parameters_to_context(decoder->context, parameters);
    if (result < 0) {
        set_decoder_error("could not configure decoder", result);
        goto fail;
    }
    decoder->context->pkt_timebase = stream->time_base;
    decoder->uses_hardware = prefer_hardware && reference &&
        decoder_supports_hardware(codec, reference, parameters);
    if (decoder->uses_hardware) {
#ifdef __linux__
        decoder->sampler = vulkan->sampler;
#endif
        decoder->context->get_format = choose_hardware_format;
        decoder->context->hw_device_ctx = av_buffer_ref(reference);
#ifdef __APPLE__
        decoder->context->extra_hw_frames = 4;
#else
        decoder->context->extra_hw_frames = 16;
#endif
        if (!decoder->context->hw_device_ctx) {
            snprintf(decoder_error, sizeof(decoder_error),
                     "could not retain the hardware decoder device");
            goto fail;
        }
    }
#ifdef __APPLE__
    if (decoder->uses_hardware)
        decoder->async = up_async_decoder_create(parameters, decoder->time_base);
    if (decoder->async)
        return decoder;
#endif
    result = avcodec_open2(decoder->context, codec, NULL);
    if (result < 0) {
        set_decoder_error("could not open decoder", result);
        goto fail;
    }
    /* HLS exposes subtitle metadata with packets discarded by default. The
     * player decodes each available subtitle track for its track switcher. */
    if (parameters->codec_type == AVMEDIA_TYPE_SUBTITLE)
        stream->discard = AVDISCARD_DEFAULT;
    return decoder;

fail:
    avcodec_free_context(&decoder->context);
    free(decoder);
    return NULL;
}

const char *up_av_decoder_error(void)
{
    return decoder_error[0] ? decoder_error : "unknown decoder error";
}

void up_av_decoder_free(UpAvDecoder **decoder)
{
    if (!decoder || !*decoder)
        return;
#ifdef __APPLE__
    up_async_decoder_destroy((*decoder)->async);
#endif
    avcodec_free_context(&(*decoder)->context);
    free(*decoder);
    *decoder = NULL;
}

int up_av_decoder_stream_index(const UpAvDecoder *decoder)
{
    return decoder->stream_index;
}

double up_av_decoder_time_base(const UpAvDecoder *decoder)
{
    return av_q2d(decoder->time_base);
}

double up_av_decoder_frame_duration(const UpAvDecoder *decoder)
{
    return decoder->frame_duration;
}

int up_av_decoder_uses_hardware(const UpAvDecoder *decoder)
{
    return decoder->uses_hardware;
}

int up_av_decoder_width(const UpAvDecoder *decoder)
{
    return decoder->context->width;
}

int up_av_decoder_height(const UpAvDecoder *decoder)
{
    return decoder->context->height;
}

int up_av_decoder_send_packet(UpAvDecoder *decoder, const UpAvPacket *packet)
{
#ifdef __APPLE__
    if (decoder->async) {
        if (packet && decoder->context->skip_frame == AVDISCARD_NONKEY &&
            !(PACKET(packet)->flags & AV_PKT_FLAG_KEY)) return 0;
        return up_async_decoder_send(decoder->async, PACKET(packet));
    }
#endif
    return avcodec_send_packet(decoder->context, PACKET(packet));
}

int up_av_decoder_receive_frame(UpAvDecoder *decoder, UpAvFrame **frame)
{
#ifdef __APPLE__
    if (decoder->async) {
        AVFrame *native = NULL;
        int result = up_async_decoder_receive(decoder->async, &native);
        if (!result) *frame = (UpAvFrame *)native;
        return result;
    }
#endif
    AVFrame *native = av_frame_alloc();
    if (!native)
        return AVERROR(ENOMEM);
    int result = avcodec_receive_frame(decoder->context, native);
    if (result < 0) {
        av_frame_free(&native);
        return result;
    }
#ifdef __linux__
    // av_frame_clone preserves this borrowed pointer for the crop worker.
    if (native->format == AV_PIX_FMT_VULKAN)
        native->opaque = decoder->sampler;
#endif
    *frame = (UpAvFrame *) native;
    return 0;
}

void up_av_decoder_flush(UpAvDecoder *decoder)
{
#ifdef __APPLE__
    if (decoder->async) { up_async_decoder_flush(decoder->async); return; }
#endif
    avcodec_flush_buffers(decoder->context);
}

void up_av_decoder_skip_nonkey(UpAvDecoder *decoder, int skip)
{
    decoder->context->skip_frame = skip ? AVDISCARD_NONKEY : AVDISCARD_DEFAULT;
}

UpAvPacket *up_av_packet_alloc(void)
{
    return (UpAvPacket *) av_packet_alloc();
}

UpAvPacket *up_av_packet_clone(const UpAvPacket *packet)
{
    return (UpAvPacket *) av_packet_clone(PACKET(packet));
}

int up_av_packet_size(const UpAvPacket *packet)
{
    return PACKET(packet)->size;
}

int up_av_packet_is_key(const UpAvPacket *packet)
{
    return !!(PACKET(packet)->flags & AV_PKT_FLAG_KEY);
}

void up_av_packet_free(UpAvPacket **packet)
{
    AVPacket *native = PACKET(*packet);
    av_packet_free(&native);
    *packet = (UpAvPacket *) native;
}

void up_av_packet_unref(UpAvPacket *packet)
{
    av_packet_unref(PACKET(packet));
}

int up_av_packet_stream_index(const UpAvPacket *packet)
{
    return PACKET(packet)->stream_index;
}

int64_t up_av_packet_pts(const UpAvPacket *packet)
{
    return PACKET(packet)->pts;
}

int64_t up_av_packet_duration(const UpAvPacket *packet)
{
    return PACKET(packet)->duration;
}

void up_av_frame_free(UpAvFrame **frame)
{
    AVFrame *native = FRAME(*frame);
    av_frame_free(&native);
    *frame = (UpAvFrame *) native;
}

int up_av_frame_is_hardware(const UpAvFrame *frame)
{
    const AVPixFmtDescriptor *description = av_pix_fmt_desc_get(FRAME(frame)->format);
    return description && (description->flags & AV_PIX_FMT_FLAG_HWACCEL);
}

int64_t up_av_frame_timestamp(const UpAvFrame *frame)
{
    return FRAME(frame)->best_effort_timestamp;
}

int64_t up_av_frame_duration(const UpAvFrame *frame)
{
    return FRAME(frame)->duration;
}

static int64_t metadata_bitrate(AVStream *stream)
{
    const AVDictionaryEntry *entry = av_dict_get(stream->metadata, "BPS", NULL,
                                                  AV_DICT_IGNORE_SUFFIX);
    if (!entry || !entry->value)
        return 0;
    errno = 0;
    char *end = NULL;
    long long value = strtoll(entry->value, &end, 10);
    return errno == 0 && end != entry->value ? value : 0;
}

static int unusable_color_name(const char *name)
{
    return !name || !strcmp(name, "unknown") || !strcmp(name, "reserved");
}

int up_av_video_info(const UpAvFormat *format, const UpAvDecoder *decoder,
                     const UpAvFrame *frame, UpVideoInfo *info)
{
    AVFormatContext *native_format = FORMAT(format);
    AVStream *stream = stream_at(format, (unsigned int) decoder->stream_index);
    AVFrame *native_frame = FRAME(frame);
    if (!native_format || !stream || !info)
        return 0;
    AVCodecParameters *parameters = stream->codecpar;
    AVFrame fallback = {
        .width = parameters->width, .height = parameters->height,
        .colorspace = parameters->color_space,
        .color_primaries = parameters->color_primaries,
        .color_trc = parameters->color_trc,
        .color_range = parameters->color_range,
    };
    if (!native_frame)
        native_frame = &fallback;
    memset(info, 0, sizeof(*info));
    info->codec = avcodec_get_name(parameters->codec_id);
    info->profile = avcodec_profile_name(parameters->codec_id, parameters->profile);
    enum AVPixelFormat pixel_format = decoder->context->sw_pix_fmt != AV_PIX_FMT_NONE
        ? decoder->context->sw_pix_fmt : parameters->format;
    info->pixel_format = av_get_pix_fmt_name(pixel_format);
    info->width = native_frame->width;
    info->height = native_frame->height;
    info->declared_bitrate = parameters->bit_rate;
    info->metadata_bitrate = metadata_bitrate(stream);
    info->container_bitrate = native_format->bit_rate;
    info->frame_rate = av_q2d(av_guess_frame_rate(native_format, stream, NULL));

    const int assume_hd = info->width >= 1280 || info->height > 576;
    const AVPixFmtDescriptor *pixel_description =
        av_pix_fmt_desc_get(pixel_format);
    const int is_rgb = pixel_description &&
        (pixel_description->flags & AV_PIX_FMT_FLAG_RGB);
    enum AVColorSpace space = native_frame->colorspace;
    const char *space_name = av_color_space_name(space);
    if (space == AVCOL_SPC_UNSPECIFIED || unusable_color_name(space_name) ||
        (space == AVCOL_SPC_RGB && !is_rgb)) {
        space = parameters->color_space;
        space_name = av_color_space_name(space);
    }
    if (space == AVCOL_SPC_UNSPECIFIED || unusable_color_name(space_name) ||
        (space == AVCOL_SPC_RGB && !is_rgb)) {
        info->color_space = is_rgb ? "rgb" : assume_hd ? "bt709" : "bt601";
        info->color_space_assumed = 1;
    } else {
        info->color_space = space_name;
    }

    enum AVColorPrimaries primaries = native_frame->color_primaries;
    const char *primaries_name = av_color_primaries_name(primaries);
    if (primaries == AVCOL_PRI_UNSPECIFIED ||
        unusable_color_name(primaries_name)) {
        primaries = parameters->color_primaries;
        primaries_name = av_color_primaries_name(primaries);
    }
    if (primaries == AVCOL_PRI_UNSPECIFIED ||
        unusable_color_name(primaries_name)) {
        if (assume_hd)
            info->color_primaries = "bt709";
        else if (info->height == 576)
            info->color_primaries = "bt601-625";
        else if (info->height == 480 || info->height == 486)
            info->color_primaries = "bt601-525";
        else
            info->color_primaries = "bt709";
        info->color_primaries_assumed = 1;
    } else {
        info->color_primaries = primaries_name;
    }

    enum AVColorTransferCharacteristic transfer = native_frame->color_trc;
    const char *transfer_name = av_color_transfer_name(transfer);
    if (transfer == AVCOL_TRC_UNSPECIFIED || unusable_color_name(transfer_name)) {
        transfer = parameters->color_trc;
        transfer_name = av_color_transfer_name(transfer);
    }
    if (transfer == AVCOL_TRC_UNSPECIFIED || unusable_color_name(transfer_name)) {
        /* This is libplacebo's effective default for unknown SDR transfer. */
        info->color_transfer = "bt1886";
        info->color_transfer_assumed = 1;
    } else {
        info->color_transfer = transfer_name;
    }
    if (transfer == AVCOL_TRC_SMPTE2084)
        info->hdr_kind = UP_HDR_KIND_PQ;
    else if (transfer == AVCOL_TRC_ARIB_STD_B67)
        info->hdr_kind = UP_HDR_KIND_HLG;
    else
        info->hdr_kind = UP_HDR_KIND_SDR;

    enum AVColorRange range = native_frame->color_range;
    if (range == AVCOL_RANGE_UNSPECIFIED)
        range = parameters->color_range;
    if (range == AVCOL_RANGE_UNSPECIFIED) {
        const char *name = info->pixel_format ? info->pixel_format : "";
        int full = !strncmp(name, "yuvj", 4) || !strncmp(name, "rgb", 3) ||
            !strncmp(name, "gbr", 3);
        range = full ? AVCOL_RANGE_JPEG : AVCOL_RANGE_MPEG;
        info->color_range_assumed = 1;
    }
    info->color_range = av_color_range_name(range);
    return 1;
}

double up_av_frame_audio_duration(const UpAvFrame *frame)
{
    const AVFrame *native = FRAME(frame);
    return native->sample_rate > 0
        ? (double) native->nb_samples / native->sample_rate : 0.0;
}

int up_av_audio_converter_matches(const UpAvAudioConverter *converter,
                                   const UpAvFrame *frame)
{
    const AVFrame *native = FRAME(frame);
    return converter->input_rate == native->sample_rate &&
        converter->input_format == native->format &&
        av_channel_layout_compare(&converter->input_layout,
                                   &native->ch_layout) == 0;
}

int up_av_audio_converter_drain_capacity(UpAvAudioConverter *converter)
{
    return swr_get_out_samples(converter->context, 0);
}

int up_av_audio_converter_drain(UpAvAudioConverter *converter, float *output,
                                 int output_frames)
{
    uint8_t *planes[] = { (uint8_t *) output };
    return swr_convert(converter->context, planes, output_frames, NULL, 0);
}

/* Reject changed input until the caller drains and replaces the converter.
 * swr_convert assumes its input planes match the configured layout. */
static int prepare_audio_converter(UpAvAudioConverter *converter,
                                    const AVFrame *frame)
{
    if (converter->context)
        return up_av_audio_converter_matches(converter, (const UpAvFrame *) frame)
            ? 0 : AVERROR_INPUT_CHANGED;

    SwrContext *context = NULL;
    AVChannelLayout layout = {0};
    int result = av_channel_layout_copy(&layout, &frame->ch_layout);
    if (result >= 0)
        result = swr_alloc_set_opts2(&context, &converter->output_layout,
                                     AV_SAMPLE_FMT_FLT, converter->output_rate,
                                     &frame->ch_layout, frame->format,
                                     frame->sample_rate, 0, NULL);
    if (result >= 0)
        result = swr_init(context);
    if (result < 0) {
        swr_free(&context);
        av_channel_layout_uninit(&layout);
        return result;
    }
    swr_free(&converter->context);
    av_channel_layout_uninit(&converter->input_layout);
    converter->context = context;
    converter->input_layout = layout;
    converter->input_format = frame->format;
    converter->input_rate = frame->sample_rate;
    return 0;
}

UpAvAudioConverter *up_av_audio_converter_create(const UpAvFrame *frame,
                                                  int output_rate,
                                                  int output_channels,
                                                  int *error)
{
    UpAvAudioConverter *converter = calloc(1, sizeof(*converter));
    if (!converter) {
        if (error)
            *error = AVERROR(ENOMEM);
        return NULL;
    }
    av_channel_layout_default(&converter->output_layout, output_channels);
    converter->output_rate = output_rate;
    int result = prepare_audio_converter(converter, FRAME(frame));
    if (error)
        *error = result;
    if (result < 0) {
        up_av_audio_converter_free(&converter);
        return NULL;
    }
    return converter;
}

void up_av_audio_converter_free(UpAvAudioConverter **converter)
{
    if (!converter || !*converter)
        return;
    swr_free(&(*converter)->context);
    av_channel_layout_uninit(&(*converter)->output_layout);
    av_channel_layout_uninit(&(*converter)->input_layout);
    free(*converter);
    *converter = NULL;
}

int up_av_audio_converter_capacity(UpAvAudioConverter *converter,
                                   const UpAvFrame *frame)
{
    int result = prepare_audio_converter(converter, FRAME(frame));
    if (result < 0)
        return result;
    return swr_get_out_samples(converter->context, FRAME(frame)->nb_samples);
}

int up_av_audio_converter_convert(UpAvAudioConverter *converter,
                                  const UpAvFrame *frame, float *output,
                                  int output_frames)
{
    uint8_t *output_planes[] = { (uint8_t *) output };
    AVFrame *native = FRAME(frame);
    int result = prepare_audio_converter(converter, native);
    if (result < 0)
        return result;
    return swr_convert(converter->context, output_planes, output_frames,
                       (const uint8_t **) native->extended_data,
                       native->nb_samples);
}

UpAvSubtitle *up_av_decode_subtitle(UpAvDecoder *decoder,
                                    const UpAvPacket *packet, int *result)
{
    UpAvSubtitle *subtitle = calloc(1, sizeof(*subtitle));
    if (!subtitle) {
        *result = AVERROR(ENOMEM);
        return NULL;
    }
    int got_subtitle = 0;
    *result = avcodec_decode_subtitle2(decoder->context, &subtitle->value,
                                       &got_subtitle, PACKET(packet));
    if (*result < 0 || !got_subtitle) {
        if (got_subtitle)
            avsubtitle_free(&subtitle->value);
        free(subtitle);
        return NULL;
    }
    return subtitle;
}

void up_av_subtitle_free(UpAvSubtitle **subtitle)
{
    if (!subtitle || !*subtitle)
        return;
    avsubtitle_free(&(*subtitle)->value);
    free(*subtitle);
    *subtitle = NULL;
}

void up_av_subtitle_info(const UpAvSubtitle *subtitle, UpSubtitleInfo *info)
{
    info->pts = subtitle->value.pts;
    info->start_display_time = subtitle->value.start_display_time;
    info->end_display_time = subtitle->value.end_display_time;
    info->rect_count = subtitle->value.num_rects;
}

int up_av_subtitle_rect(const UpAvSubtitle *subtitle, unsigned int index,
                        UpSubtitleRectView *view)
{
    if (!subtitle || index >= subtitle->value.num_rects || !view)
        return 0;
    AVSubtitleRect *rect = subtitle->value.rects[index];
    if (!rect)
        return 0;
    memset(view, 0, sizeof(*view));
    switch (rect->type) {
    case SUBTITLE_BITMAP:
        view->type = UP_SUBTITLE_RECT_BITMAP;
        break;
    case SUBTITLE_TEXT:
        view->type = UP_SUBTITLE_RECT_TEXT;
        break;
    case SUBTITLE_ASS:
        view->type = UP_SUBTITLE_RECT_ASS;
        break;
    default:
        view->type = UP_SUBTITLE_RECT_OTHER;
        break;
    }
    view->x = rect->x;
    view->y = rect->y;
    view->width = rect->w;
    view->height = rect->h;
    view->line_size = rect->linesize[0];
    view->color_count = rect->nb_colors;
    view->pixels = rect->data[0];
    view->palette = rect->data[1];
    view->text = rect->type == SUBTITLE_ASS ? rect->ass : rect->text;
    return 1;
}

UpAvFrame *up_av_frame_black(void)
{
    AVFrame *frame = av_frame_alloc();
    if (!frame) return NULL;
    frame->format = AV_PIX_FMT_RGB24;
    frame->width = frame->height = 16;
    frame->sample_aspect_ratio = (AVRational) {1, 1};
    frame->color_range = AVCOL_RANGE_JPEG;
    frame->colorspace = AVCOL_SPC_RGB;
    frame->color_primaries = AVCOL_PRI_BT709;
    frame->color_trc = AVCOL_TRC_IEC61966_2_1;
    if (av_frame_get_buffer(frame, 0) < 0) {
        av_frame_free(&frame);
        return NULL;
    }
    memset(frame->data[0], 0, (size_t) frame->linesize[0] * frame->height);
    return (UpAvFrame *) frame;
}

UpAvFrame *up_av_decoder_placeholder(const UpAvDecoder *decoder)
{
    AVFrame *frame = av_frame_alloc();
    if (!frame) return NULL;
    const AVCodecContext *context = decoder->context;
    frame->width = context->width;
    frame->height = context->height;
    frame->sample_aspect_ratio = context->sample_aspect_ratio;
    frame->colorspace = context->colorspace;
    frame->color_primaries = context->color_primaries;
    frame->color_trc = context->color_trc;
    frame->color_range = context->color_range;
    return (UpAvFrame *)frame;
}

int up_av_sha256(const uint8_t *data, size_t length, uint8_t *digest)
{
    struct AVSHA *sha = av_sha_alloc();
    if (!sha) return 0;
    if (av_sha_init(sha, 256) < 0) { av_free(sha); return 0; }
    av_sha_update(sha, data, length);
    av_sha_final(sha, digest);
    av_free(sha);
    return 1;
}
