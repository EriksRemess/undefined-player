use crate::Result;
use crate::decoder::VideoFrame;
use crate::media::{Media, SeekError};
use crate::source::MediaSource;
use crate::subtitles::{SubtitleCue, SubtitleTrack};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub(crate) struct DecodeWorker {
    media: Arc<Mutex<Media>>,
    running: Arc<AtomicBool>,
    fill_nanoseconds: Arc<AtomicU64>,
    outstanding_frames: Arc<AtomicUsize>,
    output: mpsc::Receiver<Output>,
    native_output: Option<mpsc::Sender<Output>>,
    seeks: mpsc::Sender<Seek>,
    pub(crate) audio_control: crate::audio::AudioControl,
    errors: mpsc::Receiver<String>,
    thread: Option<JoinHandle<()>>,
}

pub(crate) type SeekResult = std::result::Result<f64, SeekError>;

struct Seek {
    target: f64,
    audio_track: Option<usize>,
}

enum Output {
    Frame(QueuedVideoFrame),
    Seeked(SeekResult),
}

pub(crate) struct QueuedVideoFrame {
    pub(crate) frame: VideoFrame,
    outstanding_frames: Arc<AtomicUsize>,
}

impl Drop for QueuedVideoFrame {
    fn drop(&mut self) {
        self.outstanding_frames.fetch_sub(1, Ordering::Release);
    }
}

impl DecodeWorker {
    pub(crate) fn pending_frames(&self) -> usize {
        self.outstanding_frames.load(Ordering::Acquire)
    }

    pub(crate) fn start(media: Media, source: MediaSource, measure_performance: bool) -> Self {
        let running = media.interrupt_token();
        let audio_control = media.audio_control();
        let fallback_control = audio_control.clone();
        let (sender, output) = mpsc::channel();
        let native_output = media.is_native().then(|| sender.clone());
        let (seeks, requests) = mpsc::channel::<Seek>();
        let media = Arc::new(Mutex::new(media));
        let fill_nanoseconds = Arc::new(AtomicU64::new(0));
        let outstanding_frames = Arc::new(AtomicUsize::new(0));
        let (error_sender, errors) = mpsc::channel();
        let thread_media = Arc::clone(&media);
        let thread_running = Arc::clone(&running);
        let thread_fill_nanoseconds = Arc::clone(&fill_nanoseconds);
        let thread_outstanding_frames = Arc::clone(&outstanding_frames);
        let thread = thread::spawn(move || {
            while thread_running.load(Ordering::Acquire) {
                let started = Instant::now();
                let result = match thread_media.lock() {
                    Ok(mut media) => {
                        if let Ok(request) = requests.try_recv() {
                            let result = match request.audio_track {
                                Some(index) => unsafe {
                                    media.select_audio_track(index, request.target)
                                },
                                None => unsafe { media.seek(request.target) },
                            };
                            let fatal = matches!(result, Err(SeekError::Playback(_)));
                            if sender.send(Output::Seeked(result)).is_err() || fatal {
                                return;
                            }
                            continue;
                        }
                        let capacity = media.video_queue_capacity();
                        let available = capacity
                            .saturating_sub(thread_outstanding_frames.load(Ordering::Acquire));
                        let mut result = unsafe { media.fill_queues_step(available) };
                        if let Err(error) = &result
                            && media.video.uses_hardware
                            && media.first_video_pts.is_none()
                        {
                            // Audio can fill the startup buffer before video is
                            // decoded. Preserve initial hardware fallback here too.
                            eprintln!(
                                "warning: hardware decoding failed ({error}); restarting with software decoding"
                            );
                            // Unplayed samples can belong to a later segment.
                            // Preserve a seek until audio has actually advanced.
                            let audio_clock = unsafe { media.audio_clock() };
                            let first_audio =
                                media.audio.as_ref().and_then(|audio| audio.first_pts);
                            let target = match (media.video_seek_target, audio_clock) {
                                (Some(target), time) if time == first_audio => target,
                                (_, time) => time.unwrap_or(0.0),
                            };
                            let selected_audio_track = media.selected_audio_track;
                            result = unsafe {
                                Media::open_with_controls(
                                    &source,
                                    None,
                                    measure_performance,
                                    Arc::clone(&thread_running),
                                    fallback_control.clone(),
                                )
                            }
                            .and_then(|mut replacement| {
                                replacement.selected_audio_track = selected_audio_track;
                                replacement.next_video_pts = target;
                                replacement.video_seek_target = Some(target);
                                replacement.audio_seek_target = Some(target);
                                replacement.subtitle_seek_target = Some(target);
                                *media = replacement;
                                unsafe { media.fill_queues_step(available) }
                            });
                        }
                        while result.is_ok()
                            && thread_outstanding_frames.load(Ordering::Acquire) < capacity
                        {
                            let Some(frame) = media.video_queue.pop_front() else {
                                break;
                            };
                            thread_outstanding_frames.fetch_add(1, Ordering::Release);
                            if sender
                                .send(Output::Frame(QueuedVideoFrame {
                                    frame,
                                    outstanding_frames: Arc::clone(&thread_outstanding_frames),
                                }))
                                .is_err()
                            {
                                return;
                            }
                        }
                        result
                    }
                    Err(_) => Err("decoder state lock was poisoned".into()),
                };
                if measure_performance {
                    let elapsed = started.elapsed().as_nanos().min(u64::MAX as u128) as u64;
                    thread_fill_nanoseconds.fetch_add(elapsed, Ordering::Relaxed);
                }
                if let Err(error) = result {
                    let _ = error_sender.send(error);
                    break;
                }
                thread::sleep(Duration::from_millis(1));
            }
        });
        Self {
            media,
            running,
            fill_nanoseconds,
            outstanding_frames,
            output,
            native_output,
            seeks,
            audio_control,
            errors,
            thread: Some(thread),
        }
    }

    pub(crate) fn lock(&self) -> Result<MutexGuard<'_, Media>> {
        self.media
            .lock()
            .map_err(|_| "decoder state lock was poisoned".into())
    }

    pub(crate) fn try_lock(&self) -> Result<Option<MutexGuard<'_, Media>>> {
        match self.media.try_lock() {
            Ok(media) => Ok(Some(media)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Poisoned(_)) => Err("decoder state lock was poisoned".into()),
        }
    }

    pub(crate) fn check_error(&self) -> Result<()> {
        match self.errors.try_recv() {
            Ok(error) => Err(error),
            Err(mpsc::TryRecvError::Empty | mpsc::TryRecvError::Disconnected) => Ok(()),
        }
    }

    pub(crate) fn pause(&self, time: f64) -> Result<()> {
        if self.native_output.is_some() {
            unsafe { self.lock()?.sync_audio(time, true) }
        } else {
            self.audio_control.pause()
        }
    }

    pub(crate) fn request_seek(&self, target: f64, audio_track: Option<usize>) -> Result<()> {
        if let Some(output) = &self.native_output {
            // AVPlayer calls belong on the main thread. Publish the outcome
            // before unlocking so its new geometry follows the same ordering.
            let mut media = self.lock()?;
            let result = unsafe { media.seek(target) };
            output
                .send(Output::Seeked(result))
                .map_err(|_| "decoder stopped".to_owned())
        } else {
            self.audio_control.pause()?;
            self.seeks
                .send(Seek {
                    target,
                    audio_track,
                })
                .map_err(|_| "decoder stopped".to_owned())
        }
    }

    pub(crate) fn receive_frames(
        &self,
        queue: &mut VecDeque<QueuedVideoFrame>,
    ) -> Option<SeekResult> {
        // The outstanding-frame budget bounds the queue. Read the marker even
        // at capacity, and leave all frames following it for the next poll.
        while let Ok(message) = self.output.try_recv() {
            match message {
                Output::Frame(frame) => queue.push_back(frame),
                Output::Seeked(result) => {
                    if result.is_ok() {
                        queue.clear();
                    }
                    return Some(result);
                }
            }
        }
        None
    }

    pub(crate) fn seek_anchor(
        &self,
        current: Option<&QueuedVideoFrame>,
        previous: Option<&QueuedVideoFrame>,
        queue: &VecDeque<QueuedVideoFrame>,
        target: f64,
    ) -> Result<Option<f64>> {
        let Some(media) = self.try_lock()? else {
            return Ok(None);
        };
        let video_pts = current
            .or_else(|| queue.front())
            .map(|frame| frame.frame.pts);
        // A retained pre-seek picture occupies a slot but cannot arrive
        // through the channel. Waiting for it can deadlock delayed video.
        let retained = video_pts.is_none() && previous.is_some();
        let pending = self.pending_frames() - usize::from(retained);
        Ok(unsafe { media.finish_seek(video_pts, pending, target) })
    }

    pub(crate) fn receive_subtitles(&self, queue: &mut VecDeque<SubtitleCue>) -> Result<()> {
        if let Some(mut media) = self.try_lock()? {
            queue.append(&mut media.subtitle_queue);
        }
        Ok(())
    }

    pub(crate) fn clear_subtitles(
        &self,
        incoming: &mut VecDeque<SubtitleCue>,
        tracks: &mut [SubtitleTrack],
    ) {
        incoming.clear();
        tracks.fill_with(SubtitleTrack::default);
    }

    pub(crate) fn take_fill_time(&self) -> Duration {
        Duration::from_nanos(self.fill_nanoseconds.swap(0, Ordering::Relaxed))
    }
}

impl Drop for DecodeWorker {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        while self.output.try_recv().is_ok() {}
        debug_assert_eq!(self.outstanding_frames.load(Ordering::Acquire), 0);
    }
}
