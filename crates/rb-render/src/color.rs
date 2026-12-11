//! Colores en formato 0x00RRGGBB (alpha ignorado en el framebuffer).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    pub const BLACK: Color = Color(0x0000_0000);
    pub const WHITE: Color = Color(0x00FF_FFFF);
    pub const RED: Color = Color(0x00FF_0000);
    pub const GREEN: Color = Color(0x0000_FF00);
    pub const BLUE: Color = Color(0x0000_00FF);
    pub const YELLOW: Color = Color(0x00FF_FF00);
    pub const GRAY: Color = Color(0x0080_8080);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Color(((r as u32) << 16) | ((g as u32) << 8) | b as u32)
    }

    pub fn from_hex(hex: &str) -> Option<Self> {
        let h = hex.trim().trim_start_matches('#');
        match h.len() {
            6 => u32::from_str_radix(h, 16).ok().map(Color),
            3 => {
                let mut expanded = String::new();
                for c in h.chars() {
                    expanded.push(c);
                    expanded.push(c);
                }
                u32::from_str_radix(&expanded, 16).ok().map(Color)
            }
            _ => None,
        }
    }

    pub fn to_hex(self) -> String {
        format!("#{:06X}", self.0 & 0x00FF_FFFF)
    }

    pub fn r(self) -> u8 {
        ((self.0 >> 16) & 0xFF) as u8
    }
    pub fn g(self) -> u8 {
        ((self.0 >> 8) & 0xFF) as u8
    }
    pub fn b(self) -> u8 {
        (self.0 & 0xFF) as u8
    }

    pub fn lerp(self, other: Color, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Color::rgb(
            mix(self.r(), other.r()),
            mix(self.g(), other.g()),
            mix(self.b(), other.b()),
        )
    }

    pub fn shade(self, factor: f32) -> Color {
        let f = factor.clamp(0.0, 4.0);
        let c = |v: u8| ((v as f32 * f).clamp(0.0, 255.0)) as u8;
        Color::rgb(c(self.r()), c(self.g()), c(self.b()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip() {
        let c = Color::from_hex("#1E90FF").unwrap();
        assert_eq!(c, Color::rgb(0x1E, 0x90, 0xFF));
        assert_eq!(c.to_hex(), "#1E90FF");
        assert_eq!(Color::from_hex("#fff"), Some(Color::WHITE));
        assert_eq!(Color::from_hex("nope"), None);
    }

    #[test]
    fn lerp_and_shade() {
        assert_eq!(
            Color::BLACK.lerp(Color::WHITE, 0.5),
            Color::rgb(128, 128, 128)
        );
        assert_eq!(Color::rgb(100, 50, 0).shade(0.0), Color::BLACK);
    }
}
