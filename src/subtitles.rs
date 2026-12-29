use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) enum SubtitleContent {
    Clear,
    Text(String),
    Bitmap {
        width: i32,
        height: i32,
        pixels: Vec<u8>,
    },
}

pub(crate) struct SubtitleCue {
    pub(crate) track: usize,
    pub(crate) start: f64,
    pub(crate) end: f64,
    pub(crate) content: SubtitleContent,
}

impl SubtitleCue {
    fn timed_text(&self) -> bool {
        self.end.is_finite() && matches!(self.content, SubtitleContent::Text(_))
    }
}

pub(crate) struct DisplayedSubtitle<'a> {
    pub(crate) serial: u64,
    pub(crate) content: &'a SubtitleContent,
}

#[derive(Default)]
pub(crate) struct SubtitleTrack {
    pending: VecDeque<SubtitleCue>,
    active: Vec<SubtitleCue>,
    replaced_at: Option<f64>,
    combined: Option<SubtitleContent>,
    serial: u64,
}

impl SubtitleTrack {
    pub(crate) fn push(&mut self, cue: SubtitleCue) {
        let index = self
            .pending
            .partition_point(|other| other.start <= cue.start);
        self.pending.insert(index, cue);
    }

    pub(crate) fn current(&self) -> Option<DisplayedSubtitle<'_>> {
        let first = self.active.first()?;
        Some(DisplayedSubtitle {
            serial: self.serial,
            content: self.combined.as_ref().unwrap_or(&first.content),
        })
    }

    pub(crate) fn update(&mut self, time: f64) -> bool {
        let before = self.active.len();
        self.active.retain(|cue| cue.end > time);
        let mut changed = self.active.len() != before;
        while let Some(cue) = self.pending.pop_front_if(|cue| cue.start <= time) {
            if self.replaced_at.is_some_and(|start| cue.start < start) {
                continue;
            }
            // Only timed text can overlap. Bitmaps and open-ended subtitles
            // describe a screen that is replaced by the next event.
            if !cue.timed_text() {
                self.replaced_at = Some(cue.start);
                self.active.retain(|previous| previous.start > cue.start);
            } else if self
                .active
                .first()
                .is_some_and(|previous| !previous.timed_text())
            {
                self.active.clear();
            }
            if cue.end > time
                && !matches!(cue.content, SubtitleContent::Clear)
                && (cue.timed_text() || self.active.is_empty())
            {
                let index = self
                    .active
                    .partition_point(|other| other.start <= cue.start);
                self.active.insert(index, cue);
            }
            changed = true;
        }
        if !changed {
            return false;
        }
        self.combined = (self.active.len() > 1).then(|| {
            let mut combined = String::new();
            for cue in &self.active {
                if let SubtitleContent::Text(line) = &cue.content {
                    if !combined.is_empty() {
                        combined.push('\n');
                    }
                    combined.push_str(line);
                }
            }
            SubtitleContent::Text(combined)
        });
        // Both renderers cache the displayed texture by serial across tracks.
        static SERIAL: AtomicU64 = AtomicU64::new(1);
        self.serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DialogueFormat {
    Plain,
    Ass,
    // FFmpeg wraps other text codecs in ASS but leaves literal braces intact.
    Converted,
}

pub(crate) fn subtitle_dialogue_text(raw: &str, format: DialogueFormat) -> String {
    let ass = format != DialogueFormat::Plain;
    let dialogue = if ass {
        let trimmed = raw.trim_start();
        if trimmed.starts_with("Dialogue:") {
            trimmed.splitn(10, ',').nth(9).unwrap_or(trimmed)
        } else {
            trimmed.splitn(9, ',').nth(8).unwrap_or(trimmed)
        }
    } else {
        raw
    };
    let mut text = String::with_capacity(dialogue.len());
    let mut drawing = false;
    let mut overrides = ass;
    let mut characters = dialogue.chars();
    while let Some(character) = characters.next() {
        if character == '{'
            && overrides
            && (format == DialogueFormat::Ass || characters.as_str().starts_with('\\'))
        {
            if let Some((tags, rest)) = characters.as_str().split_once('}') {
                for tag in tags.split('\\').skip(1) {
                    if let Some(scale) = tag
                        .strip_prefix('p')
                        .and_then(|v| v.trim().parse::<i32>().ok())
                    {
                        drawing = scale > 0;
                    } else if tag.starts_with('r') {
                        drawing = false;
                    }
                }
                characters = rest.chars();
                continue;
            }
            overrides = false;
        }
        if drawing {
            continue;
        }
        match character {
            '\\' if ass => match characters.next() {
                Some('N' | 'n') => text.push('\n'),
                Some('h') => text.push(' '),
                Some(other) => {
                    text.push('\\');
                    text.push(other);
                }
                None => text.push('\\'),
            },
            '\0' => {}
            '\r' => {
                if characters.as_str().starts_with('\n') {
                    characters.next();
                }
                text.push('\n');
            }
            '\n' => text.push('\n'),
            '’' | '‘' => text.push('\''),
            '“' | '”' => text.push('"'),
            '–' | '—' => text.push('-'),
            _ if character.is_whitespace() => text.push(' '),
            _ if !character.is_control() => text.push(character),
            _ => {}
        }
    }
    text.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start: f64, end: f64, text: &str) -> SubtitleCue {
        SubtitleCue {
            track: 0,
            start,
            end,
            content: SubtitleContent::Text(text.into()),
        }
    }

    fn dialogue(track: &SubtitleTrack) -> Option<&str> {
        match track.current()?.content {
            SubtitleContent::Text(text) => Some(text),
            _ => None,
        }
    }

    #[test]
    fn overlapping_lines_expire_independently_and_refresh_the_texture() {
        let mut track = SubtitleTrack::default();
        track.push(line(0.0, 3.0, "One"));
        track.push(line(1.0, 2.0, "Two"));
        track.push(line(2.5, 4.0, "Three"));
        assert!(track.update(1.0));
        assert_eq!(dialogue(&track), Some("One\nTwo"));
        assert!(!track.update(1.5));
        assert!(track.update(2.0));
        assert_eq!(dialogue(&track), Some("One"));
        assert!(track.update(2.5));
        assert_eq!(dialogue(&track), Some("One\nThree"));
        let serial = track.current().unwrap().serial;
        assert!(track.update(3.0));
        assert_eq!(dialogue(&track), Some("Three"));
        assert_ne!(track.current().unwrap().serial, serial);
        assert!(track.update(4.0));
        assert!(track.current().is_none());
    }

    #[test]
    fn delayed_cues_join_in_display_order_without_undoing_a_clear() {
        let mut track = SubtitleTrack::default();
        track.push(line(1.0, 3.0, "Second"));
        track.update(1.1);
        track.push(line(0.5, 2.0, "First"));
        track.update(1.2);
        assert_eq!(dialogue(&track), Some("First\nSecond"));
        track.push(SubtitleCue {
            content: SubtitleContent::Clear,
            ..line(1.5, f64::INFINITY, "")
        });
        track.update(1.5);
        assert!(track.current().is_none());
        track.push(line(0.0, 4.0, "Late"));
        track.update(1.6);
        assert!(track.current().is_none());
    }

    #[test]
    fn bitmaps_and_open_ended_cues_are_replaced() {
        let mut track = SubtitleTrack::default();
        track.push(line(0.0, f64::INFINITY, "Open"));
        track.push(line(1.0, 4.0, "Replacement"));
        track.push(SubtitleCue {
            content: SubtitleContent::Bitmap {
                width: 1,
                height: 1,
                pixels: vec![255; 4],
            },
            ..line(2.0, 3.0, "")
        });
        track.update(1.0);
        assert_eq!(dialogue(&track), Some("Replacement"));
        track.update(2.5);
        assert!(matches!(
            track.current().unwrap().content,
            SubtitleContent::Bitmap { .. }
        ));
        track.update(3.0);
        assert!(track.current().is_none());
    }

    #[test]
    fn later_packet_with_earlier_display_time_is_not_blocked() {
        let mut track = SubtitleTrack::default();
        track.push(line(2.0, 3.0, "Later"));
        track.push(line(0.5, 1.0, "Earlier"));
        track.update(0.6);
        assert_eq!(dialogue(&track), Some("Earlier"));
        track.update(2.0);
        assert_eq!(dialogue(&track), Some("Later"));
    }
}
