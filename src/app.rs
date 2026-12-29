//! One desktop window across the launcher and successive playback sessions.
use crate::decoder::VideoFrame;
use crate::loader::{Loader, Opened};
use crate::renderer::Renderer;
use crate::source::MediaSource;
use crate::window::{Window, WindowShape, sdl_error};
use crate::{Result, ffi};
use std::ffi::{CStr, OsStr, c_char, c_void};
use std::mem::DropGuard;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum OpenAction {
    File,
    Paste,
}

impl OpenAction {
    pub(crate) fn shortcut(self) -> &'static str {
        match (self, cfg!(target_os = "macos")) {
            (Self::File, false) => "CTRL+O",
            (Self::Paste, false) => "CTRL+V",
            (Self::File, true) => "CMD+O",
            (Self::Paste, true) => "CMD+V",
        }
    }

    fn from_key(key: u32, modifiers: u16) -> Option<Self> {
        if modifiers != ffi::UP_MOD_CTRL {
            return None;
        }
        match key {
            ffi::UpKey_UP_KEY_O => Some(Self::File),
            ffi::UpKey_UP_KEY_V => Some(Self::Paste),
            _ => None,
        }
    }
}

fn link(text: &str) -> Option<MediaSource> {
    let text = text.trim();
    if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let source = MediaSource::from_argument(text.into()).ok()?;
    let MediaSource::Http(url) = &source else {
        return None;
    };
    let (_, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    (!host.is_empty()).then_some(source)
}

fn clipboard_link() -> Option<MediaSource> {
    let text = unsafe { ffi::up_clipboard_text() };
    if text.is_null() {
        return None;
    }
    let text = DropGuard::new(text, |text| unsafe { ffi::up_clipboard_free(text) });
    link(unsafe { CStr::from_ptr(*text) }.to_str().ok()?)
}

type Choice = Result<Option<MediaSource>>;

// SDL may call back from another thread, including after the window has closed.
// Only the sender crosses the boundary. Copy SDL's filename before returning.
unsafe extern "C" fn chosen(data: *mut c_void, files: *const *const c_char, _: i32) {
    let sender = unsafe { Box::from_raw(data.cast::<mpsc::Sender<Choice>>()) };
    let result = if files.is_null() {
        Err(sdl_error())
    } else if unsafe { (*files).is_null() } {
        Ok(None)
    } else {
        let path = OsStr::from_bytes(unsafe { CStr::from_ptr(*files) }.to_bytes());
        Ok(Some(MediaSource::File(path.into())))
    };
    let _ = sender.send(result);
}

#[derive(Default)]
struct FileDrop {
    video: Option<MediaSource>,
    subtitles: Vec<PathBuf>,
}

pub(crate) struct Opening {
    dropping: Option<FileDrop>,
    loader: Loader,
    dialog: Option<(mpsc::Receiver<Choice>, bool)>,
    subtitles: Vec<PathBuf>,
    pub(crate) notice: Option<&'static CStr>,
    pub(crate) retrying: bool,
    initial: bool,
}

impl Opening {
    pub(crate) fn busy(&self) -> bool {
        self.loader.busy()
    }

    pub(crate) fn choosing(&self) -> bool {
        #[cfg(target_os = "macos")]
        if crate::macos_app::choosing_file() {
            return true;
        }
        self.dialog.is_some() || self.dropping.is_some()
    }

    // A single drag can span several event pumps. Hold everything until SDL
    // completes the drop, even when the subtitles arrive before the video.
    fn dropped(&mut self, source: MediaSource) {
        let Some(batch) = &mut self.dropping else {
            self.request(source);
            return;
        };
        match source {
            MediaSource::File(path) if crate::external::supported(&path) => {
                if batch.subtitles.len() < crate::external::MAX_TRACKS {
                    batch.subtitles.push(path);
                } else {
                    self.notice = Some(c"TOO MANY SUBTITLE FILES");
                }
            }
            video => batch.video = Some(video),
        }
    }

    fn finish_drop(&mut self) {
        if let Some(batch) = self.dropping.take() {
            if let Some(video) = batch.video {
                self.request(video);
            }
            for path in batch.subtitles {
                self.request(MediaSource::File(path));
            }
        }
    }

    fn request(&mut self, source: MediaSource) {
        // A completed picker callback can be waiting while SDL delivers a
        // newer drop or paste. Only a choice made after this request may win.
        if self
            .dialog
            .as_ref()
            .is_some_and(|(dialog, _)| dialog.try_recv().is_ok())
        {
            self.dialog = None;
        }
        if let MediaSource::File(path) = &source
            && crate::external::supported(path)
        {
            if self.subtitles.len() < crate::external::MAX_TRACKS {
                self.subtitles.push(path.clone());
            } else {
                self.notice = Some(c"TOO MANY SUBTITLE FILES");
            }
            return;
        }
        if self.busy() {
            self.subtitles.clear();
        }
        self.initial = false;
        self.retrying = false;
        self.notice = None;
        self.loader.request(source);
    }

    pub(crate) fn retry(&mut self, url: &str, tracks: &crate::palette::Tracks) {
        if !self.busy() && !self.choosing() {
            let index = tracks.audio_index;
            let audio = tracks.audio.get(index).map(|label| (index, label.clone()));
            self.notice = None;
            self.loader
                .request_with_audio(MediaSource::Http(url.to_owned()), audio);
            self.retrying = true;
        }
    }

    pub(crate) fn cancel(&mut self) {
        self.loader.cancel();
        self.retrying = false;
        self.subtitles.clear();
        self.initial = false;
        self.notice = Some(c"OPEN CANCELLED");
    }

    // Files dropped together can arrive in either order. Keep captions with
    // the pending video until it replaces the currently playing session.
    pub(crate) fn take_subtitles(&mut self) -> Vec<PathBuf> {
        if self.busy() {
            Vec::new()
        } else {
            std::mem::take(&mut self.subtitles)
        }
    }

    fn accept_link(&mut self, source: Option<MediaSource>) {
        if let Some(source) = source {
            self.request(source);
        } else {
            self.notice = Some(c"EXPECTED AN HTTP(S) OR YT: LINK");
        }
    }

    pub(crate) fn activate(&mut self, window: &Window, action: OpenAction) {
        match action {
            OpenAction::File => self.choose_file(window, false),
            OpenAction::Paste => self.accept_link(clipboard_link()),
        }
    }

    pub(crate) fn choose_file(&mut self, window: &Window, subtitles: bool) {
        if self.choosing() {
            return;
        }
        #[cfg(target_os = "macos")]
        if !subtitles && crate::macos_app::is_bundle() {
            crate::macos_app::open_file();
            return;
        }
        let (sender, receiver) = mpsc::channel::<Choice>();
        self.dialog = Some((receiver, subtitles));
        unsafe {
            ffi::up_window_choose_file(
                window.as_ptr(),
                chosen,
                Box::into_raw(Box::new(sender)).cast(),
                i32::from(subtitles),
            )
        };
    }

    /// # Safety
    /// Process the event immediately after polling, while SDL's drop data is live.
    pub(crate) unsafe fn event(&mut self, window: &Window, event: &ffi::UpEvent) -> bool {
        match event.type_ {
            ffi::UpEventType_UP_EVENT_DROP_BEGIN => {
                self.dropping = Some(FileDrop::default());
                return false;
            }
            ffi::UpEventType_UP_EVENT_DROP_COMPLETE => {
                self.finish_drop();
                return false;
            }
            ffi::UpEventType_UP_EVENT_DROP_FILE | ffi::UpEventType_UP_EVENT_DROP_TEXT
                if !event.drop_data.is_null() =>
            {
                let value = unsafe { CStr::from_ptr(event.drop_data) };
                if event.type_ == ffi::UpEventType_UP_EVENT_DROP_FILE {
                    self.dropped(MediaSource::File(
                        OsStr::from_bytes(value.to_bytes()).into(),
                    ));
                } else if let Some(source) = value.to_str().ok().and_then(link) {
                    self.dropped(source);
                } else {
                    self.accept_link(None);
                }
            }
            ffi::UpEventType_UP_EVENT_KEY_DOWN if event.repeat == 0 => {
                if let Some(action) = OpenAction::from_key(event.key, event.modifiers) {
                    self.activate(window, action);
                } else if event.key == ffi::UpKey_UP_KEY_ESCAPE && self.busy() {
                    self.cancel();
                } else {
                    return false;
                }
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn poll(&mut self) -> Result<Option<Opened>> {
        #[cfg(target_os = "macos")]
        while let Some(source) = crate::macos_app::take_source()? {
            self.dropped(source);
        }
        if let Some((receiver, subtitles)) = &self.dialog
            && let Ok(result) = receiver.try_recv()
        {
            let subtitles = *subtitles;
            self.dialog = None;
            match result {
                Ok(Some(source))
                    if subtitles
                        && !source.local_path().is_some_and(crate::external::supported) =>
                {
                    self.notice = Some(c"UNSUPPORTED SUBTITLE FILE");
                }
                Ok(Some(source)) => self.request(source),
                Ok(None) => {}
                Err(error) => {
                    eprintln!("warning: file chooser failed: {error}");
                    self.notice = Some(c"FILE CHOOSER UNAVAILABLE");
                }
            }
        }
        match self.loader.poll() {
            Some(Ok(opened)) => {
                self.initial = false;
                Ok(Some(opened))
            }
            Some(Err(error)) if self.initial => Err(error),
            Some(Err(error)) => {
                self.retrying = false;
                self.subtitles.clear();
                eprintln!("warning: {error}");
                self.notice = Some(if error == crate::youtube::MISSING_RESOLVER {
                    c"YOUTUBE REQUIRES YT-DLP"
                } else {
                    c"COULD NOT OPEN VIDEO"
                });
                Ok(None)
            }
            None => Ok(None),
        }
    }
}

pub(crate) struct App<'window> {
    // Drop and join the opener before destroying the renderer's device.
    pub(crate) opening: Opening,
    pub(crate) recovery: Option<crate::stream::Recovery>,
    pub(crate) renderer: Renderer<'window>,
    pub(crate) window: &'window Window,
    pub(crate) shape: Option<WindowShape<'window>>,
    pub(crate) fullscreen: bool,
    pub(crate) volume: crate::volume::Volume,
    pub(crate) perf: bool,
}

/// # Safety
/// Run on the main thread with SDL initialized for the lifetime of the app.
pub(crate) unsafe fn run(source: Option<MediaSource>, perf: bool) -> Result<()> {
    let window = unsafe { Window::create(c"Undefined Player")? };
    window.set_minimum_size()?;
    let shape = WindowShape::create(&window).unwrap_or_else(|error| {
        eprintln!("warning: {error}; window dragging, the window menu, and rounded corners are unavailable");
        None
    });
    let mut renderer = Renderer::create(&window)?;
    let mut loader = unsafe { Loader::new(renderer.device(), perf) };
    let initial = source.is_some();
    if let Some(source) = source {
        loader.request(source);
    } else {
        renderer.set_corner_radius(crate::config::Config::load().corner_radius);
    }
    let mut app = App {
        window: &window,
        recovery: None,
        shape,
        renderer,
        opening: Opening {
            loader,
            dropping: None,
            dialog: None,
            subtitles: Vec::new(),
            notice: None,
            retrying: false,
            initial,
        },
        fullscreen: false,
        volume: Default::default(),
        perf,
    };
    let mut next = app.launcher()?;
    while let Some(opened) = next {
        let youtube = matches!(opened.source, MediaSource::YouTube { .. });
        next = unsafe { crate::playback::run(&mut app, opened) }.map_err(|error| {
            if youtube {
                crate::youtube::playback_error(&error)
            } else {
                error
            }
        })?;
    }
    Ok(())
}

impl App<'_> {
    fn launcher(&mut self) -> Result<Option<Opened>> {
        let window = self.window;
        unsafe { ffi::up_window_set_launcher(window.as_ptr(), 1) };
        let _launcher = DropGuard::new(window, |w| unsafe {
            ffi::up_window_set_launcher(w.as_ptr(), 0)
        });
        let started = Instant::now();
        let mut background = None;
        let mut mouse = None;
        let mut hovered = None;
        let mut redraw = true;
        let mut resize = true;
        let mut status = c"DROP A VIDEO HERE";
        loop {
            let mut event = unsafe { std::mem::zeroed() };
            while unsafe { ffi::up_platform_poll_event(&mut event) } != 0 {
                if unsafe { self.opening.event(window, &event) } {
                    redraw = true;
                    continue;
                }
                match event.type_ {
                    ffi::UpEventType_UP_EVENT_QUIT | ffi::UpEventType_UP_EVENT_WINDOW_CLOSE => {
                        return Ok(None);
                    }
                    ffi::UpEventType_UP_EVENT_KEY_DOWN if event.repeat == 0 => match event.key {
                        ffi::UpKey_UP_KEY_Q | ffi::UpKey_UP_KEY_ESCAPE => return Ok(None),
                        ffi::UpKey_UP_KEY_RETURN => self.opening.activate(window, OpenAction::File),
                        _ => {}
                    },
                    ffi::UpEventType_UP_EVENT_MOUSE_MOTION => {
                        mouse = Some((event.x, event.y));
                        let next = window.dimensions()?.launcher_action(event.x, event.y);
                        redraw |= self
                            .renderer
                            .set_close_hovered(window.close_button_contains(event.x, event.y))
                            || next != hovered;
                        hovered = next;
                        continue;
                    }
                    ffi::UpEventType_UP_EVENT_MOUSE_LEAVE
                    | ffi::UpEventType_UP_EVENT_WINDOW_FOCUS_LOST => mouse = None,
                    ffi::UpEventType_UP_EVENT_MOUSE_BUTTON_DOWN
                        if event.button == ffi::UP_MOUSE_BUTTON_LEFT as u8 =>
                    {
                        if window.close_button_contains(event.x, event.y) {
                            return Ok(None);
                        }
                        if let Some(action) = window.dimensions()?.launcher_action(event.x, event.y)
                        {
                            self.opening.activate(window, action);
                        }
                    }
                    ffi::UpEventType_UP_EVENT_WINDOW_RESIZED => resize = true,
                    ffi::UpEventType_UP_EVENT_WINDOW_EXPOSED => {}
                    _ => continue,
                }
                redraw = true;
            }
            let busy = self.opening.busy();
            if let Some(opened) = self.opening.poll()? {
                return Ok(Some(opened));
            }
            if !self.opening.busy() && !self.opening.subtitles.is_empty() {
                self.opening.subtitles.clear();
                self.opening.notice = Some(c"OPEN A VIDEO FIRST");
            }
            redraw |= busy != self.opening.busy();
            if let Some(notice) = self.opening.notice.take() {
                status = notice;
                redraw = true;
            }
            // Direct opens normally reach the first frame before the launcher
            // would be useful. Keep polling input and the worker during that time.
            if redraw && (!self.opening.initial || started.elapsed() >= Duration::from_millis(120))
            {
                let dimensions = window.dimensions()?;
                if resize {
                    self.renderer
                        .resize(dimensions.pixel_width, dimensions.pixel_height)?;
                    self.renderer.update_window_shape(self.shape.as_ref())?;
                    resize = false;
                }
                self.renderer.set_close_hovered(
                    mouse.is_some_and(|(x, y)| window.close_button_contains(x, y)),
                );
                hovered = mouse.and_then(|(x, y)| dimensions.launcher_action(x, y));
                let message = if self.opening.busy() {
                    c"OPENING...   ESC TO CANCEL"
                } else {
                    status
                };
                let frame = match &background {
                    Some(frame) => frame,
                    None => background.insert(VideoFrame::black()?),
                };
                self.renderer
                    .launcher(frame, dimensions, hovered, message)?;
                redraw = false;
            }
            unsafe { ffi::up_platform_wait(if self.opening.busy() { 8 } else { 100 }) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::{LauncherLayout, WindowDimensions, up_launcher_hit};

    #[test]
    fn an_earlier_dialog_result_cannot_restart_a_cancelled_replacement() {
        let (sender, receiver) = mpsc::channel();
        let mut opening = Opening {
            loader: unsafe { Loader::new(None, false) },
            dropping: None,
            dialog: Some((receiver, false)),
            subtitles: Vec::new(),
            initial: false,
            retrying: false,
            notice: None,
        };
        sender
            .send(Ok(Some(MediaSource::File("old".into()))))
            .unwrap();
        opening.request(MediaSource::File("new".into()));
        opening.loader.cancel();
        assert!(opening.poll().unwrap().is_none());
        assert!(!opening.busy());
    }

    #[test]
    fn desktop_controls_update_a_retry_without_interrupting_a_replacement() {
        use crate::mpris::MprisCommand;
        let mut opening = Opening {
            loader: unsafe { Loader::new(None, false) },
            dropping: None,
            dialog: None,
            subtitles: Vec::new(),
            initial: false,
            retrying: false,
            notice: None,
        };
        let mut stream =
            crate::stream::Stream::new(&MediaSource::Http("https://example.test/stream".into()));
        stream.failed = true;
        let tracks = Default::default();
        let mut paused = true;
        stream.control(&mut opening, &tracks, &mut paused, &MprisCommand::Play);
        assert!(opening.retrying && !paused);
        stream.control(&mut opening, &tracks, &mut paused, &MprisCommand::Pause);
        assert!(opening.retrying && paused);
        stream.control(&mut opening, &tracks, &mut paused, &MprisCommand::PlayPause);
        assert!(opening.retrying && !paused);
        stream.control(&mut opening, &tracks, &mut paused, &MprisCommand::Stop);
        assert!(!opening.busy() && !opening.retrying);
        opening.request(MediaSource::File("other.mkv".into()));
        stream.control(&mut opening, &tracks, &mut paused, &MprisCommand::Stop);
        assert!(opening.busy());
    }

    #[test]
    fn a_replacement_video_does_not_inherit_pending_stream_recovery() {
        let mut opening = Opening {
            loader: unsafe { Loader::new(None, false) },
            dropping: None,
            dialog: None,
            subtitles: Vec::new(),
            initial: false,
            retrying: false,
            notice: None,
        };
        opening.retry("https://example.test/stream", &Default::default());
        opening.request(MediaSource::File("caption.srt".into()));
        assert!(opening.retrying);
        opening.request(MediaSource::File("film.mkv".into()));
        assert!(!opening.retrying);
        opening.retry("https://example.test/stream", &Default::default());
        assert!(!opening.retrying);
        opening.loader.cancel();
        assert!(opening.take_subtitles().is_empty());
    }

    #[test]
    fn clipboard_and_text_drops_only_accept_one_network_source() {
        for text in [
            "",
            "/tmp/file",
            "file:///tmp/file",
            "ftp://example.org",
            "https:///empty",
            "http://",
            "yt:short",
            "http://a\nhttp://b",
        ] {
            assert!(link(text).is_none(), "{text}");
        }
        assert_eq!(
            link("  HTTPS://example.org/Clip%20name?key=SeCrEt\n"),
            Some(MediaSource::Http(
                "https://example.org/Clip%20name?key=SeCrEt".into()
            ))
        );
        assert_eq!(
            link("yt:ab_CD-12345"),
            link("https://www.youtube.com/watch?v=ab_CD-12345")
        );
    }

    #[test]
    fn launcher_hit_regions_track_the_rendered_buttons_across_scales() {
        for (w, h, pw, ph) in [
            (320, 180, 320, 180),
            (800, 600, 1200, 900),
            (800, 600, 1600, 1200),
            (600, 1024, 751, 1280),
        ] {
            let dimensions = WindowDimensions {
                logical_width: w,
                logical_height: h,
                pixel_width: pw,
                pixel_height: ph,
            };
            let layout = LauncherLayout::new(dimensions);
            for action in [OpenAction::File, OpenAction::Paste] {
                let [left, top, right, bottom] = layout.button(action);
                for (x, y) in [(left + 1., top + 1.), (right - 1., bottom - 1.)] {
                    let x = x * w as f32 / pw as f32;
                    let y = y * h as f32 / ph as f32;
                    assert_eq!(dimensions.launcher_action(x, y), Some(action));
                    assert_eq!(up_launcher_hit(x.into(), y.into(), w, h, pw, ph), 1);
                }
            }
            assert_eq!(
                up_launcher_hit((w / 2).into(), (h / 2).into(), w, h, pw, ph),
                0
            );
        }
    }

    #[test]
    fn dialog_copies_paths_and_distinguishes_cancellation_from_selection() {
        let path = c"/videos/film with spaces.mkv";
        for (selection, expected) in [
            (std::ptr::null(), None),
            (
                path.as_ptr(),
                Some(MediaSource::File("/videos/film with spaces.mkv".into())),
            ),
        ] {
            let (sender, receiver) = mpsc::channel::<Choice>();
            let files = [selection, std::ptr::null()];
            unsafe { chosen(Box::into_raw(Box::new(sender)).cast(), files.as_ptr(), -1) };
            assert_eq!(receiver.recv().unwrap().unwrap(), expected);
        }
    }

    #[test]
    fn captions_wait_for_their_video_and_never_follow_a_superseding_request() {
        let mut opening = Opening {
            loader: unsafe { Loader::new(None, false) },
            dropping: None,
            dialog: None,
            subtitles: Vec::new(),
            initial: false,
            retrying: false,
            notice: None,
        };
        for batch in [["one.mp4", "one.srt"], ["one.srt", "one.mp4"]] {
            opening.dropping = Some(FileDrop::default());
            for path in batch {
                opening.dropped(MediaSource::File(path.into()));
                assert!(opening.take_subtitles().is_empty());
                assert!(!opening.busy());
            }
            opening.finish_drop();
            assert!(opening.busy());
            assert!(opening.take_subtitles().is_empty());
            assert_eq!(opening.subtitles, [PathBuf::from("one.srt")]);
            opening.request(MediaSource::File("two.mp4".into()));
            opening.loader.cancel();
            assert!(opening.take_subtitles().is_empty());
        }
    }
}
