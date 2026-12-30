//! Command search, argument steps, and palette text layout.
use crate::metadata::TrackLabel;
use crate::window::{Action, action_shortcut};
use std::ffi::CString;

#[derive(Default)]
pub(crate) struct Tracks {
    pub(crate) audio: Vec<TrackLabel>,
    pub(crate) subtitles: Vec<TrackLabel>,
    pub(crate) audio_index: usize,
    pub(crate) subtitle_index: usize,
    pub(crate) subtitles_visible: bool,
}

impl Tracks {
    pub(crate) fn subtitle_status(&self) -> CString {
        crate::presentation::subtitle_status_text(
            self.subtitles_visible,
            self.subtitle_index,
            self.subtitles.len(),
            &self.subtitles[self.subtitle_index],
        )
    }

    fn choices(&self, audio: bool, filter: &str) -> Vec<PaletteRow> {
        let mut rows = Vec::new();
        if !audio && !self.subtitles.is_empty() && "off".starts_with(filter) {
            rows.push(PaletteRow {
                command: PaletteCommand::SubtitleTrack(None),
                label: "Off".into(),
                shortcut: if self.subtitles_visible {
                    "ENTER"
                } else {
                    "ACTIVE"
                },
            });
        }
        let tracks = if audio { &self.audio } else { &self.subtitles };
        for (index, track) in tracks.iter().enumerate() {
            let number = (index + 1).to_string();
            let mut label = number.clone();
            for detail in [
                track.language.as_deref(),
                track.title.as_deref(),
                Some(track.codec.as_str()),
            ]
            .into_iter()
            .flatten()
            {
                label.push_str(" - ");
                label.push_str(detail);
            }
            let matches = if !filter.is_empty() && filter.bytes().all(|b| b.is_ascii_digit()) {
                filter == number
            } else {
                label.to_lowercase().contains(filter)
            };
            if !matches {
                continue;
            }
            let (command, active) = if audio {
                (PaletteCommand::AudioTrack(index), index == self.audio_index)
            } else {
                (
                    PaletteCommand::SubtitleTrack(Some(index)),
                    self.subtitles_visible && index == self.subtitle_index,
                )
            };
            rows.push(PaletteRow {
                command,
                label: label.chars().take(62).collect(),
                shortcut: if active { "ACTIVE" } else { "ENTER" },
            });
        }
        if !audio && (filter.is_empty() || "load".starts_with(filter)) {
            rows.push(PaletteRow::load_subtitles());
        }
        rows
    }
}

pub(crate) struct Palette {
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) selected: usize,
    #[cfg(target_os = "linux")]
    pub(crate) upscale: crate::upscale::Mode,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PaletteSeek {
    Relative(f64),
    Absolute(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PaletteCommand {
    Action(Action),
    Seek(PaletteSeek),
    Input(&'static str),
    CornerRadius(u16),
    AudioLanguage(String),
    AudioTrack(usize),
    SubtitleTrack(Option<usize>),
    Volume(u8),
    #[cfg(target_os = "linux")]
    Upscale(crate::upscale::Mode),
    LoadSubtitles,
}

pub(crate) struct PaletteRow {
    command: PaletteCommand,
    label: String,
    shortcut: &'static str,
}

impl PaletteRow {
    fn load_subtitles() -> Self {
        Self {
            command: PaletteCommand::LoadSubtitles,
            label: "Load subtitle file...".into(),
            shortcut: "SHIFT+S",
        }
    }

    fn input(prefix: &'static str, label: &str) -> Self {
        Self {
            command: PaletteCommand::Input(prefix),
            label: label.into(),
            shortcut: "ENTER",
        }
    }

    fn seek(argument: PaletteSeek, label: String) -> Self {
        Self {
            command: PaletteCommand::Seek(argument),
            label,
            shortcut: "ENTER",
        }
    }
}

impl Palette {
    pub(crate) fn new() -> Self {
        Self {
            open: false,
            query: String::new(),
            selected: 0,
            #[cfg(target_os = "linux")]
            upscale: crate::upscale::Mode::Auto,
        }
    }

    fn seek_argument(&self) -> Option<(Action, f64, String)> {
        let mut parts = self.query.split_whitespace();
        let first = parts.next()?.to_ascii_lowercase();
        let direction = if first == "seek" {
            parts.next()?.to_ascii_lowercase()
        } else {
            first
        };
        let forward = match direction.as_str() {
            "forward" | "forwards" | "ahead" => true,
            "back" | "backward" | "backwards" => false,
            _ => return None,
        };
        let amount = parts.next()?.parse::<f64>().ok()?;
        if !amount.is_finite() || amount <= 0.0 {
            return None;
        }
        let unit = parts.next().unwrap_or("seconds").to_ascii_lowercase();
        if parts.next().is_some() {
            return None;
        }
        let multiplier = match unit.as_str() {
            "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
            "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
            _ => return None,
        };
        let seconds = amount * multiplier;
        if !seconds.is_finite() {
            return None;
        }
        let label = format!(
            "Seek {} {amount} {}",
            if forward { "forward" } else { "backward" },
            if multiplier == 60.0 {
                "minutes"
            } else {
                "seconds"
            }
        );
        Some((
            if forward {
                Action::SeekForward
            } else {
                Action::SeekBackward
            },
            seconds,
            label,
        ))
    }

    fn jump_argument(&self) -> Option<(f64, String)> {
        let mut parts = self.query.split_whitespace();
        if !parts.next()?.eq_ignore_ascii_case("jump") {
            return None;
        }
        let token = parts.next()?;
        if parts.next().is_some() {
            return None;
        }
        let fields = token.split(':').collect::<Vec<_>>();
        let seconds = match fields.as_slice() {
            [value] => value.parse::<f64>().ok()?,
            [minutes, seconds] => {
                let minutes = minutes.parse::<u64>().ok()?;
                let seconds = seconds.parse::<f64>().ok()?;
                if !(0.0..60.0).contains(&seconds) {
                    return None;
                }
                minutes as f64 * 60.0 + seconds
            }
            [hours, minutes, seconds] => {
                let hours = hours.parse::<u64>().ok()?;
                let minutes = minutes.parse::<u32>().ok()?;
                let seconds = seconds.parse::<f64>().ok()?;
                if minutes >= 60 || !(0.0..60.0).contains(&seconds) {
                    return None;
                }
                hours as f64 * 3600.0 + minutes as f64 * 60.0 + seconds
            }
            _ => return None,
        };
        if !seconds.is_finite() || seconds < 0.0 {
            return None;
        }
        Some((seconds, format!("Jump {token}")))
    }

    fn all_rows(tracks: &Tracks) -> Vec<PaletteRow> {
        let mut rows = vec![
            (Action::TogglePause, "Play / Pause"),
            (Action::Open(crate::app::OpenAction::File), "Open file..."),
            (Action::Open(crate::app::OpenAction::Paste), "Paste URL"),
            (Action::PreviousChapter, "Previous chapter"),
            (Action::NextChapter, "Next chapter"),
            (Action::ToggleFullscreen, "Toggle fullscreen"),
            (Action::ToggleInfo, "Toggle media information"),
            (Action::ToggleZoom, "Toggle fit / fill"),
            (Action::ToggleCrop, "Toggle autocrop"),
            (Action::CycleDeinterlace, "Cycle deinterlacing"),
            (Action::ToggleLoop, "Toggle looping"),
            (Action::ToggleMute, "Toggle mute"),
            #[cfg(target_os = "macos")]
            (Action::ToggleUpscale, "Toggle Apple ML upscaling"),
            #[cfg(target_os = "linux")]
            (Action::ToggleUpscale, "Toggle manual upscaling"),
        ]
        .into_iter()
        .map(|(action, label)| PaletteRow {
            shortcut: action_shortcut(&action),
            command: PaletteCommand::Action(action),
            label: label.into(),
        })
        .collect::<Vec<_>>();
        rows.insert(1, PaletteRow::input("seek ", "Seek..."));
        rows.insert(2, PaletteRow::input("jump ", "Jump to time..."));
        #[cfg(target_os = "linux")]
        rows.push(PaletteRow {
            command: PaletteCommand::Input("upscale "),
            label: "Choose upscaler...".into(),
            shortcut: "SHIFT+U",
        });
        rows.push(PaletteRow::input("corners ", "Rounded corners..."));
        rows.push(PaletteRow::input(
            "language ",
            "Preferred audio language...",
        ));
        rows.push(PaletteRow::input("volume ", "Set volume..."));
        if !tracks.audio.is_empty() {
            rows.push(PaletteRow {
                command: PaletteCommand::Input("audio "),
                label: "Choose audio track...".into(),
                shortcut: "SHIFT+A",
            });
        }
        if tracks.audio.len() > 1 {
            rows.push(PaletteRow {
                command: PaletteCommand::Action(Action::CycleAudio),
                label: "Next audio track".into(),
                shortcut: "A",
            });
        }
        rows.push(PaletteRow::load_subtitles());
        if !tracks.subtitles.is_empty() {
            rows.push(PaletteRow {
                command: PaletteCommand::Input("subtitles "),
                label: "Choose subtitle track...".into(),
                shortcut: "SHIFT+J",
            });
            rows.push(PaletteRow {
                command: PaletteCommand::Action(Action::ToggleSubtitles),
                label: "Toggle subtitles".into(),
                shortcut: "S",
            });
            rows.push(PaletteRow {
                command: PaletteCommand::Action(Action::CycleSubtitles),
                label: "Next subtitle track".into(),
                shortcut: "J",
            });
        }
        rows.push(PaletteRow {
            command: PaletteCommand::Action(Action::Quit),
            label: "Quit player".into(),
            shortcut: "Q",
        });
        rows
    }

    fn query_words(&self) -> String {
        self.query
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    }

    fn direction_step(&self) -> Option<bool> {
        let query = self.query_words();
        match query.trim_prefix("seek ") {
            "forward" | "forwards" | "ahead" => Some(true),
            "back" | "backward" | "backwards" => Some(false),
            _ => None,
        }
    }

    pub(crate) fn rows(&self, tracks: &Tracks) -> Vec<PaletteRow> {
        let query = self.query_words();
        let (command, argument) = query.split_once(' ').unwrap_or((&query, ""));
        match command {
            "audio" | "subtitles" | "subtitle" => {
                let choices = tracks.choices(command == "audio", argument);
                if argument.is_empty() || !choices.is_empty() {
                    return choices;
                }
            }
            #[cfg(target_os = "linux")]
            "upscale" | "upscaler" | "upscaling" => {
                return crate::upscale::Mode::ALL
                    .into_iter()
                    .filter(|mode| {
                        let label = mode.label().to_ascii_lowercase();
                        argument.split_whitespace().all(|word| label.contains(word))
                    })
                    .map(|mode| PaletteRow {
                        command: PaletteCommand::Upscale(mode),
                        label: mode.label().into(),
                        shortcut: if mode == self.upscale {
                            "ACTIVE"
                        } else {
                            "ENTER"
                        },
                    })
                    .collect();
            }
            "volume" => {
                let levels = if argument.is_empty() {
                    vec![25, 50, 75, 100, 0]
                } else {
                    argument
                        .trim_suffix('%')
                        .parse::<u8>()
                        .ok()
                        .filter(|level| *level <= 100)
                        .into_iter()
                        .collect()
                };
                return levels
                    .into_iter()
                    .map(|level| PaletteRow {
                        command: PaletteCommand::Volume(level),
                        label: format!("{level}%"),
                        shortcut: "ENTER",
                    })
                    .collect();
            }
            _ => {}
        }
        if query == "language" {
            return vec![
                PaletteRow {
                    command: PaletteCommand::AudioLanguage("en-US".into()),
                    label: "English (US)".into(),
                    shortcut: "ENTER",
                },
                PaletteRow {
                    command: PaletteCommand::AudioLanguage("auto".into()),
                    label: "Auto (default track)".into(),
                    shortcut: "ENTER",
                },
                PaletteRow::input("language custom ", "Enter language code..."),
            ];
        }
        if let Some(value) = query.strip_prefix("language ") {
            let value = value.trim_prefix("custom ");
            return crate::language::parse_preference(value)
                .ok()
                .into_iter()
                .map(|language| PaletteRow {
                    label: format!("Prefer audio: {language}"),
                    command: PaletteCommand::AudioLanguage(language),
                    shortcut: "ENTER",
                })
                .collect();
        }
        if query == "corners" || query.starts_with("corners ") {
            let values = if query == "corners" {
                vec![0, 15]
            } else {
                let value = query
                    .strip_prefix("corners ")
                    .expect("corner argument branch has a prefix");
                let value = value.trim_prefix("custom ");
                crate::config::parse_radius(value)
                    .ok()
                    .into_iter()
                    .collect()
            };
            let mut rows: Vec<_> = values
                .into_iter()
                .map(|radius| PaletteRow {
                    command: PaletteCommand::CornerRadius(radius),
                    label: if radius == 0 {
                        "Off (square corners)".into()
                    } else {
                        format!("{radius} pixels")
                    },
                    shortcut: "ENTER",
                })
                .collect();
            if query == "corners" {
                rows.push(PaletteRow::input(
                    "corners custom ",
                    "Enter custom radius...",
                ));
            }
            return rows;
        }
        // Parsed commands are matches without applying the label search again.
        if let Some((action, amount, label)) = self.seek_argument() {
            let offset = if action == Action::SeekForward {
                amount
            } else {
                -amount
            };
            let amount_label = label
                .splitn(3, ' ')
                .nth(2)
                .expect("seek label contains command, direction, and amount")
                .to_owned();
            return vec![PaletteRow::seek(
                PaletteSeek::Relative(offset),
                amount_label,
            )];
        }
        if let Some((position, label)) = self.jump_argument() {
            let time = label
                .strip_prefix("Jump ")
                .expect("jump parser supplies the label prefix");
            let label = if time.contains(':') {
                time.into()
            } else {
                format!("{time} seconds")
            };
            return vec![PaletteRow::seek(PaletteSeek::Absolute(position), label)];
        }
        if let Some(forward) = self.direction_step() {
            return [10, 30, 60, 120]
                .into_iter()
                .map(|seconds| {
                    PaletteRow::seek(
                        PaletteSeek::Relative(if forward {
                            seconds as f64
                        } else {
                            -(seconds as f64)
                        }),
                        format!("{seconds} seconds"),
                    )
                })
                .collect();
        }
        let query = self.query_words();
        if query == "jump" {
            return Vec::new();
        }
        if query.starts_with("seek") {
            return [("seek forward ", "Forward"), ("seek backward ", "Backward")]
                .into_iter()
                .filter(|(prefix, _)| prefix.trim().contains(&query))
                .map(|(prefix, label)| PaletteRow::input(prefix, label))
                .collect();
        }
        Self::all_rows(tracks)
            .into_iter()
            .filter(|row| row.label.to_lowercase().contains(&query))
            .collect()
    }

    fn selected_action(&self, tracks: &Tracks) -> Option<PaletteCommand> {
        let rows = self.rows(tracks);
        rows.get(self.selected.min(rows.len().saturating_sub(1)))
            .map(|row| row.command.clone())
    }

    pub(crate) fn activate(&mut self, tracks: &Tracks) -> Option<PaletteCommand> {
        match self.selected_action(tracks)? {
            PaletteCommand::Input(prefix) => {
                self.query = prefix.into();
                self.selected = 0;
                #[cfg(target_os = "linux")]
                if prefix == "upscale " {
                    self.selected = self.upscale as usize;
                }
                None
            }
            command => Some(command),
        }
    }

    pub(crate) fn display(&mut self, tracks: &Tracks) -> CString {
        let rows = self.rows(tracks);
        let stable_width = Self::all_rows(tracks)
            .iter()
            .map(|row| row.label.chars().count() + row.shortcut.len() + 6)
            .max()
            .unwrap_or(0);
        let query = self.query_words();
        let command = query.split_whitespace().next().unwrap_or("");
        let hint = if command == "volume" {
            Some("ENTER A PERCENTAGE FROM 0 TO 100")
        } else if cfg!(target_os = "linux")
            && matches!(command, "upscale" | "upscaler" | "upscaling")
            && !rows.is_empty()
        {
            Some("SHIFT+UP/DOWN ADJUSTS FSR AND NIS SHARPNESS")
        } else if rows.iter().any(|row| {
            matches!(
                row.command,
                PaletteCommand::AudioTrack(_) | PaletteCommand::SubtitleTrack(_)
            )
        }) {
            Some("CHOOSE BY NUMBER, LANGUAGE OR NAME")
        } else if command == "language" {
            Some("LANGUAGE CODE: en_US, eng, pt-BR, OR auto")
        } else if query == "corners" {
            Some("CHOOSE OFF, 15 PX, OR A CUSTOM RADIUS")
        } else if command == "corners" {
            Some("ENTER A WHOLE NUMBER FROM 0 TO 32")
        } else if command == "jump" && self.jump_argument().is_none() {
            Some("ENTER TIME: jump 123 OR jump 2:03")
        } else if self.direction_step().is_some() {
            Some("CHOOSE SECONDS OR TYPE AN AMOUNT")
        } else if command == "seek" && self.seek_argument().is_none() {
            Some("CHOOSE FORWARD OR BACKWARD")
        } else {
            None
        };
        let mut text = format!("COMMAND PALETTE  > {}\n", self.query);
        if let Some(hint) = hint {
            text.push_str(hint);
            text.push('\n');
        }
        if rows.is_empty() {
            if hint.is_none() {
                text.push_str("NO MATCHES");
            }
            return CString::new(text).expect("palette text contains no NUL bytes");
        }
        self.selected = self.selected.min(rows.len() - 1);
        // The overlay fits seven lines including the query and optional hint.
        let visible = if hint.is_some() { 5 } else { 6 };
        let start = self
            .selected
            .saturating_sub(2)
            .min(rows.len().saturating_sub(visible));
        for (index, row) in rows.iter().enumerate().skip(start).take(visible) {
            text.push_str(if index == self.selected { "> " } else { "  " });
            text.push_str(&row.label);
            text.push_str("  [");
            text.push_str(row.shortcut);
            text.push(']');
            let row_width = row.label.chars().count() + row.shortcut.len() + 6;
            text.push_str(&" ".repeat(stable_width.saturating_sub(row_width)));
            text.push('\n');
        }
        CString::new(text).expect("palette text contains no NUL bytes")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn upscaler_choices_keep_their_identity_when_filtered() {
        use crate::upscale::Mode;
        let tracks = Tracks::default();
        let mut palette = Palette::new();
        palette.upscale = Mode::Spline36;
        palette.query = "choose upscale".into();
        assert_eq!(palette.activate(&tracks), None);
        assert_eq!(
            palette.activate(&tracks),
            Some(PaletteCommand::Upscale(Mode::Spline36))
        );
        for (argument, mode) in [
            ("line art", Mode::Sharp),
            ("fsr", Mode::Fsr),
            ("NVIDIA", Mode::Nis),
            ("deblock", Mode::NisDeblock),
            ("nis deblock", Mode::NisDeblock),
            ("AUTO", Mode::Auto),
            ("lanczos", Mode::Lanczos),
            ("bilinear", Mode::Bilinear),
            ("pixel", Mode::Nearest),
        ] {
            palette.query = format!("upscale {argument}");
            assert_eq!(
                palette.activate(&tracks),
                Some(PaletteCommand::Upscale(mode))
            );
        }
        palette.query = "upscale xyz".into();
        assert_eq!(palette.activate(&tracks), None);
    }

    #[test]
    fn track_filters_do_not_hide_existing_palette_commands() {
        let tracks = Tracks::default();
        let mut palette = Palette::new();
        palette.query = "audio language".into();
        assert_eq!(
            palette.selected_action(&tracks),
            Some(PaletteCommand::Input("language "))
        );
    }

    #[test]
    fn track_search_keeps_source_indices_and_supports_off() {
        let label = |title: &str| TrackLabel {
            codec: "AAC".into(),
            language: Some("lav".into()),
            title: Some(title.into()),
        };
        let tracks = Tracks {
            audio: vec![label("Main"), label("Commentary")],
            subtitles: vec![label("Captions"), label("Signs")],
            ..Default::default()
        };
        let mut palette = Palette::new();
        for (query, expected) in [
            ("audio commentary", Some(PaletteCommand::AudioTrack(1))),
            ("audio 1", Some(PaletteCommand::AudioTrack(0))),
            ("audio 0", None),
            ("subtitles off", Some(PaletteCommand::SubtitleTrack(None))),
            (
                "subtitles signs",
                Some(PaletteCommand::SubtitleTrack(Some(1))),
            ),
            ("subtitles 3", None),
            ("volume 37%", Some(PaletteCommand::Volume(37))),
            ("volume 0", Some(PaletteCommand::Volume(0))),
            ("volume 101", None),
            ("volume -2", None),
        ] {
            palette.query = query.into();
            assert_eq!(palette.activate(&tracks), expected, "{query}");
        }
        palette.query = "audio lav".into();
        assert_eq!(palette.rows(&tracks).len(), 2);
    }

    #[test]
    fn typed_commands_keep_their_arguments_and_ignore_display_normalization() {
        for (query, expected) in [
            ("seek forward 1", PaletteSeek::Relative(1.0)),
            ("seek forward 30 secs", PaletteSeek::Relative(30.0)),
            ("seek backward 2 mins", PaletteSeek::Relative(-120.0)),
            ("seek backwards 2 mins", PaletteSeek::Relative(-120.0)),
            ("seek ahead 30", PaletteSeek::Relative(30.0)),
            ("back 5", PaletteSeek::Relative(-5.0)),
            ("seek forward 10.0", PaletteSeek::Relative(10.0)),
            ("jump  123", PaletteSeek::Absolute(123.0)),
            ("  JUMP 2:30  ", PaletteSeek::Absolute(150.0)),
            ("jump 1:02:03.5", PaletteSeek::Absolute(3723.5)),
        ] {
            let mut palette = Palette::new();
            palette.query = query.into();
            assert_eq!(palette.rows(&Tracks::default()).len(), 1, "{query}");
            assert_eq!(
                palette.selected_action(&Tracks::default()),
                Some(PaletteCommand::Seek(expected)),
                "{query}"
            );
            assert!(
                !palette
                    .display(&Tracks::default())
                    .to_string_lossy()
                    .contains("NO MATCHES"),
                "{query}"
            );
        }
    }

    #[test]
    fn malformed_times_and_amounts_cannot_execute() {
        for query in [
            "jump",
            "jump 1:-30",
            "jump 1:60",
            "jump 1:60:00",
            "jump -1",
            "jump NaN",
            "jump inf",
            "jump 1:NaN",
            "seek forward 0",
            "seek back -10",
            "seek forward NaN",
            "seek forward 10 bananas",
        ] {
            let mut palette = Palette::new();
            palette.query = query.into();
            assert!(
                palette.selected_action(&Tracks::default()).is_none(),
                "{query}"
            );
        }
    }

    #[test]
    fn argument_commands_advance_through_steps_before_execution() {
        let mut palette = Palette::new();
        palette.query = "seek".into();
        assert_eq!(
            palette
                .rows(&Tracks::default())
                .iter()
                .map(|row| row.label.as_str())
                .collect::<Vec<_>>(),
            ["Forward", "Backward"]
        );
        palette.selected = 1;
        assert_eq!(palette.activate(&Tracks::default()), None);
        assert_eq!(palette.query, "seek backward ");
        assert_eq!(
            palette
                .rows(&Tracks::default())
                .iter()
                .map(|row| row.label.as_str())
                .collect::<Vec<_>>(),
            ["10 seconds", "30 seconds", "60 seconds", "120 seconds"]
        );
        palette.selected = 1;
        assert_eq!(
            palette.activate(&Tracks::default()),
            Some(PaletteCommand::Seek(PaletteSeek::Relative(-30.0)))
        );
        palette.query = "seek forward 2.5".into();
        palette.selected = 0;
        assert_eq!(
            palette.activate(&Tracks::default()),
            Some(PaletteCommand::Seek(PaletteSeek::Relative(2.5)))
        );

        palette.query = "jum".into();
        assert_eq!(palette.activate(&Tracks::default()), None);
        assert_eq!(palette.query, "jump ");
        assert_eq!(palette.activate(&Tracks::default()), None);
        palette.query.push_str("2:30");
        assert_eq!(
            palette.activate(&Tracks::default()),
            Some(PaletteCommand::Seek(PaletteSeek::Absolute(150.0)))
        );
    }

    #[test]
    fn navigating_keeps_width_and_selection_consistent() {
        let mut palette = Palette::new();
        let rows = palette.rows(&Tracks::default());
        let mut widths = Vec::new();
        for selected in 0..rows.len() {
            palette.selected = selected;
            widths.push(
                palette
                    .display(&Tracks::default())
                    .to_string_lossy()
                    .lines()
                    .map(|line| line.chars().count())
                    .max()
                    .unwrap(),
            );
        }
        assert!(widths.iter().all(|width| *width == widths[0]));
        palette.selected = rows.len();
        let before = palette.selected_action(&Tracks::default());
        palette.display(&Tracks::default());
        assert_eq!(before, palette.selected_action(&Tracks::default()));
    }
}
