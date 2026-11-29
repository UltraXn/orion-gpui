//! Geometric concentric radii calculation per the Better Design System standard.

use gpui::{Pixels, px};

/// Radii scale for the Cyberpunk HUD.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadiiTokens {
    pub sm: Pixels,
    pub md: Pixels,
    pub lg: Pixels,
    pub xl: Pixels,
    pub full: Pixels,
}

impl Default for RadiiTokens {
    fn default() -> Self {
        Self {
            sm: px(4.0),
            md: px(8.0),
            lg: px(12.0),
            xl: px(16.0),
            full: px(9999.0),
        }
    }
}

/// Computes the exact concentric outer radius given the inner element's radius
/// and the container padding:
///
/// $$\mathbf{R_{\text{exterior}} = R_{\text{interior}} + \text{Padding}}$$
///
/// If the inner element reaches the border (`padding == 0.0`), `R_outer == R_inner`.
#[inline]
pub fn concentric_outer_radius(inner_radius: f32, padding: f32) -> f32 {
    inner_radius + padding.max(0.0)
}

/// Computes the inner radius given the outer container radius and container padding:
///
/// $$\mathbf{R_{\text{interior}} = (R_{\text{exterior}} - \text{Padding})^{+}}$$
#[inline]
pub fn concentric_inner_radius(outer_radius: f32, padding: f32) -> f32 {
    (outer_radius - padding.max(0.0)).max(0.0)
}

/// Computes the concentric outer radius as GPUI `Pixels`.
#[inline]
pub fn concentric_outer_px(inner_radius: Pixels, padding: Pixels) -> Pixels {
    let zero = px(0.0);
    let pad = if padding > zero { padding } else { zero };
    inner_radius + pad
}

/// Computes the concentric inner radius as GPUI `Pixels`.
#[inline]
pub fn concentric_inner_px(outer_radius: Pixels, padding: Pixels) -> Pixels {
    let zero = px(0.0);
    let pad = if padding > zero { padding } else { zero };
    if outer_radius > pad {
        outer_radius - pad
    } else {
        zero
    }
}
