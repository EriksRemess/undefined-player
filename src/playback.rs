use crate::clock::WallClock;
use crate::decoder::VideoFrame;
use crate::loader::Opened;
#[cfg(test)]
use crate::media::Media;
use crate::media::SeekError;
use crate::metadata::{VideoInfo, source_display_title, source_title};
use crate::mpris::{Mpris, MprisCommand, PlaybackStatus, seconds_to_microseconds};
use crate::palette::{Palette, PaletteCommand, PaletteSeek, Tracks};
use crate::presentation::timeline_text;
use crate::presentation::{
    ChapterHeading, PositionNotice, PresentationStats, TopBar, next_track, track_status_text,
};
use crate::renderer::{RendererOverlays, TextOverlay, VideoFrames};
use crate::subtitles::SubtitleTrack;
use crate::window::{Action, IdleCursor, Window, action_for_key};
use crate::worker::{DecodeWorker, SeekResult};
use crate::{Result, ffi};
use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::ptr;
use std::time::{Duration, Instant};

pub(crate) const VIDEO_PRESENTATION_LEAD: f64 = 0.012;
pub(crate) const SEEK_SECONDS: f64 = 10.0;

fn accepts_key_event(key: u32, repeat: bool, palette_open: bool) -> bool {
    !repeat
        || matches!(key, ffi::UpKey_UP_KEY_UP | ffi::UpKey_UP_KEY_DOWN)
        || (palette_open && key == ffi::UpKey_UP_KEY_BACKSPACE)
}

pub(crate) fn startup_background(video_available: bool) -> Result<Option<VideoFrame>> {
    (!video_available).then(VideoFrame::black).transpose()
}

fn toggle_fullscreen(window: &Window, fullscreen: &mut bool) -> Result<()> {
    let requested = !*fullscreen;
    window.set_fullscreen(requested)?;
    *fullscreen = requested;
    Ok(())
}

/// # Safety
/// The session must satisfy [`crate::media::Media`]'s native resource invariants, including
/// keeping SDL and its shared hardware device alive.
pub(crate) unsafe fn set_playback_paused(
    decoder: &DecodeWorker,
    clock: &mut WallClock,
    paused: &mut bool,
    requested: bool,
) -> Result<()> {
    if *paused == requested {
        return Ok(());
    }
    if requested {
        decoder.pause(clock.now())?;
    }
    // Resumption is scheduled by the event loop after any pending seek.
    clock.set_paused(requested);
    *paused = requested;
    Ok(())
}

fn seek_position(position: f64, duration: Option<f64>) -> f64 {
    // FFmpeg reports duration in microseconds. Stay inside the final frame at EOF.
    let maximum = duration.map_or(f64::MAX, |end| (end - 0.000_001).max(0.0));
    position.clamp(0.0, maximum)
}

pub(crate) fn queue_relative_seek(
    pending: &mut Option<f64>,
    current: f64,
    offset: f64,
    duration: Option<f64>,
) {
    *pending = Some(seek_position(pending.unwrap_or(current) + offset, duration));
}

pub(crate) fn handle_playback_end(
    looping: bool,
    scrub_preview: Option<f64>,
    pending_position: &mut Option<f64>,
    resume: &mut crate::resume::Session,
) -> bool {
    if scrub_preview.is_some() {
        return false;
    }
    resume.complete();
    if looping {
        *pending_position = Some(0.0);
        false
    } else {
        true
    }
}

#[derive(Clone, Copy)]
struct AudioChange {
    index: usize,
    preference_saved: bool,
}

#[derive(Clone, Copy)]
struct Seek {
    target: f64,
    audio: Option<AudioChange>,
}

#[derive(Default)]
struct SeekQueue {
    active: Option<Seek>,
    position: Option<f64>,
    audio: Option<AudioChange>,
}

impl SeekQueue {
    fn requested_position(&self, playback_start: f64) -> Option<f64> {
        self.position
            .or_else(|| self.active.map(|seek| seek.target - playback_start))
    }

    fn audio_index(&self, current: usize) -> usize {
        self.audio
            .or_else(|| self.active.and_then(|seek| seek.audio))
            .map_or(current, |change| change.index)
    }

    fn start(
        &mut self,
        current: f64,
        start: f64,
        duration: Option<f64>,
        audio_index: usize,
    ) -> Option<Seek> {
        if self.active.is_some() {
            return None;
        }
        let audio = self
            .audio
            .take()
            .filter(|change| change.index != audio_index);
        if audio.is_none() && self.position.is_none() {
            return None;
        }
        let target = self.position.take().map_or(current, |position| {
            start + seek_position(position, duration)
        });
        self.active = Some(Seek { target, audio });
        self.active
    }
}

fn accept_seek(
    result: SeekResult,
    audio: Option<AudioChange>,
    clock: &mut WallClock,
    notice: &mut PositionNotice,
    playback_start: f64,
    duration: Option<f64>,
) -> Result<Option<f64>> {
    let target = match result {
        Ok(target) => target,
        Err(SeekError::Unavailable(error)) => {
            eprintln!("warning: {error}");
            let message = match audio {
                Some(change) if change.preference_saved => {
                    c"PREFERENCE SAVED; AUDIO SWITCH UNAVAILABLE"
                }
                Some(_) => c"AUDIO SWITCH UNAVAILABLE",
                None => c"SEEK UNAVAILABLE",
            };
            notice.show_text(message.to_owned());
            return Ok(None);
        }
        Err(SeekError::Playback(error)) => return Err(error),
    };
    clock.seek(target);
    let position = target - playback_start;
    notice.show(position, duration);
    Ok(Some(position))
}

#[cfg(test)]
pub(crate) unsafe fn seek_to(
    media: &mut Media,
    clock: &mut WallClock,
    notice: &mut PositionNotice,
    position: f64,
    playback_start: f64,
    duration: Option<f64>,
) -> Result<Option<f64>> {
    let target = playback_start + seek_position(position, duration);
    let result = unsafe { media.seek(target) };
    accept_seek(result, None, clock, notice, playback_start, duration)
}

/// # Safety
/// Run on the SDL main thread. The opened media must use this app's device.
pub(crate) unsafe fn run(app: &mut crate::app::App<'_>, opened: Opened) -> Result<Option<Opened>> {
    let Opened {
        source,
        mut media,
        mut config,
    } = opened;
    let window = app.window;
    let renderer = &mut app.renderer;
    let opening = &mut app.opening;
    let perf_log = app.perf;
    let metadata_title = CString::new(source_title(&source))
        .map_err(|_| "media title contains a NUL byte".to_string())?;
    let title = CString::new(source_display_title(&source))
        .map_err(|_| "media title contains a NUL byte".to_string())?;
    renderer.begin_session(config.corner_radius);
    unsafe { ffi::up_window_set_title(window.as_ptr(), title.as_ptr()) };
    #[cfg(target_os = "macos")]
    if media.prefers_native(&source) {
        unsafe { media.try_native_playback(&source, renderer)? };
        if !media.is_native() {
            media = crate::loader::buffer(media, &source, &config, perf_log)?;
        }
    }
    let native_playback = media.is_native();
    media.audio_control().set_volume(app.volume)?;
    media.native_volume(app.volume);
    let mut video_info_pending = media.video_queue.is_empty();
    let mut video_info = unsafe {
        VideoInfo::inspect(
            &media,
            media
                .video_queue
                .front()
                .map_or(ptr::null_mut(), |frame| frame.as_ptr()),
        )
    };
    let mut tracks = Tracks {
        audio: media
            .audio_tracks
            .iter()
            .map(|track| track.label.clone())
            .collect(),
        subtitles: media
            .subtitle_tracks
            .iter()
            .map(|track| track.label.clone())
            .collect(),
        audio_index: media.selected_audio_track,
        ..Default::default()
    };
    let audio_track_count = tracks.audio.len();
    if audio_track_count > 0 {
        eprintln!(
            "audio: track {} selected via {}",
            tracks.audio_index + 1,
            if native_playback {
                "AVFoundation".into()
            } else {
                unsafe { CStr::from_ptr(ffi::up_platform_audio_driver()) }.to_string_lossy()
            }
        );
    }
    let mut video_details = video_info.overlay_text(
        tracks
            .audio
            .get(tracks.audio_index)
            .map(|label| (tracks.audio_index, audio_track_count, label)),
    );
    let media_duration = media.duration();
    let mut stream = crate::stream::Stream::new(&source);
    let resumable = crate::stream::resumable(&source, media_duration);
    let recovery = app.recovery.take();
    let retry_position = recovery
        .as_ref()
        .and_then(|state| state.position)
        .filter(|position| resumable && *position > 0.0);
    let mut resume_session =
        crate::resume::Session::open(&source, media_duration).unwrap_or_else(|error| {
            eprintln!("warning: resume is unavailable: {error}");
            crate::resume::Session::disabled()
        });
    let mut resume_prompt = if recovery.is_some() {
        resume_session.choose(true);
        None
    } else {
        resume_session.saved.map(crate::resume::Prompt::new)
    };
    let mut paused = resume_prompt.is_some() || recovery.as_ref().is_some_and(|state| state.paused);
    let mut looping = recovery.as_ref().is_some_and(|state| state.looping);
    let initial_prompt = resume_prompt.as_ref().map(crate::resume::Prompt::text);
    // Clear the previous source even if the new one begins with audio only.
    let mut background = startup_background(!media.video_queue.is_empty())?;
    renderer.update_window_shape(app.shape.as_ref())?;
    let (mut width, mut height) = window.pixel_size()?;
    renderer.resize(width, height)?;
    if retry_position.is_none()
        && let Some(first_frame) = media.video_queue.front().or(background.as_ref())
    {
        renderer.display(
            VideoFrames {
                current: first_frame,
                previous: None,
                next: media.video_queue.get(1),
            },
            width,
            height,
            1.0,
            &title,
            RendererOverlays {
                palette: initial_prompt.as_deref(),
                ..Default::default()
            },
        )?;
    }

    let clock_origin = match (media.first_video_pts, unsafe { media.audio_clock() }) {
        (Some(video), Some(audio)) => video.min(audio),
        (video, audio) => audio.or(video).unwrap_or(0.0),
    };
    unsafe { media.sync_audio(clock_origin, paused || recovery.is_some())? };
    let playback_start = clock_origin;
    let mut chapters =
        unsafe { crate::chapters::Chapters::inspect(media.format, playback_start, media_duration) };
    let chapter_markers = chapters.markers(media_duration);
    let mut media_metadata = unsafe { crate::metadata::MediaMetadata::inspect(media.format) };
    media_metadata.apply_source(&source);
    let artwork = unsafe { crate::artwork::Artwork::extract(media.format) };
    let mpris_title = media_metadata
        .title()
        .map(|title| CString::new(title).expect("title has no NUL bytes"));
    let mpris = Mpris::create(
        mpris_title.as_deref().unwrap_or(&metadata_title),
        media_metadata.artist(),
        &source,
        media_duration.map_or(0, seconds_to_microseconds),
        artwork.as_ref().map(|artwork| artwork.path.as_path()),
    );
    if let Some(mpris) = &mpris {
        mpris.options(app.volume.percent(), looping);
        mpris.navigation(
            chapters.target(0.0, false).is_some(),
            chapters.target(0.0, true).is_some(),
        );
    }
    let embedded_subtitles = tracks.subtitles.len();
    let mut external = if let Some(state) = recovery {
        state.restore_subtitles(&mut tracks);
        state.external
    } else {
        crate::external::ExternalFiles::new(source.local_path())
    };
    let decoder = DecodeWorker::start(media, source, perf_log);
    let mut clock = WallClock::new(clock_origin);
    clock.set_paused(paused);
    let mut current_video = None;
    let mut previous_video = None;
    let mut video_queue = VecDeque::new();
    let mut subtitle_queue = VecDeque::new();
    let mut subtitle_tracks = (0..embedded_subtitles)
        .map(|_| SubtitleTrack::default())
        .collect::<Vec<_>>();
    let mut running = true;
    let mut mpris_stopped = false;

    let mut info_visible = false;
    let mut palette = Palette::new();
    let mut wheel = crate::volume::Wheel::default();
    let mut redraw = true;
    let mut new_frame_pending = true;
    let mut top_bar = TopBar::new();
    let mut mouse_position = None;
    let mut cursor = IdleCursor::new();
    let mut chapter_heading = ChapterHeading::default();
    let mut position_notice = PositionNotice::new();
    let mut scrub_preview = None;
    let mut seeks = SeekQueue {
        position: retry_position,
        ..Default::default()
    };
    let mut loop_restart_failed = false;
    let mut pending_seek_anchor = None;
    let mut stats = PresentationStats::new();
    let mut last_info_refresh = Instant::now();
    let mut last_perf_report = Instant::now();
    let mut report_shown = 0;
    let mut report_dropped = 0;
    let mut report_fill_time = Duration::ZERO;
    let mut report_display_time = Duration::ZERO;
    let mut report_display_calls = 0_u64;
    let mut last_video_presented: Option<Instant> = None;
    let mut report_max_frame_gap = Duration::ZERO;
    let mut last_native_overlay = Instant::now();
    while running {
        let queued_position = seeks.position;
        let seek_base = seeks.requested_position(playback_start).unwrap_or_else(|| {
            chapters.playback_position(
                pending_seek_anchor.unwrap_or_else(|| clock.now()) - playback_start,
            )
        });
        let was_opening = opening.busy();
        let mut volume = app.volume;
        let mut show_volume = false;
        let mut presented_this_iteration = false;
        let mut event: ffi::UpEvent = unsafe { std::mem::zeroed() };
        while unsafe { ffi::up_platform_poll_event(&mut event) } != 0 {
            if unsafe { opening.event(window, &event) } {
                if palette.open {
                    palette.open = false;
                    unsafe { ffi::up_platform_start_text_input(window.as_ptr(), 0) };
                }
                redraw = true;
                continue;
            }
            match event.type_ {
                ffi::UpEventType_UP_EVENT_QUIT | ffi::UpEventType_UP_EVENT_WINDOW_CLOSE => {
                    running = false
                }
                ffi::UpEventType_UP_EVENT_WINDOW_RESIZED => {
                    (width, height) = window.pixel_size()?;
                    renderer.resize(width, height)?;
                    chapter_heading.hovered = None;
                    redraw = true;
                }
                ffi::UpEventType_UP_EVENT_WINDOW_EXPOSED => redraw = true,
                ffi::UpEventType_UP_EVENT_WINDOW_FOCUS_GAINED => {
                    cursor.activity();
                    top_bar.set_focused(true);
                    redraw = true;
                }
                ffi::UpEventType_UP_EVENT_WINDOW_FOCUS_LOST => {
                    mouse_position = None;
                    cursor.activity();
                    top_bar.set_focused(false);
                    chapter_heading.hovered = None;
                    if let Some(target) = scrub_preview.take() {
                        seeks.position = Some(target);
                    }
                    unsafe { ffi::up_platform_capture_mouse(0) };
                    redraw = true;
                }
                ffi::UpEventType_UP_EVENT_MOUSE_LEAVE => {
                    mouse_position = None;
                    cursor.activity();
                    chapter_heading.hovered = None;
                    redraw = true;
                }
                ffi::UpEventType_UP_EVENT_MOUSE_MOTION => {
                    mouse_position = Some((event.x, event.y));
                    cursor.activity();
                    top_bar.mouse_activity();
                    chapter_heading.hovered =
                        window.chapter_hover(event.x, event.y, &chapter_markers);
                    if scrub_preview.is_some()
                        && let Some(target) = window.drag_target(event.x, media_duration)
                    {
                        scrub_preview = Some(target);
                        position_notice.show(target, media_duration);
                    }
                    redraw = true;
                }
                ffi::UpEventType_UP_EVENT_MOUSE_BUTTON_DOWN => {
                    mouse_position = Some((event.x, event.y));
                    cursor.activity();
                    top_bar.mouse_activity();
                    redraw = true;
                    if resume_prompt.is_some() || stream.failed {
                        if event.button == ffi::UP_MOUSE_BUTTON_LEFT as u8
                            && window.close_button_contains(event.x, event.y)
                        {
                            running = false;
                        }
                        continue;
                    }
                    if event.button == ffi::UP_MOUSE_BUTTON_LEFT as u8 {
                        if let Some(target) =
                            window.scrubber_target(event.x, event.y, media_duration)
                        {
                            scrub_preview = Some(target);
                            position_notice.show(target, media_duration);
                            unsafe { ffi::up_platform_capture_mouse(1) };
                        } else if window.close_button_contains(event.x, event.y) {
                            running = false;
                        } else if event.clicks >= 2 {
                            toggle_fullscreen(window, &mut app.fullscreen)?;
                        }
                    }
                }
                ffi::UpEventType_UP_EVENT_MOUSE_BUTTON_UP => {
                    cursor.activity();
                    if event.button == ffi::UP_MOUSE_BUTTON_LEFT as u8
                        && let Some(preview) = scrub_preview.take()
                    {
                        let target = window
                            .drag_target(event.x, media_duration)
                            .unwrap_or(preview);
                        seeks.position = Some(target);
                        position_notice.show(target, media_duration);
                        unsafe { ffi::up_platform_capture_mouse(0) };
                        redraw = true;
                    }
                }
                ffi::UpEventType_UP_EVENT_MOUSE_WHEEL
                    if !palette.open && resume_prompt.is_none() =>
                {
                    let delta = wheel.delta(event.y);
                    if delta != 0 {
                        volume.adjust(delta);
                        show_volume = true;
                    }
                }
                ffi::UpEventType_UP_EVENT_KEY_DOWN => {
                    if !accepts_key_event(event.key, event.repeat != 0, palette.open) {
                        continue;
                    }
                    if !palette.open
                        && resume_prompt.is_none()
                        && matches!(event.key, ffi::UpKey_UP_KEY_UP | ffi::UpKey_UP_KEY_DOWN)
                    {
                        let delta = if event.key == ffi::UpKey_UP_KEY_UP {
                            5
                        } else {
                            -5
                        };
                        #[cfg(target_os = "linux")]
                        if event.modifiers == ffi::UP_MOD_SHIFT {
                            position_notice.show_text(renderer.adjust_sharpness(delta));
                            redraw = true;
                            continue;
                        }
                        volume.adjust(delta);
                        show_volume = true;
                        continue;
                    }
                    if stream.failed {
                        match event.key {
                            ffi::UpKey_UP_KEY_RETURN => stream.retry(opening, &tracks),
                            ffi::UpKey_UP_KEY_SPACE => stream.control(
                                opening,
                                &tracks,
                                &mut paused,
                                &MprisCommand::PlayPause,
                            ),
                            ffi::UpKey_UP_KEY_Q | ffi::UpKey_UP_KEY_ESCAPE => running = false,
                            ffi::UpKey_UP_KEY_F => toggle_fullscreen(window, &mut app.fullscreen)?,
                            ffi::UpKey_UP_KEY_M => {
                                volume.toggle();
                                show_volume = true;
                            }
                            _ => {}
                        }
                        continue;
                    }
                    if let Some(prompt) = &mut resume_prompt {
                        if action_for_key(event.key) == Some(Action::Quit)
                            || event.key == ffi::UpKey_UP_KEY_ESCAPE
                        {
                            running = false;
                        } else if let Some(resume) = prompt.key(event.key) {
                            resume_session.choose(resume);
                            if resume {
                                seeks.position = Some(prompt.position);
                            }
                            resume_prompt = None;
                            unsafe {
                                set_playback_paused(&decoder, &mut clock, &mut paused, false)?;
                            }
                        }
                        redraw = true;
                        continue;
                    }
                    let mut requested_audio_track = None;
                    let mut preference_saved = false;
                    let (action, seek_command) = if palette.open {
                        let selection = match event.key {
                            ffi::UpKey_UP_KEY_ESCAPE => {
                                palette.open = false;
                                unsafe { ffi::up_platform_start_text_input(window.as_ptr(), 0) };
                                None
                            }
                            ffi::UpKey_UP_KEY_RETURN => {
                                let selection = palette.activate(&tracks);
                                if selection.is_some() {
                                    palette.open = false;
                                    unsafe {
                                        ffi::up_platform_start_text_input(window.as_ptr(), 0)
                                    };
                                }
                                selection
                            }
                            ffi::UpKey_UP_KEY_UP => {
                                palette.selected = palette.selected.saturating_sub(1);
                                None
                            }
                            ffi::UpKey_UP_KEY_DOWN => {
                                let last = palette.rows(&tracks).len().saturating_sub(1);
                                palette.selected = palette.selected.saturating_add(1).min(last);
                                None
                            }
                            ffi::UpKey_UP_KEY_BACKSPACE => {
                                palette.query.pop();
                                palette.selected = 0;
                                None
                            }
                            _ => None,
                        };
                        redraw = true;
                        match selection {
                            Some(PaletteCommand::LoadSubtitles) => {
                                opening.choose_file(window, true);
                                continue;
                            }
                            #[cfg(target_os = "linux")]
                            Some(PaletteCommand::Upscale(mode)) => {
                                position_notice.show_text(renderer.set_upscale(Some(mode)));
                                continue;
                            }
                            Some(PaletteCommand::Volume(percent)) => {
                                volume.set(percent);
                                show_volume = true;
                                continue;
                            }
                            Some(PaletteCommand::AudioTrack(index)) => {
                                if index == seeks.audio_index(tracks.audio_index) {
                                    continue;
                                }
                                requested_audio_track = Some(index);
                                (Some(Action::CycleAudio), None)
                            }
                            Some(PaletteCommand::SubtitleTrack(index)) => {
                                external.keep_selection();
                                if let Some(index) = index {
                                    tracks.subtitle_index = index;
                                }
                                tracks.subtitles_visible = index.is_some();
                                position_notice.show_text(tracks.subtitle_status());
                                continue;
                            }
                            Some(PaletteCommand::AudioLanguage(language)) => {
                                if let Err(error) = config.set_preferred_audio_language(&language) {
                                    eprintln!("warning: {error}");
                                    position_notice
                                        .show_text(c"COULD NOT SAVE SETTINGS".to_owned());
                                    continue;
                                }
                                preference_saved = true;
                                requested_audio_track = if language == "auto" {
                                    (!tracks.audio.is_empty()).then_some(0)
                                } else {
                                    crate::language::preferred_track(
                                        tracks.audio.iter().map(|label| label.language.as_deref()),
                                        &language,
                                    )
                                };
                                position_notice.show_text(
                                    CString::new(format!(
                                        "PREFERRED AUDIO: {language}{}",
                                        if requested_audio_track.is_none() {
                                            " (NO MATCH IN THIS VIDEO)"
                                        } else {
                                            ""
                                        },
                                    ))
                                    .expect("generated status text contains no NUL bytes"),
                                );
                                if requested_audio_track.is_none()
                                    || requested_audio_track
                                        == Some(seeks.audio_index(tracks.audio_index))
                                {
                                    continue;
                                }
                                (Some(Action::CycleAudio), None)
                            }
                            Some(PaletteCommand::CornerRadius(radius)) => {
                                match config.set_corner_radius(radius) {
                                    Ok(()) => {
                                        renderer.set_corner_radius(radius);
                                        position_notice.show_text(
                                            CString::new(format!("CORNER RADIUS: {radius} PX"))
                                                .expect(
                                                    "generated status text contains no NUL bytes",
                                                ),
                                        );
                                    }
                                    Err(error) => {
                                        eprintln!("warning: {error}");
                                        position_notice
                                            .show_text(c"COULD NOT SAVE SETTINGS".to_owned());
                                    }
                                }
                                continue;
                            }
                            Some(PaletteCommand::Action(action)) => (Some(action), None),
                            Some(PaletteCommand::Seek(argument)) => {
                                (Some(Action::SeekForward), Some(argument))
                            }
                            Some(PaletteCommand::Input(_)) | None => continue,
                        }
                    } else {
                        if event.key == ffi::UpKey_UP_KEY_S && event.modifiers == ffi::UP_MOD_SHIFT
                        {
                            opening.choose_file(window, true);
                            continue;
                        }
                        let menu = match (event.key, event.modifiers) {
                            (ffi::UpKey_UP_KEY_P, modifiers)
                                if modifiers == (ffi::UP_MOD_CTRL | ffi::UP_MOD_SHIFT) =>
                            {
                                Some(("", 0))
                            }
                            #[cfg(target_os = "linux")]
                            (ffi::UpKey_UP_KEY_U, ffi::UP_MOD_SHIFT) => {
                                Some(("upscale ", renderer.upscale_mode() as usize))
                            }
                            (ffi::UpKey_UP_KEY_A, ffi::UP_MOD_SHIFT) => {
                                Some(("audio ", seeks.audio_index(tracks.audio_index)))
                            }
                            (ffi::UpKey_UP_KEY_J, ffi::UP_MOD_SHIFT) => Some((
                                "subtitles ",
                                if tracks.subtitles_visible {
                                    tracks.subtitle_index + 1
                                } else {
                                    0
                                },
                            )),
                            _ => None,
                        };
                        if let Some((prefix, index)) = menu {
                            #[cfg(target_os = "linux")]
                            {
                                palette.upscale = renderer.upscale_mode();
                            }
                            palette.open = true;
                            palette.query = prefix.into();
                            palette.selected = index;
                            unsafe { ffi::up_platform_start_text_input(window.as_ptr(), 1) };
                            redraw = true;
                            continue;
                        }
                        (action_for_key(event.key), None)
                    };
                    match action {
                        #[cfg(target_os = "linux")]
                        Some(Action::ToggleUpscale) => {
                            position_notice.show_text(renderer.set_upscale(None));
                            redraw = true;
                        }
                        #[cfg(target_os = "macos")]
                        Some(Action::ToggleUpscale) => {
                            let enabled = renderer.toggle_upscaling();
                            position_notice.show_text(
                                if enabled {
                                    c"UPSCALE: AUTO"
                                } else {
                                    c"UPSCALE: OFF"
                                }
                                .to_owned(),
                            );
                            redraw = true;
                        }
                        Some(Action::ToggleZoom) => {
                            let enabled = renderer.toggle_zoom();
                            let status = if enabled { "ZOOM: FILL" } else { "ZOOM: FIT" };
                            eprintln!("{}", status.to_ascii_lowercase());
                            position_notice.show_text(
                                CString::new(status)
                                    .expect("generated status text contains no NUL bytes"),
                            );
                            redraw = true;
                        }
                        Some(Action::CycleDeinterlace) => {
                            let status = renderer.cycle_deinterlace();
                            eprintln!("{}", status.to_ascii_lowercase());
                            position_notice.show_text(
                                CString::new(status)
                                    .expect("generated status text contains no NUL bytes"),
                            );
                            redraw = true;
                        }
                        Some(Action::ToggleCrop) => {
                            let enabled = renderer.toggle_autocrop();
                            position_notice.show_text(
                                CString::new(if enabled {
                                    "AUTOCROP: ON"
                                } else {
                                    "AUTOCROP: OFF"
                                })
                                .expect("generated status text contains no NUL bytes"),
                            );
                            redraw = true;
                        }
                        Some(Action::Open(action)) => opening.activate(window, action),
                        Some(Action::Quit) => running = false,
                        Some(action @ (Action::PreviousChapter | Action::NextChapter)) => {
                            let position = seeks.position.unwrap_or(seek_base);
                            if let Some(target) =
                                chapters.target(position, action == Action::NextChapter)
                            {
                                seeks.position = Some(target);
                                if let Some(index) = chapters.current(target) {
                                    chapter_heading.show(index, Instant::now());
                                }
                                mpris_stopped = false;
                                top_bar.mouse_activity();
                            }
                        }
                        Some(action @ (Action::SeekBackward | Action::SeekForward)) => {
                            match seek_command {
                                Some(PaletteSeek::Relative(offset)) => queue_relative_seek(
                                    &mut seeks.position,
                                    seek_base,
                                    offset,
                                    media_duration,
                                ),
                                Some(PaletteSeek::Absolute(position)) => {
                                    seeks.position = Some(seek_position(position, media_duration));
                                }
                                None => queue_relative_seek(
                                    &mut seeks.position,
                                    seek_base,
                                    if action == Action::SeekForward {
                                        SEEK_SECONDS
                                    } else {
                                        -SEEK_SECONDS
                                    },
                                    media_duration,
                                ),
                            }
                            mpris_stopped = false;
                        }
                        Some(Action::ToggleFullscreen) => {
                            toggle_fullscreen(window, &mut app.fullscreen)?;
                            redraw = true;
                        }
                        Some(Action::ToggleInfo) => {
                            info_visible.toggle();
                            redraw = true;
                        }
                        Some(Action::ToggleMute) => {
                            volume.toggle();
                            show_volume = true;
                        }
                        Some(Action::ToggleLoop) => {
                            looping.toggle();
                            loop_restart_failed = false;
                            if let Some(mpris) = &mpris {
                                mpris.options(app.volume.percent(), looping);
                            }
                            let status = if looping { "LOOP: ON" } else { "LOOP: OFF" };
                            eprintln!("{}", status.to_ascii_lowercase());
                            position_notice.show_text(
                                CString::new(status)
                                    .expect("generated status text contains no NUL bytes"),
                            );
                            redraw = true;
                        }
                        Some(Action::TogglePause) => {
                            let requested = !paused;
                            unsafe {
                                set_playback_paused(&decoder, &mut clock, &mut paused, requested)?
                            };
                            mpris_stopped = false;
                        }
                        Some(Action::CycleAudio) if audio_track_count > 1 => {
                            let index = requested_audio_track.unwrap_or_else(|| {
                                next_track(seeks.audio_index(tracks.audio_index), audio_track_count)
                            });
                            seeks.audio = Some(AudioChange {
                                index,
                                preference_saved,
                            });
                        }
                        Some(Action::ToggleSubtitles) if !tracks.subtitles.is_empty() => {
                            external.keep_selection();
                            tracks.subtitles_visible.toggle();
                            position_notice.show_text(tracks.subtitle_status());
                            redraw = true;
                        }
                        Some(Action::CycleSubtitles) if !tracks.subtitles.is_empty() => {
                            external.keep_selection();
                            tracks.subtitle_index =
                                next_track(tracks.subtitle_index, tracks.subtitles.len());
                            tracks.subtitles_visible = true;
                            position_notice.show_text(tracks.subtitle_status());
                            redraw = true;
                        }
                        Some(
                            Action::CycleAudio | Action::ToggleSubtitles | Action::CycleSubtitles,
                        ) => {}
                        None => {}
                    }
                }
                ffi::UpEventType_UP_EVENT_TEXT_INPUT if palette.open => {
                    let text =
                        unsafe { std::ffi::CStr::from_ptr(event.text.as_ptr()) }.to_string_lossy();
                    palette.query.push_str(&text);
                    palette.selected = 0;
                    redraw = true;
                }
                _ => {}
            }
        }

        if let Some(mpris) = &mpris {
            mpris.dispatch();
            while let Some(command) = mpris.take_command() {
                if (resume_prompt.is_some() || stream.failed)
                    && !matches!(command, MprisCommand::Quit | MprisCommand::SetVolume(_))
                {
                    if stream.failed {
                        stream.control(opening, &tracks, &mut paused, &command);
                    }
                    continue;
                }
                match command {
                    MprisCommand::Quit => running = false,
                    MprisCommand::SetVolume(percent) => {
                        volume.set(percent);
                        show_volume = true;
                    }
                    command @ (MprisCommand::NextChapter | MprisCommand::PreviousChapter) => {
                        let position = seeks.position.unwrap_or(seek_base);
                        if let Some(target) =
                            chapters.target(position, command == MprisCommand::NextChapter)
                        {
                            seeks.position = Some(target);
                            if let Some(index) = chapters.current(target) {
                                chapter_heading.show(index, Instant::now());
                            }
                            mpris_stopped = false;
                            top_bar.mouse_activity();
                        }
                    }
                    MprisCommand::Play => {
                        unsafe { set_playback_paused(&decoder, &mut clock, &mut paused, false)? };
                        mpris_stopped = false;
                    }
                    MprisCommand::Pause => {
                        unsafe { set_playback_paused(&decoder, &mut clock, &mut paused, true)? };
                        mpris_stopped = false;
                    }
                    MprisCommand::PlayPause => {
                        let requested = if mpris_stopped { false } else { !paused };
                        unsafe {
                            set_playback_paused(&decoder, &mut clock, &mut paused, requested)?
                        };
                        mpris_stopped = false;
                    }
                    MprisCommand::Stop => {
                        unsafe { set_playback_paused(&decoder, &mut clock, &mut paused, true)? };
                        mpris_stopped = true;
                        if media_duration.is_some() {
                            seeks.position = Some(0.0);
                        }
                    }
                    MprisCommand::Seek(offset_us) => {
                        queue_relative_seek(
                            &mut seeks.position,
                            seek_base,
                            offset_us as f64 / 1_000_000.0,
                            media_duration,
                        );
                        mpris_stopped = false;
                    }
                    MprisCommand::SetPosition(position_us) => {
                        if media_duration.is_some() {
                            seeks.position = Some(position_us.max(0) as f64 / 1_000_000.0);
                        }
                    }
                }
            }
        }
        if show_volume {
            decoder.audio_control.set_volume(volume)?;
            if native_playback {
                decoder.lock()?.native_volume(volume);
            }
            app.volume = volume;
            if let Some(mpris) = &mpris {
                mpris.options(volume.percent(), looping);
            }
            let status = if volume.percent() == 0 {
                c"AUDIO: MUTED".to_owned()
            } else {
                CString::new(format!("VOLUME: {}%", volume.percent())).unwrap()
            };
            position_notice.show_text(status);
            redraw = true;
        }
        cursor.update(window);
        redraw |= renderer.update_window_shape(app.shape.as_ref())?;
        redraw |= renderer.set_close_hovered(
            mouse_position.is_some_and(|(x, y)| window.close_button_contains(x, y)),
        );
        if !running {
            break;
        }
        if let Some(next) = opening.poll()? {
            if std::mem::take(&mut opening.retrying) && resume_prompt.is_none() {
                app.recovery = Some(crate::stream::Recovery {
                    position: resumable.then(|| {
                        (pending_seek_anchor.unwrap_or_else(|| clock.now()) - playback_start)
                            .max(0.0)
                    }),
                    paused,
                    looping,
                    tracks,
                    external,
                });
            }
            if palette.open {
                unsafe { ffi::up_platform_start_text_input(window.as_ptr(), 0) };
            }
            if scrub_preview.is_some() {
                unsafe { ffi::up_platform_capture_mouse(0) };
            }
            return Ok(Some(next));
        }
        redraw |= was_opening != opening.busy();
        if let Some(message) = opening.notice.take() {
            position_notice.show_text(message.to_owned());
            redraw = true;
        }
        for path in opening.take_subtitles() {
            if let Err(error) = external.request(path) {
                eprintln!("warning: {error}");
                position_notice.show_text(c"TOO MANY SUBTITLE FILES".to_owned());
                redraw = true;
            }
        }
        let track_count = tracks.subtitles.len();
        match external.poll(&mut tracks.subtitles) {
            Ok(Some(index)) => {
                tracks.subtitle_index = index;
                tracks.subtitles_visible = true;
                position_notice.show_text(tracks.subtitle_status());
                redraw = true;
            }
            Ok(None) => redraw |= palette.open && track_count != tracks.subtitles.len(),
            Err(error) => {
                eprintln!("warning: could not load subtitles: {error}");
                position_notice.show_text(c"COULD NOT LOAD SUBTITLES".to_owned());
                redraw = true;
            }
        }
        if !stream.failed
            && let Some(result) = decoder.receive_frames(&mut video_queue)
        {
            let seek = seeks
                .active
                .take()
                .expect("a seek result requires an active request");
            let accepted = accept_seek(
                result,
                seek.audio,
                &mut clock,
                &mut position_notice,
                playback_start,
                media_duration,
            )?;
            loop_restart_failed = accepted.is_none() && seek.target == playback_start;
            if let Some(position) = accepted {
                renderer.reset_autocrop();
                // Keep the last displayed picture for overlays until a frame
                // from the new timeline is ready. Never use it for timing.
                if current_video.is_some() {
                    previous_video = current_video.take();
                }
                decoder.clear_subtitles(&mut subtitle_queue, &mut subtitle_tracks);
                if let Some(change) = seek.audio {
                    tracks.audio_index = change.index;
                    let label = &tracks.audio[change.index];
                    video_details =
                        video_info.overlay_text(Some((change.index, audio_track_count, label)));
                    position_notice.show_text(track_status_text(
                        "AUDIO",
                        change.index,
                        audio_track_count,
                        label,
                    ));
                }
                if let Some(mpris) = &mpris {
                    mpris.seeked(seconds_to_microseconds(position));
                }
                pending_seek_anchor = Some(playback_start + position);
                chapters.seeked(position);
                new_frame_pending = false;
            }
            redraw = true;
        }

        let mut submission = Ok(());
        if let Some(seek) = seeks.start(
            pending_seek_anchor.unwrap_or_else(|| clock.now()),
            playback_start,
            media_duration,
            tracks.audio_index,
        ) {
            submission = decoder.request_seek(seek.target, seek.audio.map(|change| change.index));
            position_notice.show(seek.target - playback_start, media_duration);
            redraw = true;
        } else if seeks.position != queued_position
            && let Some(position) = seeks.position
        {
            position_notice.show(seek_position(position, media_duration), media_duration);
            redraw = true;
        }
        if let Err(error) = decoder.check_error().and(submission) {
            if !stream.network() {
                return Err(error);
            }
            eprintln!("warning: stream playback stopped: {error}");
            stream.failed = true;
            decoder.audio_control.pause()?;
            clock.set_paused(true);
            seeks = SeekQueue::default();
            if palette.open {
                palette.open = false;
                unsafe { ffi::up_platform_start_text_input(window.as_ptr(), 0) };
            }
            if scrub_preview.take().is_some() {
                unsafe { ffi::up_platform_capture_mouse(0) };
            }
            position_notice = PositionNotice::new();
            redraw = true;
        }
        let seeking = seeks.active.is_some();
        if !seeking && !stream.failed {
            decoder.receive_subtitles(&mut subtitle_queue)?;
        }
        while let Some(subtitle) = subtitle_queue.pop_front() {
            let track = subtitle.track;
            if let Some(queue) = subtitle_tracks.get_mut(track) {
                queue.push(subtitle);
            }
        }

        if !seeking
            && !stream.failed
            && let Some(target) = pending_seek_anchor
            && let Some(playback_target) = decoder.seek_anchor(
                current_video.as_ref(),
                previous_video.as_ref(),
                &video_queue,
                target,
            )?
        {
            clock.seek(playback_target);
            pending_seek_anchor = None;
            resume_session.seeked();
        }

        // SDL/PipeWire consumes audio in period-sized chunks (1024 samples on
        // this machine), so the continuous audio-anchored wall clock is used
        // for video presentation instead of the quantized queue counter.
        let mut playback_time = pending_seek_anchor.unwrap_or_else(|| clock.now());
        let mut decoder_busy = true;
        if !seeking
            && !stream.failed
            && let Some(mut media) = decoder.try_lock()?
        {
            decoder_busy = false;
            unsafe { media.sync_audio(playback_time, paused || pending_seek_anchor.is_some())? };
            if !paused
                && pending_seek_anchor.is_none()
                && let Some(audio_pts) = unsafe { media.active_clock() }
            {
                if native_playback {
                    clock.seek(audio_pts);
                } else {
                    clock.synchronize(audio_pts);
                }
                playback_time = clock.now();
            }
            if video_info_pending
                && let Some(frame) = video_queue.front().or(current_video.as_ref())
            {
                video_info = unsafe { VideoInfo::inspect(&media, frame.frame.as_ptr()) };
                video_details = video_info.overlay_text(
                    tracks
                        .audio
                        .get(tracks.audio_index)
                        .map(|label| (tracks.audio_index, audio_track_count, label)),
                );
                video_info_pending = false;
            }
        }
        // The worker can be blocked inside FFmpeg while SDL consumes the
        // remaining audio. Freeze only once both presentation queues run dry.
        let starved = stream.network()
            && !stream.failed
            && !paused
            && !seeking
            && pending_seek_anchor.is_none()
            && decoder_busy
            && video_queue.is_empty()
            && current_video
                .as_ref()
                .is_none_or(|frame| playback_time >= frame.frame.pts + frame.frame.duration)
            && !decoder.audio_control.playing()?;
        clock.set_paused(paused || seeking || stream.failed || starved);
        redraw |= stream.update(
            starved || seeking || pending_seek_anchor.is_some(),
            Instant::now(),
        );
        if !stream.failed && !seeking && pending_seek_anchor.is_none() {
            resume_session.observe(playback_time - playback_start);
        }
        if let Some(mpris) = &mpris {
            let status = if stream.failed || mpris_stopped {
                PlaybackStatus::Stopped
            } else if paused {
                PlaybackStatus::Paused
            } else {
                PlaybackStatus::Playing
            };
            let chapter_position = chapters.playback_position(playback_time - playback_start);
            mpris.navigation(
                chapters.target(chapter_position, false).is_some(),
                chapters.target(chapter_position, true).is_some(),
            );
            mpris.update(
                status,
                seconds_to_microseconds(playback_time - playback_start),
            );
        }

        for track in &mut subtitle_tracks {
            redraw |= track.update(playback_time);
        }
        let external_index = tracks.subtitle_index.checked_sub(subtitle_tracks.len());
        if tracks.subtitles_visible
            && let Some(index) = external_index
        {
            redraw |= external.tracks[index].update(playback_time - playback_start);
        }

        if paused || seeking || stream.failed {
            last_video_presented = None;
        } else {
            let mut due_frames = 0;
            if video_queue
                .front()
                .is_some_and(|frame| frame.frame.pts <= playback_time)
            {
                previous_video = std::mem::replace(&mut current_video, video_queue.pop_front());
                due_frames = 1;
                redraw = true;

                // A 144 Hz display can present a two-frame 60 FPS backlog in
                // order and catch up. Skip only sustained lateness.
                if video_queue
                    .get(1)
                    .is_some_and(|frame| frame.frame.pts <= playback_time)
                {
                    while video_queue
                        .front()
                        .is_some_and(|frame| frame.frame.pts <= playback_time)
                    {
                        previous_video =
                            std::mem::replace(&mut current_video, video_queue.pop_front());
                        due_frames += 1;
                    }
                }
            }
            // Render at most one future frame early so it reaches the FIFO
            // presentation queue before its PTS.
            if due_frames == 0
                && video_queue
                    .front()
                    .is_some_and(|frame| frame.frame.pts <= playback_time + VIDEO_PRESENTATION_LEAD)
            {
                previous_video = std::mem::replace(&mut current_video, video_queue.pop_front());
                due_frames = 1;
                redraw = true;
            }
            if due_frames > 0 {
                stats.drop_frames(due_frames - 1);
                new_frame_pending = true;
            }
        }
        if !seeking && current_video.is_none() && !video_queue.is_empty() {
            previous_video = std::mem::replace(&mut current_video, video_queue.pop_front());
            redraw = true;
            new_frame_pending = true;
        }

        if native_playback
            && top_bar.alpha > 0.001
            && last_native_overlay.elapsed() >= Duration::from_millis(33)
        {
            redraw = true;
            last_native_overlay = Instant::now();
        }
        let heading_expired = chapter_heading.update(Instant::now());
        if chapter_heading.index().is_some() || heading_expired {
            top_bar.mouse_activity();
        }
        redraw |= heading_expired;
        redraw |= top_bar.update();
        redraw |= position_notice.update();
        if info_visible && last_info_refresh.elapsed() >= Duration::from_millis(100) {
            last_info_refresh = Instant::now();
            redraw = true;
        }

        if let Some(frame) = current_video.as_ref().map(|queued| &queued.frame) {
            redraw |= renderer.update_autocrop(frame, paused);
        }
        if stream.message().is_some()
            && current_video.is_none()
            && previous_video.is_none()
            && background.is_none()
        {
            background = Some(VideoFrame::black()?);
        }
        if redraw
            && let Some(frame) = current_video
                .as_ref()
                .or(previous_video.as_ref())
                .map(|queued| &queued.frame)
                // Redraw on black after the answer too, so the old prompt
                // clears while audio plays ahead of the first video frame.
                .or(background.as_ref())
        {
            let stats_info = info_visible.then(|| {
                if native_playback {
                    c"PLAYBACK: AVFOUNDATION".to_owned()
                } else {
                    stats.text(video_info.frame_rate)
                }
            });
            let controls_visible = top_bar.alpha > 0.001;
            let persistent_position = (position_notice.text.is_none()
                && (info_visible || controls_visible))
                .then(|| timeline_text(playback_time - playback_start, media_duration));
            let position = if opening.retrying {
                Some(c"RECONNECTING...   ESC TO CANCEL")
            } else if opening.busy() {
                Some(c"OPENING...   ESC TO CANCEL")
            } else {
                position_notice
                    .text
                    .as_deref()
                    .or_else(|| stream.message())
                    .or(persistent_position.as_deref())
            };
            let position_alpha = if opening.busy() {
                1.0
            } else if position_notice.text.is_some() {
                position_notice.alpha
            } else if stream.message().is_some() || info_visible {
                1.0
            } else if controls_visible {
                top_bar.alpha
            } else {
                0.0
            };
            let scrubber = media_duration.map(|duration| {
                let position = scrub_preview
                    .or_else(|| seeks.requested_position(playback_start))
                    .unwrap_or(playback_time - playback_start);
                let progress = (position / duration).clamp(0.0, 1.0);
                crate::overlay::Scrubber {
                    progress: progress as f32,
                    alpha: top_bar.alpha,
                }
            });
            let current_metadata = info_visible.then(|| {
                media_metadata.overlay_text(
                    chapters
                        .current(chapters.playback_position(playback_time - playback_start))
                        .and_then(|index| chapters.label(index)),
                )
            });
            let heading = chapter_heading
                .index()
                .and_then(|index| chapters.label(index))
                .unwrap_or(&title);
            let palette_text = palette.open.then(|| palette.display(&tracks));
            let prompt_text = resume_prompt
                .as_ref()
                .filter(|_| !stream.failed)
                .map(crate::resume::Prompt::text);
            let display_started = Instant::now();
            renderer.display(
                VideoFrames {
                    current: frame,
                    previous: current_video
                        .as_ref()
                        .and(previous_video.as_ref())
                        .map(|queued| &queued.frame),
                    next: current_video
                        .as_ref()
                        .and(video_queue.front())
                        .map(|queued| &queued.frame),
                },
                width,
                height,
                top_bar.alpha,
                heading,
                RendererOverlays {
                    launcher: None,
                    info: stats_info
                        .as_deref()
                        .map(|text| TextOverlay { text, alpha: 1.0 }),
                    details: (info_visible && !palette.open).then_some(video_details.as_c_str()),
                    metadata: (!palette.open)
                        .then_some(current_metadata.as_deref())
                        .flatten(),
                    position: position.map(|text| TextOverlay {
                        text,
                        alpha: position_alpha,
                    }),
                    scrubber,
                    chapter_markers: &chapter_markers,
                    subtitle: if !tracks.subtitles_visible {
                        None
                    } else if let Some(index) = external_index {
                        external.tracks[index].current()
                    } else {
                        subtitle_tracks[tracks.subtitle_index].current()
                    },
                    palette: prompt_text.as_deref().or(palette_text.as_deref()),
                },
            )?;
            if perf_log {
                report_display_time += display_started.elapsed();
                report_display_calls += 1;
            }
            if new_frame_pending {
                if perf_log && !paused {
                    let now = Instant::now();
                    if let Some(previous) = last_video_presented.replace(now) {
                        report_max_frame_gap = report_max_frame_gap.max(now - previous);
                    }
                }
                stats.presented();
                new_frame_pending = false;
            }
            redraw = false;
            presented_this_iteration = true;
        }

        if perf_log && native_playback && last_perf_report.elapsed() >= Duration::from_secs(2) {
            eprintln!("perf: native playback at {:.3} s", playback_time);
            last_perf_report = Instant::now();
        }
        if perf_log && !native_playback && last_perf_report.elapsed() >= Duration::from_secs(2) {
            let elapsed = last_perf_report.elapsed().as_secs_f64();
            let (total_shown, total_dropped) = stats.counts();
            let shown = total_shown - report_shown;
            report_fill_time += decoder.take_fill_time();
            let fill_ms = report_fill_time.as_secs_f64() * 1000.0 / shown.max(1) as f64;
            let display_ms =
                report_display_time.as_secs_f64() * 1000.0 / report_display_calls.max(1) as f64;
            eprintln!(
                "perf: {:.1} shown/s, {:.1} dropped/s, {:.2} ms fill, {:.2} ms display",
                shown as f64 / elapsed,
                (total_dropped - report_dropped) as f64 / elapsed,
                fill_ms,
                display_ms,
            );
            let gap = last_video_presented.map_or(report_max_frame_gap, |last| {
                report_max_frame_gap.max(last.elapsed())
            });
            let video_lag = current_video
                .as_ref()
                .map_or(0.0, |frame| (playback_time - frame.frame.pts).max(0.0));
            eprintln!(
                "perf: {:.0} ms longest frame gap, {:.0} ms video behind",
                gap.as_secs_f64() * 1000.0,
                video_lag * 1000.0
            );
            if let Some(media) = decoder.try_lock()?
                && let Some(audio) = &media.audio
            {
                eprintln!(
                    "perf: {:.0} ms audio queued, {} audio underruns",
                    unsafe { audio.queued_bytes() } as f64 * 1000.0
                        / (crate::audio::AUDIO_RATE as f64
                            * crate::audio::AUDIO_BYTES_PER_FRAME as f64),
                    audio.underruns
                );
            }
            last_perf_report = Instant::now();
            report_shown = total_shown;
            report_dropped = total_dropped;
            report_fill_time = Duration::ZERO;
            report_display_time = Duration::ZERO;
            report_display_calls = 0;
            report_max_frame_gap = Duration::ZERO;
        }

        let playback_finished = if !stream.failed
            && !seeking
            && let Some(media) = decoder.try_lock()?
        {
            if native_playback {
                // AVPlayer owns the final frame. The geometry placeholder may
                // be timestamped within 100 ms of EOF after a seek.
                media.eof
            } else {
                media.eof
                    && media.video_queue.is_empty()
                    && video_queue.is_empty()
                    && decoder.pending_frames()
                        == usize::from(current_video.is_some())
                            + usize::from(previous_video.is_some())
                    && unsafe { media.audio_empty() }
                    && current_video.as_ref().is_none_or(|frame| {
                        playback_time >= frame.frame.pts + frame.frame.duration.max(0.1)
                    })
            }
        } else {
            false
        };
        if playback_finished && resume_prompt.is_none() {
            if handle_playback_end(
                looping && !loop_restart_failed,
                scrub_preview,
                &mut seeks.position,
                &mut resume_session,
            ) && !opening.busy()
                && !opening.choosing()
            {
                break;
            }
            mpris_stopped = false;
        }

        // Metal presentation already waits for vsync. Another fixed sleep
        // consumes the next frame's scheduling margin at 60 Hz.
        if !cfg!(target_os = "macos") || !presented_this_iteration {
            unsafe { ffi::up_platform_delay(2) };
        }
    }

    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_jumps_and_track_changes_share_one_follow_up_seek() {
        let mut seeks = SeekQueue {
            position: Some(12.0),
            audio: Some(AudioChange {
                index: 1,
                preference_saved: false,
            }),
            ..Default::default()
        };
        let first = seeks.start(8.0, 5.0, Some(60.0), 0).unwrap();
        assert_eq!(first.target, 17.0);
        assert_eq!(seeks.audio_index(0), 1);
        let base = seeks.requested_position(5.0).unwrap();
        queue_relative_seek(&mut seeks.position, base, 10.0, Some(60.0));
        queue_relative_seek(&mut seeks.position, base, 10.0, Some(60.0));
        seeks.audio = Some(AudioChange {
            index: next_track(seeks.audio_index(0), 2),
            preference_saved: false,
        });
        assert_eq!(seeks.requested_position(5.0), Some(32.0));
        assert_eq!(seeks.audio_index(0), 0);
        assert!(seeks.start(8.0, 5.0, Some(60.0), 0).is_none());
        seeks.active.take();
        let second = seeks.start(first.target, 5.0, Some(60.0), 1).unwrap();
        assert_eq!(second.target, 37.0);
        assert_eq!(second.audio.unwrap().index, 0);
        seeks.active.take();
        assert!(seeks.start(second.target, 5.0, Some(60.0), 0).is_none());
    }

    #[test]
    fn returning_to_the_current_track_does_not_restart_playback() {
        let mut seeks = SeekQueue::default();
        for _ in 0..2 {
            seeks.audio = Some(AudioChange {
                index: next_track(seeks.audio_index(0), 2),
                preference_saved: false,
            });
        }
        assert!(seeks.start(10.0, 0.0, None, 0).is_none());
        assert!(seeks.audio.is_none());
    }

    #[test]
    fn repeats_adjust_volume_or_navigate_an_open_palette() {
        for key in [ffi::UpKey_UP_KEY_UP, ffi::UpKey_UP_KEY_DOWN] {
            assert!(accepts_key_event(key, true, true));
            assert!(accepts_key_event(key, true, false));
        }
        assert!(accepts_key_event(ffi::UpKey_UP_KEY_BACKSPACE, true, true));
        assert!(!accepts_key_event(ffi::UpKey_UP_KEY_BACKSPACE, true, false));
        for key in [
            ffi::UpKey_UP_KEY_RETURN,
            ffi::UpKey_UP_KEY_SPACE,
            ffi::UpKey_UP_KEY_P,
            ffi::UpKey_UP_KEY_Y,
            ffi::UpKey_UP_KEY_N,
        ] {
            assert!(!accepts_key_event(key, true, true));
            assert!(!accepts_key_event(key, true, false));
            assert!(accepts_key_event(key, false, true));
            assert!(accepts_key_event(key, false, false));
        }
    }

    #[test]
    fn startup_background_is_available_without_decoded_video() {
        let background = startup_background(false).unwrap().unwrap();
        assert_eq!(background.dimensions(), (16, 16));
        assert_eq!(
            unsafe { ffi::up_av_frame_is_hardware(background.as_ptr()) },
            0
        );
        assert!(startup_background(true).unwrap().is_none());
    }
}
