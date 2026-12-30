//! Linux upscaling choices, shared by every video in the current window.
// Keep the discriminants in sync with UpUpscaler in native/video_renderer.h.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub(crate) enum Mode {
    #[default]
    Auto,
    Sharp,
    Fsr,
    Nis,
    NisDeblock,
    Lanczos,
    Spline36,
    Bilinear,
    Nearest,
}

impl Mode {
    pub(crate) const ALL: [Self; 9] = [
        Self::Auto,
        Self::Sharp,
        Self::Fsr,
        Self::Nis,
        Self::NisDeblock,
        Self::Lanczos,
        Self::Spline36,
        Self::Bilinear,
        Self::Nearest,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Sharp => "Sharp - line art",
            Self::Fsr => "FSR 1 - AMD FidelityFX",
            Self::Nis => "NIS - NVIDIA Image Scaling",
            Self::NisDeblock => "NIS + Deblock",
            Self::Lanczos => "Lanczos - crisp",
            Self::Spline36 => "Spline36 - balanced",
            Self::Bilinear => "Bilinear - fast",
            Self::Nearest => "Nearest - pixel art",
        }
    }
}

pub(crate) struct Selection {
    pub(crate) current: Mode,
    manual: Mode,
    fsr_sharpness: u8,
    nis_sharpness: u8,
}

impl Default for Selection {
    fn default() -> Self {
        Self {
            current: Mode::Auto,
            manual: Mode::Sharp,
            fsr_sharpness: 50,
            nis_sharpness: 50,
        }
    }
}

impl Selection {
    pub(crate) fn toggle_target(&self) -> Mode {
        if self.current == Mode::Auto {
            self.manual
        } else {
            Mode::Auto
        }
    }

    pub(crate) fn select(&mut self, mode: Mode) {
        self.current = mode;
        if mode != Mode::Auto {
            self.manual = mode;
        }
    }

    pub(crate) fn sharpness(&self) -> Option<u8> {
        match self.current {
            Mode::Fsr => Some(self.fsr_sharpness),
            Mode::Nis | Mode::NisDeblock => Some(self.nis_sharpness),
            _ => None,
        }
    }

    pub(crate) fn adjust_sharpness(&mut self, delta: i8) -> bool {
        let value = match self.current {
            Mode::Fsr => &mut self.fsr_sharpness,
            Mode::Nis | Mode::NisDeblock => &mut self.nis_sharpness,
            _ => return false,
        };
        *value = value.saturating_add_signed(delta).min(100);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharpness_is_bounded_and_remembered_per_upscaler() {
        let mut selection = Selection::default();
        assert!(!selection.adjust_sharpness(5));
        selection.select(Mode::Fsr);
        assert!(selection.adjust_sharpness(5));
        assert_eq!(selection.sharpness(), Some(55));
        selection.select(Mode::Nis);
        assert_eq!(selection.sharpness(), Some(50));
        selection.adjust_sharpness(-60);
        assert_eq!(selection.sharpness(), Some(0));
        selection.select(Mode::NisDeblock);
        assert_eq!(selection.sharpness(), Some(0));
        selection.adjust_sharpness(105);
        selection.select(Mode::Auto);
        assert_eq!(selection.sharpness(), None);
        selection.select(selection.toggle_target());
        assert_eq!(selection.current, Mode::NisDeblock);
        assert_eq!(selection.sharpness(), Some(100));
        selection.select(Mode::Nis);
        assert_eq!(selection.sharpness(), Some(100));
        selection.select(Mode::Fsr);
        assert_eq!(selection.sharpness(), Some(55));
    }

    #[test]
    fn comparing_to_auto_keeps_the_last_manual_choice() {
        let mut selection = Selection::default();
        assert_eq!(selection.current, Mode::Auto);
        assert_eq!(selection.toggle_target(), Mode::Sharp);
        for mode in Mode::ALL.into_iter().skip(1) {
            selection.select(mode);
            assert_eq!(selection.toggle_target(), Mode::Auto);
            selection.select(Mode::Auto);
            assert_eq!(selection.toggle_target(), mode);
        }
    }
}
