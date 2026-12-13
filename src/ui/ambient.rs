use rune::tok::motion;
use rune::{Color, El, el};

pub fn glow_backdrop(ambient: Option<[f32; 3]>, width: f32, height: f32, enabled: bool, dark: bool) -> El {
    if !enabled || !dark {
        return el().key("ambient-off").size(0.0, 0.0).a11y_hidden();
    }
    let [r, g, b] = ambient.unwrap_or([0.14, 0.14, 0.18]);
    let boost = |c: f32| (c * 1.35).clamp(0.0, 1.0);
    let c0 = Color::srgba_u8(
        (boost(r) * 255.0) as u8,
        (boost(g) * 255.0) as u8,
        (boost(b) * 255.0) as u8,
        120,
    );
    let c1 = Color::srgba_u8(
        (r * 255.0) as u8,
        (g * 255.0) as u8,
        (b * 255.0) as u8,
        45,
    );
    el().key("ambient-glow")
        .absolute(-48.0, -32.0)
        .size(width + 96.0, height + 64.0)
        .radius(48.0)
        .radial_gradient(
            [0.5, 0.5],
            (width.max(height) * 0.65).max(360.0),
            [(0.0, c0), (0.65, c1), (1.0, Color::TRANSPARENT)],
        )
        .motion(motion::CALM)
        .a11y_hidden()
}
