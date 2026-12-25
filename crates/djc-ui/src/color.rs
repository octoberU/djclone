/// Straight-alpha sRGB color. Components above 1 are allowed and feed the bloom.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// `0xRRGGBB`
pub const fn rgb(hex: u32) -> Color {
    Color {
        r: (hex >> 16 & 255) as f32 / 255.0,
        g: (hex >> 8 & 255) as f32 / 255.0,
        b: (hex & 255) as f32 / 255.0,
        a: 1.0,
    }
}
pub const fn rgba(hex: u32, a: f32) -> Color {
    let c = rgb(hex);
    Color { a, ..c }
}

impl Color {
    pub const WHITE: Self = rgb(0xffffff);
    pub const BLACK: Self = rgb(0);
    pub const CLEAR: Self = rgba(0, 0.0);

    pub fn fade(self, a: f32) -> Self {
        Self { a: self.a * a, ..self }
    }
    /// Scales the brightness, not the alpha.
    pub fn scale(self, k: f32) -> Self {
        Self { r: self.r * k, g: self.g * k, b: self.b * k, a: self.a }
    }
    pub fn mix(self, to: Self, t: f32) -> Self {
        let l = |a: f32, b: f32| a + (b - a) * t;
        Self { r: l(self.r, to.r), g: l(self.g, to.g), b: l(self.b, to.b), a: l(self.a, to.a) }
    }
    pub fn array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }
}
