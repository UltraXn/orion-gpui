//! Layout spacing tokens as GPUI `Pixels` values for the Cyberpunk Dark HUD.

use gpui::{Pixels, px};

/// Systematic layout spacing tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpacingTokens {
    /// Hairline / micro gap (`2px`).
    pub xxs: Pixels,
    /// Tight gap / small badge padding (`4px`).
    pub xs: Pixels,
    /// Compact gap / standard inner padding (`8px`).
    pub sm: Pixels,
    /// Medium gap / standard panel padding (`12px`).
    pub md: Pixels,
    /// Large gap / container margin (`16px`).
    pub lg: Pixels,
    /// Extra large gap / section spacing (`20px`).
    pub xl: Pixels,
    /// 2X Large gap / drawer and modal padding (`24px`).
    pub xxl: Pixels,
    /// Major section boundary spacing (`32px`).
    pub section: Pixels,
}

impl Default for SpacingTokens {
    fn default() -> Self {
        Self {
            xxs: px(2.0),
            xs: px(4.0),
            sm: px(8.0),
            md: px(12.0),
            lg: px(16.0),
            xl: px(20.0),
            xxl: px(24.0),
            section: px(32.0),
        }
    }
}
