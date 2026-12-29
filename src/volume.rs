//! User volume is shared across playback sessions. Keep the last audible level
//! so unmuting also works after a desktop controller sets the volume to zero.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Volume {
    level: u8,
    muted: bool,
}

impl Default for Volume {
    fn default() -> Self {
        Self {
            level: 100,
            muted: false,
        }
    }
}

impl Volume {
    pub(crate) fn percent(self) -> u8 {
        if self.muted { 0 } else { self.level }
    }

    pub(crate) fn gain(self) -> f32 {
        f32::from(self.percent()) / 100.0
    }

    pub(crate) fn set(&mut self, percent: u8) {
        self.muted = percent == 0;
        if !self.muted {
            self.level = percent.min(100);
        }
    }

    pub(crate) fn adjust(&mut self, offset: i8) {
        self.set(self.percent().saturating_add_signed(offset));
    }

    pub(crate) fn toggle(&mut self) {
        self.muted.toggle();
    }
}

#[derive(Default)]
pub(crate) struct Wheel(f32);

impl Wheel {
    pub(crate) fn delta(&mut self, lines: f32) -> i8 {
        if !lines.is_finite() {
            return 0;
        }
        let change = self.0 + lines.clamp(-20., 20.) * 5.;
        self.0 = change.fract();
        change.trunc() as i8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mute_restores_the_last_level_and_adjustments_are_bounded() {
        let mut volume = Volume::default();
        assert_eq!(volume.gain(), 1.);
        volume.set(37);
        volume.toggle();
        assert_eq!(volume.gain(), 0.);
        volume.toggle();
        assert_eq!(volume.gain(), 0.37);
        volume.set(0);
        volume.toggle();
        assert_eq!(volume.percent(), 37);
        volume.adjust(-50);
        assert_eq!(volume.percent(), 0);
        volume.adjust(5);
        assert_eq!(volume.percent(), 5);
        volume.adjust(100);
        assert_eq!(volume.percent(), 100);
    }

    #[test]
    fn fine_scrolling_accumulates_and_cancels_opposite_motion() {
        let mut wheel = Wheel::default();
        assert_eq!(wheel.delta(0.125), 0);
        assert_eq!(wheel.delta(-0.125), 0);
        assert_eq!(wheel.delta(-0.125), 0);
        assert_eq!(wheel.delta(-0.125), -1);
        assert_eq!(wheel.delta(f32::NAN), 0);
        assert_eq!(wheel.delta(-1.), -5);
    }
}
