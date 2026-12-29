//! Local subtitle files have their own timeline relative to the start of the
//! video. Seeking or changing audio must not discard their already decoded cues.
use crate::decoder::{Decoder, ffmpeg_error, ffmpeg_error_is_eof};
use crate::media::{Media, MediaTrack};
use crate::metadata::{TrackLabel, single_line_metadata};
use crate::subtitles::{DisplayedSubtitle, SubtitleContent, SubtitleCue, SubtitleTrack};
use crate::{Result, ffi};
use std::collections::VecDeque;
use std::ffi::CStr;
use std::io::Read;
use std::mem::DropGuard;
use std::path::{Path, PathBuf};
use std::ptr;
use std::thread::{self, JoinHandle};

const MAX_BYTES: u64 = 8 * 1024 * 1024;
pub(crate) const MAX_TRACKS: usize = 16;

fn demuxer(path: &Path) -> Option<&'static CStr> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "srt" => Some(c"srt"),
        "vtt" => Some(c"webvtt"),
        "ass" | "ssa" => Some(c"ass"),
        _ => None,
    }
}

pub(crate) fn supported(path: &Path) -> bool {
    demuxer(path).is_some()
}

struct Line {
    start: f64,
    end: f64,
    latest_end: f64,
    text: String,
}

pub(crate) struct ExternalTrack {
    path: PathBuf,
    lines: Vec<Line>,
    next: usize,
    last_time: f64,
    active: SubtitleTrack,
}

impl ExternalTrack {
    fn decode(path: &Path, bytes: &[u8]) -> Result<(TrackLabel, Self)> {
        let name = demuxer(path).ok_or("unsupported subtitle format")?;
        let mut format = ptr::null_mut();
        // These guards close the packet, decoder and format before the borrowed
        // byte slice can go away, including on decode errors.
        let result = unsafe {
            ffi::up_av_subtitles_open(&mut format, name.as_ptr(), bytes.as_ptr(), bytes.len())
        };
        if result < 0 {
            return Err(ffmpeg_error(result));
        }
        let format = DropGuard::new(format, |mut value| unsafe {
            ffi::up_av_format_close(&mut value)
        });
        if unsafe { ffi::up_av_stream_count(*format) } != 1
            || unsafe { ffi::up_av_stream_type(*format, 0) }
                != ffi::UpMediaType_UP_MEDIA_TYPE_SUBTITLE
        {
            return Err("expected one subtitle stream".into());
        }
        let mut label = unsafe { TrackLabel::inspect(*format, 0) };
        label.title = path
            .file_name()
            .map(|name| single_line_metadata(&name.to_string_lossy()));
        let stream = MediaTrack {
            decoder: unsafe { Decoder::open(*format, 0, None)? },
            label,
        };
        let packet = unsafe { ffi::up_av_packet_alloc() };
        if packet.is_null() {
            return Err("could not allocate subtitle packet".into());
        }
        let packet = DropGuard::new(packet, |mut value| unsafe {
            ffi::up_av_packet_free(&mut value)
        });
        let mut lines = Vec::new();
        loop {
            let code = unsafe { ffi::up_av_read_frame(*format, *packet) };
            if ffmpeg_error_is_eof(code) {
                break;
            }
            if code < 0 {
                return Err(ffmpeg_error(code));
            }
            let cue = unsafe { Media::subtitle_cue(&stream, *packet, 0, None, false)? };
            unsafe { ffi::up_av_packet_unref(*packet) };
            if let Some(SubtitleCue {
                start,
                end,
                content: SubtitleContent::Text(text),
                ..
            }) = cue
                && start.is_finite()
                && end.is_finite()
                && end > start
            {
                lines.push(Line {
                    start,
                    end,
                    latest_end: end,
                    text,
                });
            }
        }
        if lines.is_empty() {
            return Err("no timed text found".into());
        }
        lines.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut latest = f64::NEG_INFINITY;
        for line in &mut lines {
            latest = latest.max(line.end);
            line.latest_end = latest;
        }
        Ok((
            stream.label,
            Self {
                path: path.into(),
                lines,
                next: 0,
                last_time: f64::NEG_INFINITY,
                active: SubtitleTrack::default(),
            },
        ))
    }

    pub(crate) fn update(&mut self, time: f64) -> bool {
        let backwards = time < self.last_time;
        if backwards {
            self.active = SubtitleTrack::default();
            self.next = 0;
        }
        self.last_time = time;
        // A seek can land inside multiple overlapping lines.
        self.next += self.lines[self.next..].partition_point(|line| line.latest_end <= time);
        while let Some(line) = self.lines.get(self.next).filter(|line| line.start <= time) {
            if line.end > time {
                self.active.push(SubtitleCue {
                    track: 0,
                    start: line.start,
                    end: line.end,
                    content: SubtitleContent::Text(line.text.clone()),
                });
            }
            self.next += 1;
        }
        self.active.update(time) || backwards
    }

    pub(crate) fn current(&self) -> Option<DisplayedSubtitle<'_>> {
        self.active.current()
    }
}

fn load(path: &Path) -> Result<(TrackLabel, ExternalTrack)> {
    if !path.is_file() {
        return Err("expected a regular subtitle file".into());
    }
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("subtitle file exceeds 8 MiB".into());
    }
    ExternalTrack::decode(path, &bytes)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Discover,
    Show,
    Add,
}

struct Request {
    path: PathBuf,
    purpose: Purpose,
}

type Loaded = Result<Option<(TrackLabel, ExternalTrack)>>;

#[derive(Default)]
pub(crate) struct ExternalFiles {
    pub(crate) tracks: Vec<ExternalTrack>,
    pending: VecDeque<Request>,
    job: Option<(Purpose, JoinHandle<Loaded>)>,
}

impl ExternalFiles {
    pub(crate) fn new(video: Option<&Path>) -> Self {
        let mut files = Self::default();
        if let Some(video) = video.and_then(|path| std::path::absolute(path).ok()) {
            for ext in ["srt", "vtt", "ass", "ssa"] {
                files.pending.push_back(Request {
                    path: video.with_extension(ext),
                    purpose: Purpose::Discover,
                });
            }
        }
        files
    }

    pub(crate) fn request(&mut self, path: PathBuf) -> Result<()> {
        let path = std::path::absolute(path).map_err(|error| error.to_string())?;
        self.pending.retain(|other| other.path != path);
        let index = self
            .pending
            .partition_point(|request| request.purpose != Purpose::Discover);
        if index >= MAX_TRACKS {
            return Err("too many pending subtitle files".into());
        }
        self.pending.insert(
            index,
            Request {
                path,
                purpose: Purpose::Show,
            },
        );
        Ok(())
    }

    // A later track choice wins over requests still loading. Keep those
    // tracks in the list without making them visible when they arrive.
    pub(crate) fn keep_selection(&mut self) {
        if let Some((purpose @ Purpose::Show, _)) = &mut self.job {
            *purpose = Purpose::Add;
        }
        for request in &mut self.pending {
            if request.purpose == Purpose::Show {
                request.purpose = Purpose::Add;
            }
        }
    }

    // One file at a time. This worker only owns local data and FFmpeg resources
    // and never touches the renderer or any subsequent playback session.
    pub(crate) fn poll(&mut self, labels: &mut Vec<TrackLabel>) -> Result<Option<usize>> {
        if let Some((_, job)) = &self.job
            && !job.is_finished()
        {
            return Ok(None);
        }
        if let Some((purpose, job)) = self.job.take() {
            let result = job.join().map_err(|_| "subtitle worker failed")?;
            match result {
                Ok(Some((label, track))) => {
                    let offset = labels.len() - self.tracks.len();
                    let index = if let Some(index) =
                        self.tracks.iter().position(|old| old.path == track.path)
                    {
                        self.tracks[index] = track;
                        labels[offset + index] = label;
                        offset + index
                    } else {
                        if self.tracks.len() >= MAX_TRACKS {
                            return Err("too many external subtitle tracks".into());
                        }
                        self.tracks.push(track);
                        labels.push(label);
                        labels.len() - 1
                    };
                    if purpose == Purpose::Show {
                        return Ok(Some(index));
                    }
                }
                Err(error) if purpose != Purpose::Discover => return Err(error),
                Err(error) => eprintln!("warning: skipped external subtitles: {error}"),
                Ok(None) => {}
            }
        }
        if let Some(Request { path, purpose }) = self.pending.pop_front() {
            if purpose == Purpose::Discover && self.tracks.len() >= MAX_TRACKS {
                self.pending.clear();
                return Ok(None);
            }
            let job = thread::Builder::new()
                .name("open subtitles".into())
                .spawn(move || {
                    if purpose == Purpose::Discover
                        && !path.symlink_metadata().is_ok_and(|entry| entry.is_file())
                    {
                        return Ok(None);
                    }
                    load(&path).map(Some)
                })
                .map_err(|e| e.to_string())?;
            self.job = Some((purpose, job));
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn implicit_lookups_do_not_consume_the_explicit_drop_limit() {
        let mut files = ExternalFiles::new(Some(Path::new("movie.mkv")));
        for index in 0..MAX_TRACKS {
            files
                .request(format!("captions-{index}.srt").into())
                .unwrap();
        }
        assert!(files.request("overflow.srt".into()).is_err());
    }

    #[test]
    fn an_absolute_picker_path_supersedes_a_relative_sidecar_lookup() {
        let mut files = ExternalFiles::new(Some(Path::new("movie.mkv")));
        let selected = std::path::absolute("movie.srt").unwrap();
        files.request(selected).unwrap();
        assert_eq!(
            files
                .pending
                .iter()
                .filter(|item| item.path.ends_with("movie.srt"))
                .count(),
            1
        );
    }

    #[test]
    fn changing_subtitles_keeps_pending_tracks_without_selecting_them() {
        let job = thread::spawn(|| {
            ExternalTrack::decode(
                Path::new("late.srt"),
                b"1\n00:00:00,000 --> 00:00:03,000\nLate\n",
            )
            .map(Some)
        });
        let mut files = ExternalFiles {
            job: Some((Purpose::Show, job)),
            ..Default::default()
        };
        files.keep_selection();
        let mut labels = Vec::new();
        let start = std::time::Instant::now();
        while files.job.is_some() {
            assert_eq!(files.poll(&mut labels).unwrap(), None);
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(labels[0].title.as_deref(), Some("late.srt"));
        files.tracks[0].update(0.5);
        assert_eq!(text(&files.tracks[0]), Some("Late"));
    }

    #[test]
    fn explicitly_requested_subtitles_keep_drop_order_and_replace_duplicates() {
        let mut files = ExternalFiles::default();
        let mut labels = vec![TrackLabel {
            title: Some("Embedded".into()),
            language: None,
            codec: "ASS".into(),
        }];
        let dir = std::env::temp_dir().join(format!("player-subs-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let dir = DropGuard::new(dir, |dir| {
            let _ = std::fs::remove_dir_all(dir);
        });
        for name in ["one.srt", "two.srt"] {
            let path = dir.join(name);
            std::fs::write(&path, format!("1\n00:00:00,000 --> 00:00:03,000\n{name}\n")).unwrap();
            files.request(path).unwrap();
        }
        let poll = |files: &mut ExternalFiles, labels: &mut Vec<TrackLabel>| {
            let start = std::time::Instant::now();
            loop {
                if let Some(index) = files.poll(labels).unwrap() {
                    return index;
                }
                assert!(start.elapsed() < std::time::Duration::from_secs(5));
                thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        assert_eq!(poll(&mut files, &mut labels), 1);
        assert_eq!(poll(&mut files, &mut labels), 2);
        assert_eq!(labels[2].title.as_deref(), Some("two.srt"));
        let first = dir.join("one.srt");
        std::fs::write(&first, "1\n00:00:00,000 --> 00:00:03,000\nRevised\n").unwrap();
        files.request(first).unwrap();
        assert_eq!(poll(&mut files, &mut labels), 1);
        assert_eq!(labels.len(), 3);
        files.tracks[0].update(0.5);
        assert_eq!(text(&files.tracks[0]), Some("Revised"));
    }

    fn text(track: &ExternalTrack) -> Option<&str> {
        match track.current()?.content {
            SubtitleContent::Text(text) => Some(text),
            _ => None,
        }
    }

    #[test]
    fn sidecars_restore_overlapping_cues_at_seek_targets() {
        for (name, data) in [
            (
                "captions.SRT",
                "1\n00:00:01,000 --> 00:00:04,000\nOne\n\n2\n00:00:02,000 --> 00:00:03,000\nTwo\n",
            ),
            (
                "captions.vtt",
                "WEBVTT\n\n00:01.000 --> 00:04.000\nOne\n\n00:02.000 --> 00:03.000\nTwo\n",
            ),
            (
                "captions.ssa",
                "[Script Info]\nScriptType: v4.00\n[Events]\nFormat: Marked, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: Marked=0,0:00:01.00,0:00:04.00,Default,,0,0,0,,One\nDialogue: Marked=0,0:00:02.00,0:00:03.00,Default,,0,0,0,,Two\n",
            ),
            (
                "captions.ass",
                "[Script Info]\nScriptType: v4.00+\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:04.00,Default,,0,0,0,,One\nDialogue: 0,0:00:02.00,0:00:03.00,Default,,0,0,0,,Two\n",
            ),
        ] {
            let (_, mut track) = ExternalTrack::decode(Path::new(name), data.as_bytes()).unwrap();
            for (time, expected) in [
                (0.9, None),
                (2.5, Some("One\nTwo")),
                (3., Some("One")),
                (6., None),
                (2., Some("One\nTwo")),
                (0., None),
                (1., Some("One")),
            ] {
                track.update(time);
                assert_eq!(text(&track), expected, "{name} at {time}");
                assert!(!track.update(time));
            }
        }
    }

    #[test]
    fn unrelated_or_invalid_input_never_produces_a_track() {
        assert!(!supported(Path::new("movie.mp4")));
        for data in ["", "not a subtitle", "#EXTM3U\n#EXTINF:4\nfile:///dev/null"] {
            assert!(ExternalTrack::decode(Path::new("bad.srt"), data.as_bytes()).is_err());
        }
    }
}
