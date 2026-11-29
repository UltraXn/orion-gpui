//! Pure bento grid layout math for OrionXn HUD v2 (`canon-violet-v2`).
//!
//! At 1440Ã—900 logical pixels:
//! - Top bar: `52 px`
//! - Footer: `30 px`
//! - Left column: `1000 px` (Voice `268 px` / Telemetry `196 px` / Bottom `354 px`)
//! - Bottom-left split: Transcript `700 px` / Mood `300 px`
//! - Right column: `440 px`

/// Computed pixel dimensions for every bento zone of the HUD window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudLayoutV2 {
    pub topbar_h: f32,
    pub footer_h: f32,
    pub left_w: f32,
    pub right_w: f32,
    pub voice_h: f32,
    pub telemetry_h: f32,
    pub bottom_h: f32,
    pub transcript_w: f32,
    pub mood_w: f32,
}

pub const TOPBAR_HEIGHT_PX: f32 = 52.0;
pub const FOOTER_HEIGHT_PX: f32 = 30.0;
pub const RIGHT_COLUMN_WIDTH_PX: f32 = 440.0;
pub const VOICE_ROW_HEIGHT_PX: f32 = 268.0;
pub const TELEMETRY_ROW_HEIGHT_PX: f32 = 196.0;
pub const MOOD_COLUMN_WIDTH_PX: f32 = 300.0;

/// Computes non-overlapping, non-negative bento layout metrics for `(width, height)`.
pub fn hud_layout_v2(width: f32, height: f32) -> HudLayoutV2 {
    let w = if width.is_finite() && width > 0.0 {
        width
    } else {
        0.0
    };
    let h = if height.is_finite() && height > 0.0 {
        height
    } else {
        0.0
    };

    let topbar_h = TOPBAR_HEIGHT_PX.min(h);
    let footer_h = FOOTER_HEIGHT_PX.min((h - topbar_h).max(0.0));
    let body_h = (h - topbar_h - footer_h).max(0.0);

    // Right column stays 440 px on >= 1220 px viewports, shrinking gracefully on smaller widths.
    let right_w = if w >= 1220.0 {
        RIGHT_COLUMN_WIDTH_PX
    } else {
        (w * 0.36).clamp(0.0, RIGHT_COLUMN_WIDTH_PX)
    };
    let left_w = (w - right_w).max(0.0);

    // Left vertical rows: 268 / 196 / remainder (354 at 1440Ã—900); scale down if body_h is tight.
    let compact_scale = (body_h / (VOICE_ROW_HEIGHT_PX + TELEMETRY_ROW_HEIGHT_PX + 180.0)).min(1.0);
    let voice_h = VOICE_ROW_HEIGHT_PX * compact_scale;
    let telemetry_h = TELEMETRY_ROW_HEIGHT_PX * compact_scale;
    let bottom_h = (body_h - voice_h - telemetry_h).max(0.0);

    // Bottom-left split: Mood stays 300 px when left_w >= 700, shrinking gracefully below.
    let mood_w = if left_w >= 700.0 {
        MOOD_COLUMN_WIDTH_PX
    } else {
        (left_w * 0.42).clamp(0.0, MOOD_COLUMN_WIDTH_PX)
    };
    let transcript_w = (left_w - mood_w).max(0.0);

    HudLayoutV2 {
        topbar_h,
        footer_h,
        left_w,
        right_w,
        voice_h,
        telemetry_h,
        bottom_h,
        transcript_w,
        mood_w,
    }
}

#[cfg(test)]
mod resize_tests {
    use super::*;

    #[test]
    fn resizing_across_compact_boundary_keeps_voice_row_stable() {
        let before = hud_layout_v2(900.0, 725.0);
        let after = hud_layout_v2(900.0, 726.0);
        assert!((before.voice_h - after.voice_h).abs() <= 1.0);
        for height in [82.25, 240.0, 425.5, 725.0, 726.0] {
            let l = hud_layout_v2(800.0, height);
            let rows = l.topbar_h + l.voice_h + l.telemetry_h + l.bottom_h + l.footer_h;
            assert!((rows - height).abs() <= 0.001);
            assert!((l.left_w + l.right_w - 800.0).abs() <= 0.001);
        }
    }
}
