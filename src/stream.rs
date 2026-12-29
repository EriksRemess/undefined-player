//! Network playback state owned by the event loop, independent of the demuxer.
use crate::external::ExternalFiles;
use crate::mpris::MprisCommand;
use crate::palette::Tracks;
use crate::source::MediaSource;
use std::time::{Duration, Instant};

const BUFFERING_DELAY: Duration = Duration::from_millis(300);

pub(crate) struct Stream {
    original: Option<String>,
    pub(crate) failed: bool,
    waiting: Option<Instant>,
    buffering: bool,
}

impl Stream {
    pub(crate) fn new(source: &MediaSource) -> Self {
        // A resolved stream URL can expire. Reopen the original watch link.
        let original = match source {
            MediaSource::File(_) => None,
            MediaSource::Http(url) | MediaSource::YouTube { url, .. } => Some(url.clone()),
        };
        Self {
            original,
            failed: false,
            waiting: None,
            buffering: false,
        }
    }

    pub(crate) fn network(&self) -> bool {
        self.original.is_some()
    }

    pub(crate) fn retry(&self, opening: &mut crate::app::Opening, tracks: &Tracks) {
        if self.failed
            && let Some(url) = &self.original
        {
            opening.retry(url, tracks);
        }
    }

    pub(crate) fn control(
        &self,
        opening: &mut crate::app::Opening,
        tracks: &Tracks,
        paused: &mut bool,
        command: &MprisCommand,
    ) {
        match command {
            MprisCommand::PlayPause if opening.retrying => paused.toggle(),
            MprisCommand::Play | MprisCommand::PlayPause => {
                self.retry(opening, tracks);
                if opening.retrying {
                    *paused = false;
                }
            }
            MprisCommand::Pause if opening.retrying => *paused = true,
            MprisCommand::Stop if opening.retrying => opening.cancel(),
            _ => {}
        }
    }

    pub(crate) fn update(&mut self, waiting: bool, now: Instant) -> bool {
        let visible = if waiting && !self.failed && self.network() {
            now.duration_since(*self.waiting.get_or_insert(now)) >= BUFFERING_DELAY
        } else {
            self.waiting = None;
            false
        };
        std::mem::replace(&mut self.buffering, visible) != visible
    }

    pub(crate) fn message(&self) -> Option<&'static std::ffi::CStr> {
        if self.failed {
            Some(c"STREAM STOPPED   ENTER TO RETRY")
        } else if self.buffering {
            Some(c"BUFFERING...")
        } else {
            None
        }
    }
}

pub(crate) struct Recovery {
    pub(crate) position: Option<f64>,
    pub(crate) paused: bool,
    pub(crate) looping: bool,
    pub(crate) tracks: Tracks,
    pub(crate) external: ExternalFiles,
}

impl Recovery {
    pub(crate) fn restore_subtitles(&self, tracks: &mut Tracks) {
        let old = &self.tracks;
        let embedded = old.subtitles.len() - self.external.tracks.len();
        let selected = match old.subtitle_index.checked_sub(embedded) {
            Some(index) if index < self.external.tracks.len() => {
                Some(tracks.subtitles.len() + index)
            }
            _ => old.subtitles.get(old.subtitle_index).and_then(|label| {
                label.matching_index(old.subtitle_index, tracks.subtitles.iter())
            }),
        };
        tracks
            .subtitles
            .extend_from_slice(&old.subtitles[embedded..]);
        if let Some(index) = selected {
            tracks.subtitles_visible = old.subtitles_visible;
            tracks.subtitle_index = index;
        }
    }
}

pub(crate) fn resumable(source: &MediaSource, duration: Option<f64>) -> bool {
    duration.is_some()
        && matches!(
            source,
            MediaSource::Http(_)
                | MediaSource::YouTube {
                    resume_id: Some(_),
                    ..
                }
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::TrackLabel;

    #[test]
    fn short_gaps_do_not_flash_a_buffering_message() {
        let start = Instant::now();
        let mut stream = Stream::new(&MediaSource::Http("https://example.test/clip".into()));
        assert!(!stream.update(true, start));
        assert!(!stream.update(false, start + Duration::from_millis(100)));
        let next = start + Duration::from_millis(200);
        assert!(!stream.update(true, next));
        assert!(!stream.update(true, start + BUFFERING_DELAY));
        assert!(stream.message().is_none());
        assert!(stream.update(true, next + BUFFERING_DELAY));
        assert!(stream.message().is_some());
        assert!(stream.update(false, next + BUFFERING_DELAY));
        assert!(stream.message().is_none());

        let mut file = Stream::new(&MediaSource::File("movie.mp4".into()));
        file.update(true, start);
        assert!(!file.update(true, start + BUFFERING_DELAY));
        assert!(file.message().is_none());
    }

    #[test]
    fn retries_resolve_the_watch_link_and_skip_unstable_positions() {
        let watch = "https://www.youtube.com/watch?v=abcdefghijk";
        let mut source = MediaSource::YouTube {
            url: watch.into(),
            stream: "https://example.test/signed?expires=1".into(),
            channel: None,
            title: "Test".into(),
            resume_id: None,
        };
        assert_eq!(Stream::new(&source).original.as_deref(), Some(watch));
        assert!(!resumable(&source, Some(3600.0)));
        if let MediaSource::YouTube { resume_id, .. } = &mut source {
            *resume_id = Some("abcdefghijk".into());
        }
        assert!(!resumable(&source, None));
        assert!(resumable(&source, Some(3600.0)));
    }

    fn track(lang: &str) -> TrackLabel {
        TrackLabel {
            codec: "AAC".into(),
            language: Some(lang.into()),
            title: None,
        }
    }

    #[test]
    fn refreshed_playlists_match_the_previous_track_even_when_reordered() {
        let recovery = Recovery {
            position: Some(12.0),
            paused: false,
            looping: false,
            tracks: Tracks {
                subtitles: vec![track("eng"), track("deu")],
                subtitle_index: 1,
                subtitles_visible: true,
                ..Default::default()
            },
            external: ExternalFiles::default(),
        };
        let mut fresh = Tracks {
            subtitles: vec![track("deu")],
            ..Default::default()
        };
        recovery.restore_subtitles(&mut fresh);
        assert!(fresh.subtitles_visible);
        assert_eq!(fresh.subtitle_index, 0);
        let mut missing = Tracks {
            subtitles: vec![track("eng")],
            ..Default::default()
        };
        recovery.restore_subtitles(&mut missing);
        assert!(!missing.subtitles_visible);
        let mut duplicate = Tracks {
            subtitles: vec![track("deu"), track("deu")],
            ..Default::default()
        };
        recovery.restore_subtitles(&mut duplicate);
        assert_eq!(duplicate.subtitle_index, 1);
    }
}
