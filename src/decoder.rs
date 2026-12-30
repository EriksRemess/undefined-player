use crate::{Result, ffi};
use std::ffi::{CStr, c_void};
use std::ptr;

pub(crate) fn ffmpeg_error(code: i32) -> String {
    let mut buffer = [0_i8; 128];
    // SAFETY: the writable buffer and its capacity belong to this call.
    if unsafe { ffi::up_av_error_string(code, buffer.as_mut_ptr(), buffer.len()) } < 0 {
        return format!("FFmpeg error {code}");
    }
    // SAFETY: a successful up_av_error_string call writes a terminated string.
    unsafe { CStr::from_ptr(buffer.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

pub(crate) fn ffmpeg_error_is_again(code: i32) -> bool {
    // SAFETY: this native predicate accepts any integer and retains no state.
    unsafe { ffi::up_av_error_is_again(code) != 0 }
}

pub(crate) fn ffmpeg_error_is_eof(code: i32) -> bool {
    // SAFETY: this native predicate accepts any integer and retains no state.
    unsafe { ffi::up_av_error_is_eof(code) != 0 }
}

/// # Safety
/// A non-null pointer must reference a readable, NUL-terminated string that
/// remains unchanged for the call.
pub(crate) unsafe fn ffmpeg_name(pointer: *const std::ffi::c_char) -> Option<String> {
    (!pointer.is_null()).then(|| {
        unsafe { CStr::from_ptr(pointer) }
            .to_string_lossy()
            .to_uppercase()
    })
}

/// # Safety
/// `format` must be a live format context, with no concurrent mutation or close.
pub(crate) unsafe fn stream_metadata(
    format: *const ffi::UpAvFormat,
    stream_index: u32,
    key: &'static CStr,
) -> Option<String> {
    let pointer = unsafe { ffi::up_av_stream_metadata(format, stream_index, key.as_ptr()) };
    if pointer.is_null() {
        return None;
    }
    let value = crate::metadata::single_line_metadata(
        &unsafe { CStr::from_ptr(pointer) }.to_string_lossy(),
    );
    (!value.is_empty()).then_some(value)
}

pub(crate) struct Decoder {
    context: *mut ffi::UpAvDecoder,
    pub(crate) stream_index: i32,
    pub(crate) time_base: f64,
    pub(crate) frame_duration: f64,
    pub(crate) uses_hardware: bool,
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { ffi::up_av_decoder_free(&mut self.context) };
    }
}

impl Decoder {
    pub(crate) fn as_ptr(&self) -> *mut ffi::UpAvDecoder {
        self.context
    }

    /// # Safety
    /// `format` must be live and exclusively accessed for this call. The optional
    /// hardware device must be valid and its renderer must outlive this decoder
    /// and all frames produced by it.
    pub(crate) unsafe fn open(
        format: *mut ffi::UpAvFormat,
        stream_index: i32,
        hardware_device: Option<*mut c_void>,
    ) -> Result<Self> {
        let context = unsafe {
            ffi::up_av_decoder_open(
                format,
                stream_index,
                hardware_device.unwrap_or(ptr::null_mut()),
                i32::from(hardware_device.is_some()),
            )
        };
        if context.is_null() {
            return Err(unsafe { CStr::from_ptr(ffi::up_av_decoder_error()) }
                .to_string_lossy()
                .into_owned());
        }
        Ok(Self {
            context,
            stream_index: unsafe { ffi::up_av_decoder_stream_index(context) },
            time_base: unsafe { ffi::up_av_decoder_time_base(context) },
            frame_duration: unsafe { ffi::up_av_decoder_frame_duration(context) },
            uses_hardware: unsafe { ffi::up_av_decoder_uses_hardware(context) } != 0,
        })
    }
}

pub(crate) struct VideoFrame {
    frame: *mut ffi::UpAvFrame,
    pub(crate) pts: f64,
    pub(crate) duration: f64,
    pub(crate) detected_field: Option<i32>,
}

impl VideoFrame {
    pub(crate) fn black() -> Result<Self> {
        let frame = unsafe { ffi::up_av_frame_black() };
        if frame.is_null() {
            return Err("could not allocate the prompt background".into());
        }
        Ok(unsafe { Self::from_raw(frame, 0.0, 0.0) })
    }

    pub(crate) fn dimensions(&self) -> (i32, i32) {
        let (mut width, mut height) = (0, 0);
        unsafe { ffi::up_av_frame_dimensions(self.frame, &mut width, &mut height) };
        (width, height)
    }

    pub(crate) fn clone_reference(&self) -> Option<Self> {
        let frame = unsafe { ffi::up_av_frame_clone(self.frame) };
        (!frame.is_null()).then(|| {
            let mut copy = unsafe { Self::from_raw(frame, self.pts, self.duration) };
            copy.detected_field = self.detected_field;
            copy
        })
    }

    /// Takes ownership of a non-null FFmpeg frame reference.
    ///
    /// # Safety
    /// `frame` must be a live reference allocated by the native frame adapter.
    /// Ownership of that reference is transferred here: callers must neither
    /// free it nor mutate it through aliases. Backing buffers may be refcounted.
    /// The renderer must outlive Vulkan frames and their clones because they
    /// borrow its synchronized luma sampler.
    pub(crate) unsafe fn from_raw(frame: *mut ffi::UpAvFrame, pts: f64, duration: f64) -> Self {
        Self {
            frame,
            pts,
            duration,
            detected_field: None,
        }
    }

    pub(crate) fn as_ptr(&self) -> *mut ffi::UpAvFrame {
        self.frame
    }
}

// SAFETY: the worker transfers exclusive ownership of each reference-counted AVFrame
// to the presentation thread; the pointer is never accessed concurrently.
unsafe impl Send for VideoFrame {}

impl Drop for VideoFrame {
    fn drop(&mut self) {
        unsafe { ffi::up_av_frame_free(&mut self.frame) };
    }
}
