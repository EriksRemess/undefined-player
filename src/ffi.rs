// Stable Rust declarations for the public C compatibility layer.
// Keep these signatures in sync with the corresponding headers in native/.

pub const UP_MOD_CTRL: u16 = 2;
pub const UP_MOD_SHIFT: u16 = 1;
pub const UP_MOUSE_BUTTON_LEFT: u32 = 1;
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct UpAvFormat {
    _unused: [u8; 0],
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct UpAvDecoder {
    _unused: [u8; 0],
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct UpAvPacket {
    _unused: [u8; 0],
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct UpAvFrame {
    _unused: [u8; 0],
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct UpAvAudioConverter {
    _unused: [u8; 0],
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct UpAvSubtitle {
    _unused: [u8; 0],
}
pub const UpMediaType_UP_MEDIA_TYPE_VIDEO: UpMediaType = 0;
pub const UpMediaType_UP_MEDIA_TYPE_AUDIO: UpMediaType = 1;
pub const UpMediaType_UP_MEDIA_TYPE_SUBTITLE: UpMediaType = 2;
pub type UpMediaType = ::std::os::raw::c_uint;
pub const UpHdrKind_UP_HDR_KIND_SDR: UpHdrKind = 0;
pub const UpHdrKind_UP_HDR_KIND_PQ: UpHdrKind = 1;
pub const UpHdrKind_UP_HDR_KIND_HLG: UpHdrKind = 2;
pub const UpHdrKind_UP_HDR_KIND_UNKNOWN: UpHdrKind = 3;
pub type UpHdrKind = ::std::os::raw::c_uint;
pub const UpSubtitleRectType_UP_SUBTITLE_RECT_OTHER: UpSubtitleRectType = 0;
pub const UpSubtitleRectType_UP_SUBTITLE_RECT_BITMAP: UpSubtitleRectType = 1;
pub const UpSubtitleRectType_UP_SUBTITLE_RECT_TEXT: UpSubtitleRectType = 2;
pub const UpSubtitleRectType_UP_SUBTITLE_RECT_ASS: UpSubtitleRectType = 3;
pub type UpSubtitleRectType = ::std::os::raw::c_uint;
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct UpVideoInfo {
    pub codec: *const ::std::os::raw::c_char,
    pub profile: *const ::std::os::raw::c_char,
    pub pixel_format: *const ::std::os::raw::c_char,
    pub color_space: *const ::std::os::raw::c_char,
    pub color_primaries: *const ::std::os::raw::c_char,
    pub color_transfer: *const ::std::os::raw::c_char,
    pub color_range: *const ::std::os::raw::c_char,
    pub width: ::std::os::raw::c_int,
    pub height: ::std::os::raw::c_int,
    pub declared_bitrate: i64,
    pub metadata_bitrate: i64,
    pub container_bitrate: i64,
    pub frame_rate: f64,
    pub hdr_kind: UpHdrKind,
    pub color_space_assumed: ::std::os::raw::c_int,
    pub color_primaries_assumed: ::std::os::raw::c_int,
    pub color_transfer_assumed: ::std::os::raw::c_int,
    pub color_range_assumed: ::std::os::raw::c_int,
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct UpSubtitleInfo {
    pub pts: i64,
    pub start_display_time: u32,
    pub end_display_time: u32,
    pub rect_count: ::std::os::raw::c_uint,
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct UpSubtitleRectView {
    pub type_: UpSubtitleRectType,
    pub x: ::std::os::raw::c_int,
    pub y: ::std::os::raw::c_int,
    pub width: ::std::os::raw::c_int,
    pub height: ::std::os::raw::c_int,
    pub line_size: ::std::os::raw::c_int,
    pub color_count: ::std::os::raw::c_int,
    pub pixels: *const u8,
    pub palette: *const u8,
    pub text: *const ::std::os::raw::c_char,
}
unsafe extern "C" {
    pub fn up_av_set_debug(enabled: ::std::os::raw::c_int);
}
unsafe extern "C" {
    pub fn up_av_error_string(
        code: ::std::os::raw::c_int,
        buffer: *mut ::std::os::raw::c_char,
        buffer_size: usize,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_error_is_again(code: ::std::os::raw::c_int) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_error_is_eof(code: ::std::os::raw::c_int) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_error_is_invalid_data(code: ::std::os::raw::c_int) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_video_decoder_available(
        name: *const ::std::os::raw::c_char,
    ) -> ::std::os::raw::c_int;
    pub fn up_av_subtitles_open(
        format: *mut *mut UpAvFormat,
        name: *const std::ffi::c_char,
        bytes: *const u8,
        length: usize,
    ) -> i32;
    pub fn up_av_format_open(
        format: *mut *mut UpAvFormat,
        source: *const ::std::os::raw::c_char,
        network: ::std::os::raw::c_int,
        interrupt_opaque: *mut ::std::os::raw::c_void,
        interrupt_callback: UpAvInterruptCallback,
        select_hls: ::std::os::raw::c_int,
        selected_hls: *mut ::std::os::raw::c_int,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_format_find_stream_info(format: *mut UpAvFormat) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_format_close(format: *mut *mut UpAvFormat);
}
pub type UpAvInterruptCallback = ::std::option::Option<
    unsafe extern "C" fn(opaque: *mut ::std::os::raw::c_void) -> ::std::os::raw::c_int,
>;
unsafe extern "C" {
    pub fn up_av_select_video_stream(
        format: *mut UpAvFormat,
        rank: ::std::os::raw::c_uint,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_find_best_stream(
        format: *mut UpAvFormat,
        type_: UpMediaType,
        related_stream: ::std::os::raw::c_int,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_stream_count(format: *const UpAvFormat) -> ::std::os::raw::c_uint;
}
unsafe extern "C" {
    pub fn up_av_stream_type(
        format: *const UpAvFormat,
        stream_index: ::std::os::raw::c_uint,
    ) -> UpMediaType;
}
unsafe extern "C" {
    pub fn up_av_stream_is_default(
        format: *const UpAvFormat,
        stream_index: ::std::os::raw::c_uint,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_stream_codec_name(
        format: *const UpAvFormat,
        stream_index: ::std::os::raw::c_uint,
    ) -> *const ::std::os::raw::c_char;
}
unsafe extern "C" {
    pub fn up_av_stream_metadata(
        format: *const UpAvFormat,
        stream_index: ::std::os::raw::c_uint,
        key: *const ::std::os::raw::c_char,
    ) -> *const ::std::os::raw::c_char;
}
unsafe extern "C" {
    pub fn up_av_format_duration(format: *const UpAvFormat) -> f64;
    pub fn up_av_artwork_png(
        format: *const UpAvFormat,
        index: u32,
        png_size: *mut usize,
    ) -> *mut u8;
    pub fn up_av_artwork_free(data: *mut u8);
    pub fn up_av_stream_attached_picture(
        format: *const UpAvFormat,
        index: u32,
        data: *mut *const u8,
    ) -> usize;
    pub fn up_av_format_metadata(
        format: *const UpAvFormat,
        key: *const ::std::os::raw::c_char,
    ) -> *const ::std::os::raw::c_char;
    pub fn up_av_chapter_count(format: *const UpAvFormat) -> u32;
    pub fn up_av_chapter_start(format: *const UpAvFormat, index: u32) -> f64;
    pub fn up_av_chapter_title(
        format: *const UpAvFormat,
        index: u32,
    ) -> *const ::std::os::raw::c_char;
}
unsafe extern "C" {
    pub fn up_av_read_frame(
        format: *mut UpAvFormat,
        packet: *mut UpAvPacket,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_select_audio_stream(format: *mut UpAvFormat, stream_index: ::std::os::raw::c_int);
    pub fn up_av_hls_finish_discovery(
        format: *mut UpAvFormat,
        video_index: ::std::os::raw::c_int,
    ) -> ::std::os::raw::c_int;
    pub fn up_av_seek(
        format: *mut UpAvFormat,
        stream_index: ::std::os::raw::c_int,
        target_seconds: f64,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_decoder_open(
        format: *mut UpAvFormat,
        stream_index: ::std::os::raw::c_int,
        hardware_device: *mut ::std::os::raw::c_void,
        prefer_hardware: ::std::os::raw::c_int,
    ) -> *mut UpAvDecoder;
}
unsafe extern "C" {
    pub fn up_av_decoder_error() -> *const ::std::os::raw::c_char;
}
unsafe extern "C" {
    pub fn up_av_decoder_free(decoder: *mut *mut UpAvDecoder);
}
unsafe extern "C" {
    pub fn up_av_decoder_stream_index(decoder: *const UpAvDecoder) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_decoder_time_base(decoder: *const UpAvDecoder) -> f64;
    pub fn up_av_decoder_frame_duration(decoder: *const UpAvDecoder) -> f64;
}
unsafe extern "C" {
    pub fn up_av_decoder_uses_hardware(decoder: *const UpAvDecoder) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_decoder_width(decoder: *const UpAvDecoder) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_decoder_height(decoder: *const UpAvDecoder) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_decoder_send_packet(
        decoder: *mut UpAvDecoder,
        packet: *const UpAvPacket,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_decoder_receive_frame(
        decoder: *mut UpAvDecoder,
        frame: *mut *mut UpAvFrame,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_decoder_flush(decoder: *mut UpAvDecoder);
    pub fn up_av_decoder_skip_nonkey(decoder: *mut UpAvDecoder, skip: ::std::os::raw::c_int);
}
unsafe extern "C" {
    pub fn up_av_packet_alloc() -> *mut UpAvPacket;
    pub fn up_av_packet_clone(packet: *const UpAvPacket) -> *mut UpAvPacket;
    pub fn up_av_packet_size(packet: *const UpAvPacket) -> ::std::os::raw::c_int;
    pub fn up_av_packet_is_key(packet: *const UpAvPacket) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_packet_free(packet: *mut *mut UpAvPacket);
}
unsafe extern "C" {
    pub fn up_av_packet_unref(packet: *mut UpAvPacket);
}
unsafe extern "C" {
    pub fn up_av_packet_stream_index(packet: *const UpAvPacket) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_packet_pts(packet: *const UpAvPacket) -> i64;
}
unsafe extern "C" {
    pub fn up_av_packet_duration(packet: *const UpAvPacket) -> i64;
}
unsafe extern "C" {
    pub fn up_av_frame_free(frame: *mut *mut UpAvFrame);
}
unsafe extern "C" {
    pub fn up_av_frame_is_hardware(frame: *const UpAvFrame) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_frame_timestamp(frame: *const UpAvFrame) -> i64;
}
unsafe extern "C" {
    pub fn up_av_frame_duration(frame: *const UpAvFrame) -> i64;
}
unsafe extern "C" {
    pub fn up_av_video_info(
        format: *const UpAvFormat,
        decoder: *const UpAvDecoder,
        frame: *const UpAvFrame,
        info: *mut UpVideoInfo,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_frame_audio_duration(frame: *const UpAvFrame) -> f64;
    pub fn up_av_audio_converter_matches(
        converter: *const UpAvAudioConverter,
        frame: *const UpAvFrame,
    ) -> ::std::os::raw::c_int;
    pub fn up_av_audio_converter_drain_capacity(
        converter: *mut UpAvAudioConverter,
    ) -> ::std::os::raw::c_int;
    pub fn up_av_audio_converter_drain(
        converter: *mut UpAvAudioConverter,
        output: *mut f32,
        output_frames: ::std::os::raw::c_int,
    ) -> ::std::os::raw::c_int;
    pub fn up_av_audio_converter_create(
        frame: *const UpAvFrame,
        output_rate: ::std::os::raw::c_int,
        output_channels: ::std::os::raw::c_int,
        error: *mut ::std::os::raw::c_int,
    ) -> *mut UpAvAudioConverter;
}
unsafe extern "C" {
    pub fn up_av_audio_converter_free(converter: *mut *mut UpAvAudioConverter);
}
unsafe extern "C" {
    pub fn up_av_audio_converter_capacity(
        converter: *mut UpAvAudioConverter,
        frame: *const UpAvFrame,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_audio_converter_convert(
        converter: *mut UpAvAudioConverter,
        frame: *const UpAvFrame,
        output: *mut f32,
        output_frames: ::std::os::raw::c_int,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_av_decode_subtitle(
        decoder: *mut UpAvDecoder,
        packet: *const UpAvPacket,
        result: *mut ::std::os::raw::c_int,
    ) -> *mut UpAvSubtitle;
}
unsafe extern "C" {
    pub fn up_av_subtitle_free(subtitle: *mut *mut UpAvSubtitle);
}
unsafe extern "C" {
    pub fn up_av_subtitle_info(subtitle: *const UpAvSubtitle, info: *mut UpSubtitleInfo);
}
unsafe extern "C" {
    pub fn up_av_subtitle_rect(
        subtitle: *const UpAvSubtitle,
        index: ::std::os::raw::c_uint,
        view: *mut UpSubtitleRectView,
    ) -> ::std::os::raw::c_int;
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct UpWindow {
    _unused: [u8; 0],
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct UpAudioStream {
    _unused: [u8; 0],
}
pub const UpEventType_UP_EVENT_NONE: UpEventType = 0;
pub const UpEventType_UP_EVENT_QUIT: UpEventType = 1;
pub const UpEventType_UP_EVENT_WINDOW_CLOSE: UpEventType = 2;
pub const UpEventType_UP_EVENT_WINDOW_RESIZED: UpEventType = 3;
pub const UpEventType_UP_EVENT_WINDOW_EXPOSED: UpEventType = 4;
pub const UpEventType_UP_EVENT_WINDOW_FOCUS_GAINED: UpEventType = 5;
pub const UpEventType_UP_EVENT_WINDOW_FOCUS_LOST: UpEventType = 6;
pub const UpEventType_UP_EVENT_MOUSE_MOTION: UpEventType = 7;
pub const UpEventType_UP_EVENT_MOUSE_BUTTON_DOWN: UpEventType = 8;
pub const UpEventType_UP_EVENT_MOUSE_BUTTON_UP: UpEventType = 9;
pub const UpEventType_UP_EVENT_KEY_DOWN: UpEventType = 10;
pub const UpEventType_UP_EVENT_MOUSE_LEAVE: UpEventType = 11;
pub const UpEventType_UP_EVENT_TEXT_INPUT: UpEventType = 12;
pub const UpEventType_UP_EVENT_DROP_FILE: UpEventType = 13;
pub const UpEventType_UP_EVENT_DROP_TEXT: UpEventType = 14;
pub const UpEventType_UP_EVENT_MOUSE_WHEEL: UpEventType = 15;
pub const UpEventType_UP_EVENT_DROP_BEGIN: UpEventType = 16;
pub const UpEventType_UP_EVENT_DROP_COMPLETE: UpEventType = 17;
pub type UpEventType = ::std::os::raw::c_uint;
pub const UpKey_UP_KEY_OTHER: UpKey = 0;
pub const UpKey_UP_KEY_Q: UpKey = 1;
pub const UpKey_UP_KEY_J: UpKey = 2;
pub const UpKey_UP_KEY_LEFT: UpKey = 3;
pub const UpKey_UP_KEY_RIGHT: UpKey = 4;
pub const UpKey_UP_KEY_F: UpKey = 5;
pub const UpKey_UP_KEY_I: UpKey = 6;
pub const UpKey_UP_KEY_SPACE: UpKey = 7;
pub const UpKey_UP_KEY_S: UpKey = 8;
pub const UpKey_UP_KEY_A: UpKey = 9;
pub const UpKey_UP_KEY_C: UpKey = 10;
pub const UpKey_UP_KEY_D: UpKey = 11;
pub const UpKey_UP_KEY_Z: UpKey = 12;
pub const UpKey_UP_KEY_COMMA: UpKey = 13;
pub const UpKey_UP_KEY_PERIOD: UpKey = 14;
pub const UpKey_UP_KEY_M: UpKey = 15;
pub const UpKey_UP_KEY_L: UpKey = 16;
pub const UpKey_UP_KEY_P: UpKey = 17;
pub const UpKey_UP_KEY_UP: UpKey = 18;
pub const UpKey_UP_KEY_DOWN: UpKey = 19;
pub const UpKey_UP_KEY_RETURN: UpKey = 20;
pub const UpKey_UP_KEY_ESCAPE: UpKey = 21;
pub const UpKey_UP_KEY_BACKSPACE: UpKey = 22;
pub const UpKey_UP_KEY_Y: UpKey = 23;
pub const UpKey_UP_KEY_N: UpKey = 24;
pub const UpKey_UP_KEY_U: UpKey = 25;
pub const UpKey_UP_KEY_O: UpKey = 26;
pub const UpKey_UP_KEY_V: UpKey = 27;
pub type UpKey = ::std::os::raw::c_uint;
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct UpEvent {
    pub type_: UpEventType,
    pub key: UpKey,
    pub repeat: ::std::os::raw::c_int,
    pub x: f32,
    pub y: f32,
    pub button: u8,
    pub clicks: u8,
    pub modifiers: u16,
    pub text: [::std::os::raw::c_char; 32],
    pub drop_data: *const std::ffi::c_char,
}
unsafe extern "C" {
    pub fn up_platform_init() -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_platform_quit();
}
unsafe extern "C" {
    pub fn up_platform_error() -> *const ::std::os::raw::c_char;
    pub fn up_platform_audio_driver() -> *const ::std::os::raw::c_char;
}
unsafe extern "C" {
    pub fn up_platform_delay(milliseconds: u32);
}
unsafe extern "C" {
    pub fn up_platform_wait(milliseconds: i32);
    pub fn up_platform_stop_process_group(leader: u32) -> std::ffi::c_int;
    pub fn up_clipboard_text() -> *mut std::ffi::c_char;
    pub fn up_clipboard_free(text: *mut std::ffi::c_char);
    pub fn up_window_choose_file(
        window: *mut UpWindow,
        callback: unsafe extern "C" fn(*mut std::ffi::c_void, *const *const std::ffi::c_char, i32),
        data: *mut std::ffi::c_void,
        subtitles: i32,
    );
    pub fn up_window_set_title(window: *mut UpWindow, title: *const std::ffi::c_char);
    pub fn up_window_set_launcher(window: *mut UpWindow, active: i32);
    pub fn up_platform_poll_event(event: *mut UpEvent) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_platform_capture_mouse(captured: ::std::os::raw::c_int);
}
unsafe extern "C" {
    pub fn up_platform_show_cursor(visible: ::std::os::raw::c_int) -> ::std::os::raw::c_int;
    pub fn up_window_can_hide_cursor(window: *mut UpWindow) -> ::std::os::raw::c_int;
    pub fn up_window_corner_scale(window: *mut UpWindow) -> f32;
    pub fn up_window_corner_radius(window: *mut UpWindow) -> f32;
    #[cfg(target_os = "macos")]
    pub fn up_window_set_corner_radius(window: *mut UpWindow, radius: f32)
    -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_platform_start_text_input(window: *mut UpWindow, started: ::std::os::raw::c_int);
}
unsafe extern "C" {
    pub fn up_window_create(
        title: *const ::std::os::raw::c_char,
        width: ::std::os::raw::c_int,
        height: ::std::os::raw::c_int,
    ) -> *mut UpWindow;
}
unsafe extern "C" {
    pub fn up_window_destroy(window: *mut UpWindow);
}
unsafe extern "C" {
    pub fn up_window_size(
        window: *mut UpWindow,
        width: *mut ::std::os::raw::c_int,
        height: *mut ::std::os::raw::c_int,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_window_pixel_size(
        window: *mut UpWindow,
        width: *mut ::std::os::raw::c_int,
        height: *mut ::std::os::raw::c_int,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_window_set_minimum_size(
        window: *mut UpWindow,
        width: ::std::os::raw::c_int,
        height: ::std::os::raw::c_int,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_window_set_fullscreen(
        window: *mut UpWindow,
        fullscreen: ::std::os::raw::c_int,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_audio_stream_create(
        rate: ::std::os::raw::c_int,
        channels: ::std::os::raw::c_int,
    ) -> *mut UpAudioStream;
}
unsafe extern "C" {
    pub fn up_audio_stream_destroy(stream: *mut UpAudioStream);
}
unsafe extern "C" {
    pub fn up_audio_stream_put(
        stream: *mut UpAudioStream,
        data: *const ::std::os::raw::c_void,
        bytes: ::std::os::raw::c_int,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_audio_stream_queued(stream: *mut UpAudioStream) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_audio_stream_resume(stream: *mut UpAudioStream) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_audio_stream_pause(stream: *mut UpAudioStream) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_audio_stream_paused(stream: *mut UpAudioStream) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_audio_stream_set_gain(stream: *mut UpAudioStream, gain: f32)
    -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_audio_stream_clear(stream: *mut UpAudioStream) -> ::std::os::raw::c_int;
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct UpVideoRenderer {
    _unused: [u8; 0],
}
unsafe extern "C" {
    pub fn up_video_renderer_create(window: *mut ::std::os::raw::c_void) -> *mut UpVideoRenderer;
}
unsafe extern "C" {
    pub fn up_video_renderer_ready(renderer: *const UpVideoRenderer) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_video_renderer_device(renderer: *mut UpVideoRenderer) -> *mut ::std::os::raw::c_void;
}
unsafe extern "C" {
    pub fn up_video_renderer_display(
        renderer: *mut UpVideoRenderer,
        frame: *mut ::std::os::raw::c_void,
        previous: *mut ::std::os::raw::c_void,
        next: *mut ::std::os::raw::c_void,
        field: ::std::os::raw::c_int,
        width: ::std::os::raw::c_int,
        height: ::std::os::raw::c_int,
        overlay: *const UpOverlayFrame,
        crop: *const UpVideoCrop,
        fill: ::std::os::raw::c_int,
        subtitle_text: *const ::std::os::raw::c_char,
        subtitle_pixels: *const u8,
        subtitle_width: ::std::os::raw::c_int,
        subtitle_height: ::std::os::raw::c_int,
        subtitle_serial: u64,
        corner_radius: f32,
        corner_shader: *const ::std::os::raw::c_char,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_video_renderer_resize(
        renderer: *mut UpVideoRenderer,
        width: ::std::os::raw::c_int,
        height: ::std::os::raw::c_int,
    ) -> ::std::os::raw::c_int;
}
unsafe extern "C" {
    pub fn up_video_renderer_error(
        renderer: *const UpVideoRenderer,
    ) -> *const ::std::os::raw::c_char;
}
unsafe extern "C" {
    pub fn up_video_renderer_destroy(renderer: *mut UpVideoRenderer);
}
#[cfg(target_os = "macos")]
unsafe extern "C" {
    pub fn up_video_renderer_set_upscaling(renderer: *mut UpVideoRenderer, enabled: bool);
    pub fn up_video_renderer_upscaling_status(
        renderer: *const UpVideoRenderer,
    ) -> *const ::std::os::raw::c_char;
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct UpWaylandInput {
    _unused: [u8; 0],
}
unsafe extern "C" {
    pub fn up_wayland_input_create(window: *mut ::std::os::raw::c_void) -> *mut UpWaylandInput;
}
unsafe extern "C" {
    pub fn up_wayland_input_ready(input: *const UpWaylandInput) -> bool;
    pub fn up_wayland_input_set_region(
        input: *mut UpWaylandInput,
        rectangles: *const i32,
        count: usize,
        radius: f32,
    ) -> bool;
}
unsafe extern "C" {
    pub fn up_wayland_input_error(input: *const UpWaylandInput) -> *const ::std::os::raw::c_char;
}
unsafe extern "C" {
    pub fn up_wayland_input_destroy(input: *mut UpWaylandInput);
}
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct UpMpris {
    _unused: [u8; 0],
}
pub const UP_MPRIS_VALUE_BOOL: u32 = 1;
pub const UP_MPRIS_VALUE_INT64: u32 = 2;
pub const UP_MPRIS_VALUE_DOUBLE: u32 = 3;
pub const UP_MPRIS_VALUE_STRING: u32 = 4;
pub const UP_MPRIS_VALUE_EMPTY_STRINGS: u32 = 5;
pub const UP_MPRIS_VALUE_METADATA: u32 = 6;
#[repr(C)]
#[derive(Default)]
pub struct UpMprisValue {
    pub kind: u32,
    pub integer: i64,
    pub real: f64,
    pub text: *const ::std::ffi::c_char,
    pub track_id: *const ::std::ffi::c_char,
    pub title: *const ::std::ffi::c_char,
    pub artist: *const ::std::ffi::c_char,
    pub art_uri: *const ::std::ffi::c_char,
    pub uri: *const ::std::ffi::c_char,
    pub duration_us: i64,
}
#[repr(C)]
pub struct UpMprisCallbacks {
    pub data: *mut ::std::ffi::c_void,
    pub command: unsafe extern "C" fn(
        *mut ::std::ffi::c_void,
        bool,
        *const ::std::ffi::c_char,
        *const ::std::ffi::c_char,
        i64,
    ),
    pub property: unsafe extern "C" fn(
        *mut ::std::ffi::c_void,
        bool,
        *const ::std::ffi::c_char,
        *mut UpMprisValue,
    ) -> bool,
}
unsafe extern "C" {
    pub fn up_mpris_create(
        bus_name: *const ::std::ffi::c_char,
        xml: *const ::std::ffi::c_char,
        callbacks: *const UpMprisCallbacks,
    ) -> *mut UpMpris;
    pub fn up_mpris_active(mpris: *const UpMpris) -> i32;
    pub fn up_mpris_error(mpris: *const UpMpris) -> *const ::std::ffi::c_char;
    pub fn up_mpris_dispatch(mpris: *mut UpMpris);
    pub fn up_mpris_status_changed(mpris: *mut UpMpris, status: *const ::std::ffi::c_char);
    pub fn up_mpris_options_changed(mpris: *mut UpMpris, volume: f64, looping: bool);
    pub fn up_mpris_navigation_changed(mpris: *mut UpMpris, previous: bool, next: bool);
    pub fn up_mpris_seeked(mpris: *mut UpMpris, position_us: i64);
    pub fn up_mpris_destroy(mpris: *mut UpMpris);

}

#[repr(C)]
#[derive(Default)]
pub struct UpTextMask {
    pub pixels: *const u8,
    pub surface: *mut ::std::ffi::c_void,
    pub width: i32,
    pub height: i32,
    pub stride: i32,
}
unsafe extern "C" {
    pub fn up_text_normalize(
        text: *const ::std::ffi::c_char,
        length: usize,
    ) -> *mut ::std::ffi::c_char;
    pub fn up_text_free(text: *mut ::std::ffi::c_char);
    pub fn up_text_decompose(character: u32, result: *mut u32, capacity: usize) -> usize;
    pub fn up_text_mask_create(
        text: *const ::std::ffi::c_char,
        length: usize,
        mask: *mut UpTextMask,
    ) -> bool;
    pub fn up_text_mask_free(mask: *mut UpTextMask);
}
#[repr(C)]
pub struct UpOverlayImage {
    pub pixels: *const u8,
    pub width: i32,
    pub height: i32,
    pub serial: u64,
}
#[repr(C)]
#[derive(Debug)]
pub struct UpOverlayPart {
    pub texture: u32,
    pub src: [f32; 4],
    pub dst: [f32; 4],
    pub color: [f32; 4],
}
#[repr(C)]
pub struct UpOverlayFrame {
    pub text: UpOverlayImage,
    pub title: UpOverlayImage,
    pub parts: *const UpOverlayPart,
    pub count: usize,
}

#[repr(C)]
#[derive(Default)]
pub struct UpLumaView {
    pub frame: *mut UpAvFrame,
    pub data: *const u8,
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub step: i32,
    pub depth: i32,
    pub shift: i32,
    pub big_endian: i32,
    pub full_range: i32,
}
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpVideoCrop {
    pub width: i32,
    pub height: i32,
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
#[cfg(target_os = "linux")]
unsafe extern "C" {
    pub fn up_vulkan_crop_edges(
        frame: *const UpAvFrame,
        edges: *mut u8,
        size: usize,
        full_range: *mut i32,
    ) -> i32;
    pub fn up_vulkan_crop_grid(
        frame: *const UpAvFrame,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        grid: *mut u8,
    ) -> i32;
    pub fn up_vulkan_field_samples(frame: *const UpAvFrame, pixels: *mut u8) -> i32;
}
unsafe extern "C" {
    pub fn up_av_frame_field(frame: *const UpAvFrame) -> i32;
    pub fn up_av_frame_dimensions(frame: *const UpAvFrame, width: *mut i32, height: *mut i32);
    pub fn up_av_frame_clone(frame: *const UpAvFrame) -> *mut UpAvFrame;
    pub fn up_av_frame_black() -> *mut UpAvFrame;
    pub fn up_av_decoder_placeholder(decoder: *const UpAvDecoder) -> *mut UpAvFrame;
    pub fn up_av_frame_luma(frame: *const UpAvFrame, view: *mut UpLumaView) -> i32;
    pub fn up_av_frame_luma_free(view: *mut UpLumaView);
}

unsafe extern "C" {
    pub fn up_av_sha256(data: *const u8, length: usize, digest: *mut u8) -> ::std::os::raw::c_int;
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    pub fn up_video_renderer_native_end(renderer: *mut UpVideoRenderer);
    pub fn up_video_renderer_native_begin(
        renderer: *mut UpVideoRenderer,
        path: *const std::ffi::c_char,
    ) -> *mut std::ffi::c_void;
    pub fn up_native_playback_pause(playback: *mut std::ffi::c_void, paused: i32);
    pub fn up_native_playback_volume(playback: *mut std::ffi::c_void, gain: f32);
    pub fn up_native_playback_seek(playback: *mut std::ffi::c_void, seconds: f64);
    pub fn up_native_playback_time(playback: *mut std::ffi::c_void) -> f64;
    pub fn up_native_playback_status(playback: *mut std::ffi::c_void) -> i32;
    pub fn up_native_playback_error(playback: *mut std::ffi::c_void) -> *const std::ffi::c_char;
}
