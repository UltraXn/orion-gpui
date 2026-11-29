use gpui::{
    App, Application, Bounds, Context, PathBuilder, Render, Window, WindowBounds, WindowOptions,
    canvas, div, point, prelude::*, px, quad, rgb, size,
};

pub const SMOKE_BG_COLOR: u32 = 0x0b0f14;
pub const SMOKE_CYAN_ACCENT: u32 = 0x00e5ff;
pub const SMOKE_BORDER_COLOR: u32 = 0x1f2937;
pub const SMOKE_DEFAULT_WIDTH: f32 = 320.0;
pub const SMOKE_DEFAULT_HEIGHT: f32 = 180.0;

pub struct SmokeView;

impl Render for SmokeView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(SMOKE_BG_COLOR)).child(
            canvas(
                |_bounds, _window, _cx| {},
                |bounds, _, window, _cx| {
                    window.paint_quad(quad(
                        bounds,
                        px(8.0),
                        rgb(SMOKE_CYAN_ACCENT),
                        px(1.0),
                        rgb(SMOKE_BORDER_COLOR),
                        Default::default(),
                    ));

                    let mut builder = PathBuilder::stroke(px(2.0));
                    builder.move_to(point(bounds.origin.x, bounds.origin.y));
                    builder.line_to(point(
                        bounds.origin.x + bounds.size.width,
                        bounds.origin.y + bounds.size.height,
                    ));
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, rgb(SMOKE_CYAN_ACCENT));
                    }
                },
            )
            .size_full(),
        )
    }
}

fn main() {
    Application::new().run(|cx: &mut App| {
        let bounds = Bounds::centered(
            None,
            size(px(SMOKE_DEFAULT_WIDTH), px(SMOKE_DEFAULT_HEIGHT)),
            cx,
        );
        let _ = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_window, cx| cx.new(|_| SmokeView),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_smoke_palette_constants() {
        assert_eq!(SMOKE_BG_COLOR, 0x0b0f14);
        assert_eq!(SMOKE_CYAN_ACCENT, 0x00e5ff);
        assert_eq!(SMOKE_BORDER_COLOR, 0x1f2937);
        const { assert!(SMOKE_DEFAULT_WIDTH > 0.0) };
        const { assert!(SMOKE_DEFAULT_HEIGHT > 0.0) };
    }

    #[test]
    fn test_gpui_path_builder_headless() {
        let mut builder = PathBuilder::stroke(px(2.0));
        builder.move_to(point(px(0.0), px(0.0)));
        builder.line_to(point(px(100.0), px(100.0)));
        let path_result = builder.build();
        assert!(
            path_result.is_ok(),
            "PathBuilder should build path successfully in headless test"
        );
    }

    #[test]
    fn test_gpui_quad_instantiation() {
        let origin = point(px(10.0), px(10.0));
        let sz = size(px(200.0), px(100.0));
        let bounds = Bounds::new(origin, sz);

        let q = quad(
            bounds,
            px(4.0),
            rgb(SMOKE_CYAN_ACCENT),
            px(1.0),
            rgb(SMOKE_BORDER_COLOR),
            Default::default(),
        );

        assert_eq!(q.bounds, bounds);
    }
}
