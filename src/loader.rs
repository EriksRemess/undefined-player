//! Prepare a replacement without tearing down the current playback session.
use crate::{
    Result, audio::AudioControl, config::Config, media::Media, metadata::TrackLabel,
    source::MediaSource, youtube,
};
use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

pub(crate) struct Opened {
    pub(crate) source: MediaSource,
    pub(crate) media: Media,
    pub(crate) config: Config,
}

#[derive(Clone, Copy)]
struct Device(Option<*mut c_void>);

// SAFETY: this is the shared FFmpeg device, never an SDL window or renderer.
// Decoder creation takes its own AVBufferRef and device queues are synchronized.
// Loader's owner must keep the original device live until after join.
unsafe impl Send for Device {}

impl Device {
    fn open(
        self,
        source: MediaSource,
        audio: Option<(usize, TrackLabel)>,
        perf: bool,
        running: Arc<AtomicBool>,
    ) -> Result<Opened> {
        if let Some(path) = source.local_path()
            && !path.is_file()
        {
            return Err("select a regular video file".into());
        }
        let source = youtube::resolve(source, &running)?;
        let config = Config::load();
        let result = (|| {
            if !running.load(Ordering::Acquire) {
                return Err("opening cancelled".into());
            }
            let mut media = unsafe {
                Media::open_with_controls(&source, self.0, perf, running, AudioControl::default())?
            };
            unsafe { media.prefer_initial_audio(&config.preferred_audio_language, audio.as_ref()) };
            // AVPlayer must attach its layer on the main thread before decoding.
            #[cfg(target_os = "macos")]
            if media.prefers_native(&source) {
                return Ok(media);
            }
            buffer(media, &source, &config, perf)
        })();
        let media = result.map_err(|error| {
            if matches!(source, MediaSource::YouTube { .. }) {
                youtube::playback_error(&error)
            } else {
                error
            }
        })?;
        Ok(Opened {
            source,
            media,
            config,
        })
    }
}

pub(crate) fn buffer(
    mut media: Media,
    source: &MediaSource,
    config: &Config,
    perf: bool,
) -> Result<Media> {
    if let Err(error) = unsafe { media.fill_initial_queues() } {
        let running = media.interrupt_token();
        if !media.video.uses_hardware || !running.load(Ordering::Acquire) {
            return Err(error);
        }
        eprintln!("warning: hardware decoding failed ({error}); restarting with software decoding");
        let index = media.selected_audio_track;
        let audio = media
            .audio_tracks
            .get(index)
            .map(|track| (index, track.label.clone()));
        drop(media);
        media = unsafe {
            Media::open_with_controls(source, None, perf, running, AudioControl::default())?
        };
        unsafe { media.prefer_initial_audio(&config.preferred_audio_language, audio.as_ref()) };
        unsafe { media.fill_initial_queues()? };
    }
    if media.video_queue.is_empty() && media.eof {
        return Err("the video decoder produced no frames".into());
    }
    Ok(media)
}

struct Job {
    running: Arc<AtomicBool>,
    thread: JoinHandle<Result<Opened>>,
}

struct Request {
    source: MediaSource,
    audio: Option<(usize, TrackLabel)>,
}

pub(crate) struct Loader {
    device: Device,
    perf: bool,
    job: Option<Job>,
    pending: Option<Request>,
}

impl Loader {
    /// # Safety
    /// SDL and the synchronized FFmpeg device must outlive the loader, every
    /// returned session, and all frames from those sessions.
    pub(crate) unsafe fn new(device: Option<*mut c_void>, perf: bool) -> Self {
        Self {
            device: Device(device),
            perf,
            job: None,
            pending: None,
        }
    }

    pub(crate) fn busy(&self) -> bool {
        self.pending.is_some()
            || self
                .job
                .as_ref()
                .is_some_and(|job| job.running.load(Ordering::Acquire))
    }

    pub(crate) fn request(&mut self, source: MediaSource) {
        self.request_with_audio(source, None);
    }

    pub(crate) fn request_with_audio(
        &mut self,
        source: MediaSource,
        audio: Option<(usize, TrackLabel)>,
    ) {
        self.cancel();
        self.pending = Some(Request { source, audio });
    }

    pub(crate) fn cancel(&mut self) {
        self.pending = None;
        if let Some(job) = &self.job {
            job.running.store(false, Ordering::Release);
        }
    }

    // One in-flight open and one replaceable request. A cancelled job can
    // finish asynchronously, but may never publish a session or an error.
    pub(crate) fn poll(&mut self) -> Option<Result<Opened>> {
        if self
            .job
            .as_ref()
            .is_some_and(|job| !job.thread.is_finished())
        {
            return None;
        }
        if let Some(job) = self.job.take() {
            let result = job.thread.join();
            if job.running.load(Ordering::Acquire) {
                return Some(result.unwrap_or_else(|_| Err("media opening worker failed".into())));
            }
        }
        let Request { source, audio } = self.pending.take()?;
        let running = Arc::new(AtomicBool::new(true));
        let interrupt = Arc::clone(&running);
        let device = self.device;
        let perf = self.perf;
        match thread::Builder::new()
            .name("open media".into())
            .spawn(move || device.open(source, audio, perf, interrupt))
        {
            Ok(thread) => {
                self.job = Some(Job { running, thread });
                None
            }
            Err(error) => Some(Err(format!("could not start media worker: {error}"))),
        }
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.cancel();
        if let Some(job) = self.job.take() {
            let _ = job.thread.join();
        }
    }
}
