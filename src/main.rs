use cli::{CliAction, parse_cli, usage};
use std::env;
use std::path::{Path, PathBuf};

mod app;
mod artwork;
mod audio;
mod autocrop;
mod chapters;
mod cli;
mod clock;
mod config;
mod decoder;
mod deinterlace;
mod external;
#[allow(warnings, clippy::all)]
mod ffi;
mod geometry;
mod hls;
mod language;
mod loader;
mod luma;
#[cfg(target_os = "macos")]
mod macos_app;
mod media;
mod metadata;
#[cfg_attr(target_os = "macos", path = "mpris_macos.rs")]
mod mpris;
mod overlay;
mod palette;
mod pixel_font;
mod playback;
mod presentation;
mod read_ahead;
mod renderer;
mod resume;
mod source;
mod stream;
mod subtitles;
#[cfg(target_os = "linux")]
mod upscale;
mod volume;
mod window;
mod worker;
mod youtube;
mod zoom;

pub(crate) type Result<T> = std::result::Result<T, String>;

fn main() {
    let mut arguments = env::args_os();
    let program = arguments
        .next()
        .and_then(|path| PathBuf::from(path).file_name().map(|name| name.to_owned()))
        .unwrap_or_else(|| "undefined-player".into());
    let action = match parse_cli(arguments) {
        Ok(action) => action,
        Err(error) => {
            eprintln!(
                "undefined-player: {error}\n\n{}",
                usage(Path::new(&program))
            );
            std::process::exit(2);
        }
    };
    let (source, perf_log, debug) = match action {
        CliAction::Help => {
            println!("{}", usage(Path::new(&program)));
            return;
        }
        CliAction::Version => {
            println!("undefined-player {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        CliAction::Play {
            source,
            perf_log,
            debug,
        } => (Some(source), perf_log, debug),
        CliAction::Launch { perf_log, debug } => (None, perf_log, debug),
    };
    unsafe { ffi::up_av_set_debug(i32::from(debug)) };
    if let Some(source) = &source
        && source.local_path().is_some_and(|path| !path.is_file())
    {
        eprintln!(
            "undefined-player: {} is not a file",
            source.display().to_string_lossy()
        );
        std::process::exit(2);
    }

    if let Err(error) = run_player(source, perf_log) {
        eprintln!("undefined-player: {error}");
        #[cfg(target_os = "macos")]
        if macos_app::is_bundle() {
            macos_app::show_error(&error);
        }
        std::process::exit(1);
    }
}

fn run_player(source: Option<source::MediaSource>, perf_log: bool) -> Result<()> {
    // SAFETY: startup runs on the main thread before player workers are created.
    // This guard outlives every playback session and its native resources.
    let _sdl = unsafe { window::Sdl::init()? };
    #[cfg(target_os = "macos")]
    let source = match source {
        Some(source) => Some(source),
        None if macos_app::is_bundle() => match macos_app::choose_source()? {
            Some(source) => Some(source),
            None => return Ok(()),
        },
        None => None,
    };
    // SAFETY: the app, including opening and decode workers, drops before SDL.
    unsafe { app::run(source, perf_log) }
}

#[cfg(test)]
mod media_tests;
#[cfg(test)]
mod tests;
