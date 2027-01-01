use alloc::format;
use alloc::string::String;

/// A colour as `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(u32);

impl Rgb {
    #[must_use]
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn value(self) -> u32 {
        self.0
    }

    /// Reads `#RRGGBB` or `RRGGBB`; anything else is `None`.
    #[must_use]
    pub fn parse_hex(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#').unwrap_or(text);
        // from_str_radix would also take a leading sign.
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(digits, 16).ok().map(Self)
    }

    #[must_use]
    pub fn hex(self) -> String {
        format!("#{:06X}", self.0 & 0x00FF_FFFF)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    font_family: String,
    size_pt: f32,
    bold: bool,
    italic: bool,
    text: Rgb,
    outline: Rgb,
    outline_px: f32,
    background: Rgb,
    background_opacity_percent: u8,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            font_family: String::from("Consolas"),
            size_pt: 14.0,
            bold: true,
            italic: false,
            text: Rgb(0x0000_FF00),
            outline: Rgb(0x0000_0000),
            outline_px: 2.0,
            background: Rgb(0x0000_0000),
            background_opacity_percent: 0,
        }
    }
}

impl Style {
    #[must_use]
    pub fn with_font(self, font_family: String, size_pt: f32) -> Self {
        Self {
            font_family,
            size_pt,
            ..self
        }
    }

    #[must_use]
    pub fn with_bold(self, bold: bool) -> Self {
        Self { bold, ..self }
    }

    #[must_use]
    pub fn with_italic(self, italic: bool) -> Self {
        Self { italic, ..self }
    }

    #[must_use]
    pub fn with_colours(self, text: Rgb, outline: Rgb, background: Rgb) -> Self {
        Self {
            text,
            outline,
            background,
            ..self
        }
    }

    #[must_use]
    pub fn with_outline_px(self, outline_px: f32) -> Self {
        Self { outline_px, ..self }
    }

    #[must_use]
    pub fn with_background_opacity_percent(self, background_opacity_percent: u8) -> Self {
        Self {
            background_opacity_percent,
            ..self
        }
    }

    #[must_use]
    pub fn font_family(&self) -> &str {
        &self.font_family
    }

    #[must_use]
    pub const fn size_pt(&self) -> f32 {
        self.size_pt
    }

    #[must_use]
    pub const fn is_bold(&self) -> bool {
        self.bold
    }

    #[must_use]
    pub const fn is_italic(&self) -> bool {
        self.italic
    }

    #[must_use]
    pub const fn text(&self) -> Rgb {
        self.text
    }

    #[must_use]
    pub const fn outline(&self) -> Rgb {
        self.outline
    }

    #[must_use]
    pub const fn outline_px(&self) -> f32 {
        self.outline_px
    }

    #[must_use]
    pub const fn background(&self) -> Rgb {
        self.background
    }

    #[must_use]
    pub const fn background_opacity_percent(&self) -> u8 {
        self.background_opacity_percent
    }

    /// The style with every value pulled into a range the overlay can draw, for a settings file edited by hand.
    #[must_use]
    pub fn clamped(self) -> Self {
        let defaults = Self::default();
        let family = self.font_family.trim();
        Self {
            font_family: String::from(if family.is_empty() { "Consolas" } else { family }),
            size_pt: if self.size_pt.is_nan() {
                defaults.size_pt
            } else {
                self.size_pt.clamp(6.0, 72.0)
            },
            outline_px: if self.outline_px.is_nan() {
                defaults.outline_px
            } else {
                self.outline_px.clamp(0.0, 8.0)
            },
            background_opacity_percent: self.background_opacity_percent.min(100),
            ..self
        }
    }
    /// An unlocked overlay keeps at least alpha 1: fully transparent pixels let clicks through, so it could not be
    /// dragged.
    pub fn background_alpha(&self, locked: bool) -> u8 {
        let percent = u16::from(self.background_opacity_percent.min(100));
        let alpha = u8::try_from((percent * 255 + 50) / 100).unwrap_or(u8::MAX);
        if locked { alpha } else { alpha.max(1) }
    }
}

#[cfg(test)]
mod tests;
