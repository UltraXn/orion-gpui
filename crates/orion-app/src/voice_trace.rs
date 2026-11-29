//! Time-based entrance for the thin voice activity rule under the HUD header.

use std::time::{Duration, Instant};

const TRACE_DURATION: Duration = Duration::from_millis(180);

pub(super) struct VoiceTrace {
    pub(super) active: bool,
    started: Option<Instant>,
}

impl VoiceTrace {
    pub(super) fn new() -> Self {
        Self {
            active: false,
            started: None,
        }
    }

    pub(super) fn set_active(&mut self, active: bool, now: Instant, animate: bool) {
        if self.active != active {
            self.active = active;
            self.started = (active && animate).then_some(now);
        }
    }

    pub(super) fn fraction(&self, now: Instant) -> f32 {
        if !self.active {
            return 0.0;
        }
        let Some(start) = self.started else {
            return 1.0;
        };
        let t = (now.saturating_duration_since(start).as_secs_f32() / TRACE_DURATION.as_secs_f32())
            .min(1.0);
        1.0 - (1.0 - t).powi(3)
    }
}

#[cfg(windows)]
pub(super) fn animations_enabled() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    let mut enabled = 0i32;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes a BOOL to the supplied live 32-bit slot.
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && enabled != 0
    }
}

#[cfg(not(windows))]
pub(super) fn animations_enabled() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interrupted_entrance_cuts_immediately_and_stays_quiet() {
        let start = Instant::now();
        let mut trace = VoiceTrace::new();
        trace.set_active(true, start, true);
        let halfway = start + TRACE_DURATION / 2;
        assert!(trace.fraction(halfway) > 0.0 && trace.fraction(halfway) < 1.0);
        trace.set_active(false, halfway, true);
        assert_eq!(trace.fraction(halfway), 0.0);
        assert_eq!(trace.fraction(start + TRACE_DURATION), 0.0);
    }

    #[test]
    fn fresh_audio_does_not_restart_the_entrance_and_reduced_motion_settles() {
        let start = Instant::now();
        let mut trace = VoiceTrace::new();
        trace.set_active(true, start, true);
        trace.set_active(true, start + TRACE_DURATION / 2, true);
        assert_eq!(trace.fraction(start + TRACE_DURATION), 1.0);
        trace.set_active(false, start + TRACE_DURATION, false);
        trace.set_active(true, start + TRACE_DURATION, false);
        assert_eq!(trace.fraction(start + TRACE_DURATION), 1.0);
    }
}
