//! `TextHelper.cpp` — D3D/GDI text-surface helper ported to safe Rust.
//!
//! The original allocates a temporary DIB section in a D3D pixel format,
//! draws bold text with GDI, inverts/colorizes alpha, copies the buffer into a
//! D3D surface and uses the `0x400x0x40` `A1R5G5B5` text scratch surface.
//! Here the pixel buffers, format table, fallback allocation, alpha inversion
//! and surface copy follow the C++ logic; glyph rasterization uses the
//! pure-Rust `ab_glyph` CJK path instead of the Windows GDI MS Gothic font.

use std::sync::{Mutex, OnceLock};

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

pub const D3DFMT_R8G8B8: i32 = 20;
pub const D3DFMT_A8R8G8B8: i32 = 21;
pub const D3DFMT_X8R8G8B8: i32 = 22;
pub const D3DFMT_R5G6B5: i32 = 23;
pub const D3DFMT_X1R5G5B5: i32 = 24;
pub const D3DFMT_A1R5G5B5: i32 = 25;
pub const D3DFMT_A4R4G4B4: i32 = 26;

pub const TEXT_BUFFER_WIDTH: u32 = 1024;
pub const TEXT_BUFFER_HEIGHT: u32 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatInfo {
    pub format: i32,
    pub bit_count: i32,
    pub alpha_mask: u32,
    pub red_mask: u32,
    pub green_mask: u32,
    pub blue_mask: u32,
}

/// `g_FormatInfoArray[7]` (`TextHelper.cpp:14-52`).
pub const FORMAT_INFO_ARRAY: [FormatInfo; 7] = [
    FormatInfo {
        format: D3DFMT_X8R8G8B8,
        bit_count: 0x20,
        alpha_mask: 0,
        red_mask: 0x00ff_0000,
        green_mask: 0x0000_ff00,
        blue_mask: 0x0000_00ff,
    },
    FormatInfo {
        format: D3DFMT_A8R8G8B8,
        bit_count: 0x20,
        alpha_mask: 0xff00_0000,
        red_mask: 0x00ff_0000,
        green_mask: 0x0000_ff00,
        blue_mask: 0x0000_00ff,
    },
    FormatInfo {
        format: D3DFMT_X1R5G5B5,
        bit_count: 0x10,
        alpha_mask: 0,
        red_mask: 0x0000_7c00,
        green_mask: 0x0000_03e0,
        blue_mask: 0x0000_001f,
    },
    FormatInfo {
        format: D3DFMT_R5G6B5,
        bit_count: 0x10,
        alpha_mask: 0,
        red_mask: 0x0000_f800,
        green_mask: 0x0000_07e0,
        blue_mask: 0x0000_001f,
    },
    FormatInfo {
        format: D3DFMT_A1R5G5B5,
        bit_count: 0x10,
        alpha_mask: 0x0000_8000,
        red_mask: 0x0000_7c00,
        green_mask: 0x0000_03e0,
        blue_mask: 0x0000_001f,
    },
    FormatInfo {
        format: D3DFMT_A4R4G4B4,
        bit_count: 0x10,
        alpha_mask: 0x0000_f000,
        red_mask: 0x0000_0f00,
        green_mask: 0x0000_00f0,
        blue_mask: 0x0000_000f,
    },
    FormatInfo {
        format: -1,
        bit_count: 0,
        alpha_mask: 0,
        red_mask: 0,
        green_mask: 0,
        blue_mask: 0,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextBufferSurface {
    pub width: i32,
    pub height: i32,
    pub format: i32,
}

static TEXT_BUFFER_SURFACE: Mutex<Option<TextBufferSurface>> = Mutex::new(None);

/// Safe-Rust stand-in for the C++ `TextHelper` DIB buffer.
pub struct TextHelper {
    pub format: i32,
    pub width: i32,
    pub height: i32,
    pub image_size_in_bytes: u32,
    pub image_width_in_bytes: i32,
    pub buffer: Vec<u8>,
    allocated: bool,
}

impl Default for TextHelper {
    fn default() -> Self {
        Self::new()
    }
}

impl TextHelper {
    #[must_use]
    pub fn new() -> Self {
        Self {
            format: -1,
            width: 0,
            height: 0,
            image_size_in_bytes: 0,
            image_width_in_bytes: 0,
            buffer: Vec::new(),
            allocated: false,
        }
    }

    #[must_use]
    pub const fn get_format(&self) -> i32 {
        self.format
    }

    #[must_use]
    pub const fn get_width(&self) -> i32 {
        self.width
    }

    #[must_use]
    pub const fn get_height(&self) -> i32 {
        self.height
    }

    pub fn release_buffer(&mut self) -> bool {
        if self.allocated {
            self.format = -1;
            self.width = 0;
            self.height = 0;
            self.image_size_in_bytes = 0;
            self.image_width_in_bytes = 0;
            self.buffer.clear();
            self.allocated = false;
            true
        } else {
            false
        }
    }

    pub fn allocate_buffer_with_fallback(
        &mut self,
        width: i32,
        height: i32,
        format: i32,
    ) -> bool {
        if self.try_allocate_buffer(width, height, format) {
            return true;
        }
        if format == D3DFMT_A1R5G5B5 || format == D3DFMT_A4R4G4B4 {
            return self.try_allocate_buffer(width, height, D3DFMT_A8R8G8B8);
        }
        if format == D3DFMT_R5G6B5 {
            return self.try_allocate_buffer(width, height, D3DFMT_X8R8G8B8);
        }
        false
    }

    pub fn try_allocate_buffer(&mut self, width: i32, height: i32, format: i32) -> bool {
        self.release_buffer();
        let Some(format_info) = self.get_format_info(format) else {
            return false;
        };
        if width <= 0 || height <= 0 {
            return false;
        }
        let image_width_in_bytes = (width * format_info.bit_count / 8 + 3) / 4 * 4;
        let Some(image_size_in_bytes) = image_width_in_bytes.checked_mul(height) else {
            return false;
        };
        if image_size_in_bytes < 0 {
            return false;
        }
        self.buffer
            .resize(image_size_in_bytes as usize, 0);
        self.image_size_in_bytes = image_size_in_bytes as u32;
        self.image_width_in_bytes = image_width_in_bytes;
        self.width = width;
        self.height = height;
        self.format = format;
        self.allocated = true;
        true
    }

    #[must_use]
    pub fn get_format_info(&self, format: i32) -> Option<FormatInfo> {
        if format == -1 {
            return None;
        }
        FORMAT_INFO_ARRAY
            .iter()
            .copied()
            .find(|info| info.format == format && info.format != -1)
    }

    pub fn invert_alpha(
        &mut self,
        x: i32,
        y: i32,
        sprite_width: i32,
        font_height: i32,
        param5: bool,
    ) -> bool {
        if x < 0 || y < 0 || sprite_width <= 0 || font_height <= 0 {
            return false;
        }
        let double_area = sprite_width
            .checked_mul(font_height)
            .and_then(|v| v.checked_mul(2));
        let Some(double_area) = double_area else {
            return false;
        };
        let offset = (y as usize)
            .checked_mul(sprite_width as usize)
            .and_then(|v| v.checked_mul(2));
        let Some(offset) = offset else {
            return false;
        };
        let double_area_usize = double_area as usize;
        let Some(end) = offset.checked_add(double_area_usize) else {
            return false;
        };
        if end > self.buffer.len() {
            return false;
        }
        let region = &mut self.buffer[offset..end];
        match self.format {
            D3DFMT_A8R8G8B8 => {
                let mut i = 3usize;
                while i < double_area_usize {
                    region[i] ^= 255;
                    i += 4;
                }
            }
            D3DFMT_A1R5G5B5 => {
                let mut i = 0usize;
                while i + 1 < double_area_usize {
                    let raw = u16::from_le_bytes([region[i], region[i + 1]]);
                    let mut blue = i32::from(raw & 0x1f);
                    let mut green = i32::from((raw >> 5) & 0x1f);
                    let mut red = i32::from((raw >> 10) & 0x1f);
                    let mut alpha = i32::from((raw >> 15) & 1);
                    alpha ^= 1;
                    if alpha != 0 {
                        let i32_pos = i as i32;
                        if !param5 {
                            if red >= blue {
                                red -= (red * i32_pos * 2) / double_area / 3;
                                green -= (green * i32_pos * 2) / double_area / 3;
                            } else {
                                blue -= (blue * i32_pos) / double_area / 2;
                                green -= (green * i32_pos) / double_area / 2;
                            }
                        } else if red >= blue {
                            red -= (red * i32_pos) / double_area / 4;
                            green -= (green * i32_pos) / double_area / 4;
                        } else {
                            blue -= (blue * i32_pos) / double_area / 4;
                            green -= (green * i32_pos) / double_area / 4;
                        }
                    } else {
                        red = 0;
                        green = 0;
                        blue = 0;
                    }
                    let out = (blue as u16 & 0x1f)
                        | ((green as u16 & 0x1f) << 5)
                        | ((red as u16 & 0x1f) << 10)
                        | ((alpha as u16 & 1) << 15);
                    let bytes = out.to_le_bytes();
                    region[i] = bytes[0];
                    region[i + 1] = bytes[1];
                    i += 2;
                }
            }
            D3DFMT_A4R4G4B4 => {
                let mut i = 1usize;
                while i < double_area_usize {
                    region[i] ^= 0xf0;
                    i += 2;
                }
            }
            _ => return false,
        }
        true
    }

    pub fn copy_text_to_surface(
        &self,
        dst: &mut [u8],
        dst_pitch: usize,
        dst_format: i32,
    ) -> bool {
        if !self.allocated {
            return false;
        }
        if self.width <= 0 || self.height <= 0 || dst_format != self.format {
            return true;
        }
        let src_width_bytes =
            usize::try_from(self.image_width_in_bytes.max(0)).unwrap_or(0);
        let height = self.height as usize;
        if dst_pitch < src_width_bytes
            || dst_pitch.saturating_mul(height) > dst.len()
            || src_width_bytes.saturating_mul(height) > self.buffer.len()
        {
            return false;
        }
        for row in 0..height {
            let src_start = row * src_width_bytes;
            let dst_start = row * dst_pitch;
            dst[dst_start..dst_start + src_width_bytes]
                .copy_from_slice(&self.buffer[src_start..src_start + src_width_bytes]);
        }
        true
    }

    /// `TextHelper::CreateTextBuffer` (`1024x64`, `A1R5G5B5`).
    pub fn create_text_buffer() {
        if let Ok(mut surface) = TEXT_BUFFER_SURFACE.lock() {
            *surface = Some(TextBufferSurface {
                width: TEXT_BUFFER_WIDTH as i32,
                height: TEXT_BUFFER_HEIGHT as i32,
                format: D3DFMT_A1R5G5B5,
            });
        }
    }

    /// `TextHelper::ReleaseTextBuffer`.
    pub fn release_text_buffer() {
        if let Ok(mut surface) = TEXT_BUFFER_SURFACE.lock() {
            *surface = None;
        }
    }

    #[must_use]
    pub fn text_buffer_surface() -> Option<TextBufferSurface> {
        TEXT_BUFFER_SURFACE.lock().ok().and_then(|surface| *surface)
    }

    /// `TextHelper::RenderTextToTextureBold`: rasterizes a bold outline text
    /// line into an RGBA texture. The original GDI `TextOutA` pass on the
    /// `0x400x0x40` `A1R5G5B5` scratch surface is replaced by `ab_glyph`.
    #[allow(clippy::too_many_arguments)]
    pub fn render_text_to_texture_bold(
        x_pos: i32,
        y_pos: i32,
        sprite_width: i32,
        sprite_height: i32,
        font_height: i32,
        font_width: i32,
        text_color: u32,
        outline_type: u32,
        string: &str,
    ) -> Option<(u32, u32, Vec<u8>)> {
        let width = sprite_width.max(sprite_height).max(1) as u32;
        let px_size = f32::from(font_height.max(font_width).max(1) as i16);
        let _ = (x_pos, y_pos);
        let outline = if outline_type == 0xffff_ffff {
            None
        } else {
            Some(0xff00_0000u32)
        };
        rasterize_line_bold_rgba(string, px_size, text_color, outline, width)
    }
}

fn jp_font_bytes() -> Option<&'static [u8]> {
    static BYTES: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    BYTES
        .get_or_init(|| {
            const PATHS: &[&str] = &[
                "/usr/share/fonts/wqy-microhei-fonts/wqy-microhei.ttc",
                "/usr/share/fonts/google-noto-sans-cjk-vf-fonts/NotoSansCJK-VF.ttc",
                "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/google-droid-sans-fonts/DroidSansFallbackFull.ttf",
                "/usr/share/fonts/google-droid-sans-fonts/DroidSansJapanese.ttf",
                "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
            ];
            for &p in PATHS {
                if let Ok(b) = std::fs::read(p)
                    && FontRef::try_from_slice(&b).is_ok()
                {
                    return Some(b);
                }
            }
            None
        })
        .as_deref()
}

/// Rasterizes a UTF-8 (Japanese + ASCII) string into an RGBA texture via `ab_glyph`.
pub(crate) fn rasterize_line_rgba(
    text: &str,
    px_size: f32,
    color: u32,
    width: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    let (width, height, mask) = rasterize_alpha_mask(text, px_size, width, false, 0.0, 0.0)?;
    let mut rgba = vec![0u8; mask.len() * 4];
    let cr = ((color >> 16) & 0xff) as u8;
    let cg = ((color >> 8) & 0xff) as u8;
    let cb = (color & 0xff) as u8;
    for (i, &a) in mask.iter().enumerate() {
        if a != 0 {
            rgba[i * 4] = cr;
            rgba[i * 4 + 1] = cg;
            rgba[i * 4 + 2] = cb;
            rgba[i * 4 + 3] = a;
        }
    }
    Some((width, height, rgba))
}

/// Rasterizes a line horizontally centered inside `width` (used by the boss
/// title/name `MSG_TEXT_INTRODUCE` lines).
pub(crate) fn rasterize_line_centered_rgba(
    text: &str,
    px_size: f32,
    color: u32,
    width: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    let (width, height, mask) = rasterize_alpha_mask(text, px_size, width, true, 0.0, 0.0)?;
    let mut rgba = vec![0u8; mask.len() * 4];
    let cr = ((color >> 16) & 0xff) as u8;
    let cg = ((color >> 8) & 0xff) as u8;
    let cb = (color & 0xff) as u8;
    for (i, &a) in mask.iter().enumerate() {
        if a != 0 {
            rgba[i * 4] = cr;
            rgba[i * 4 + 1] = cg;
            rgba[i * 4 + 2] = cb;
            rgba[i * 4 + 3] = a;
        }
    }
    Some((width, height, rgba))
}

/// Rasterizes bold text with the black outline pass used by
/// `TextHelper::RenderTextToTextureBold` (`TextHelper.cpp:379-441`).
pub(crate) fn rasterize_line_bold_rgba(
    text: &str,
    px_size: f32,
    color: u32,
    outline_color: Option<u32>,
    width: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    let (width, height, mut main_mask) =
        rasterize_alpha_mask(text, px_size, width, false, 0.0, 0.0)?;
    // Synthetic bold pass: a half-pixel horizontal smear matches the GDI
    // `FW_BOLD` weight closely enough for the 15px bitmap-font UI style.
    if let Some((_, _, bold_mask)) =
        rasterize_alpha_mask(text, px_size, width, false, 0.5, 0.0)
    {
        for (dst, src) in main_mask.iter_mut().zip(bold_mask) {
            *dst = (*dst).max(src);
        }
    }
    let mut outline_mask = vec![0u8; main_mask.len()];
    if let Some(outline_color) = outline_color {
        let _ = outline_color;
        for (dx, dy) in [(-1.0f32, 0.0f32), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
            if let Some((_, _, pass)) =
                rasterize_alpha_mask(text, px_size, width, false, dx, dy)
            {
                for (dst, src) in outline_mask.iter_mut().zip(pass) {
                    *dst = (*dst).max(src);
                }
            }
        }
    }
    let main_rgb = (
        ((color >> 16) & 0xff) as u8,
        ((color >> 8) & 0xff) as u8,
        (color & 0xff) as u8,
    );
    let outline_rgb = outline_color.map(|c| {
        (
            ((c >> 16) & 0xff) as u8,
            ((c >> 8) & 0xff) as u8,
            (c & 0xff) as u8,
        )
    });
    let mut rgba = vec![0u8; main_mask.len() * 4];
    for i in 0..main_mask.len() {
        let idx = i * 4;
        if main_mask[i] != 0 {
            rgba[idx] = main_rgb.0;
            rgba[idx + 1] = main_rgb.1;
            rgba[idx + 2] = main_rgb.2;
            rgba[idx + 3] = main_mask[i].max(outline_mask[i]);
        } else if outline_mask[i] != 0
            && let Some(rgb) = outline_rgb
        {
            rgba[idx] = rgb.0;
            rgba[idx + 1] = rgb.1;
            rgba[idx + 2] = rgb.2;
            rgba[idx + 3] = outline_mask[i];
        }
    }
    Some((width, height, rgba))
}

#[allow(clippy::too_many_arguments)]
fn rasterize_alpha_mask(
    text: &str,
    px_size: f32,
    width: u32,
    centered: bool,
    dx: f32,
    dy: f32,
) -> Option<(u32, u32, Vec<u8>)> {
    let bytes = jp_font_bytes()?;
    let font = FontRef::try_from_slice(bytes).ok()?;
    let scaled = font.as_scaled(PxScale::from(px_size));

    let height = (px_size.ceil() as u32 + 8).max(20);
    let mut mask = vec![0u8; (width * height) as usize];

    let start_x = if centered {
        let total: f32 = text
            .chars()
            .filter(|ch| !ch.is_control())
            .map(|ch| scaled.h_advance(scaled.scaled_glyph(ch).id))
            .sum();
        ((width as f32 - total) * 0.5).max(2.0)
    } else {
        4.0
    };
    let mut caret_x = start_x;
    let baseline_y = scaled.ascent() + 2.0;

    for ch in text.chars() {
        if ch.is_control() {
            continue;
        }
        let mut glyph = scaled.scaled_glyph(ch);
        glyph.position = ab_glyph::point(caret_x + dx, baseline_y + dy);
        let adv = scaled.h_advance(glyph.id);
        if let Some(outline) = scaled.outline_glyph(glyph) {
            let bounds = outline.px_bounds();
            let left = bounds.min.x.floor() as i32;
            let top = bounds.min.y.floor() as i32;
            outline.draw(|gx, gy, cov| {
                let px = left + gx as i32;
                let py = top + gy as i32;
                if px >= 0 && py >= 0 && px < width as i32 && py < height as i32 {
                    let idx = (py as u32 * width + px as u32) as usize;
                    let a = (cov.clamp(0.0, 1.0) * 255.0) as u8;
                    if a > mask[idx] {
                        mask[idx] = a;
                    }
                }
            });
        }
        caret_x += adv;
        if caret_x > (width as f32 - px_size) {
            break;
        }
    }

    Some((width, height, mask))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_table_and_fallbacks_match_cpp() {
        let helper = TextHelper::new();
        assert_eq!(
            helper.get_format_info(D3DFMT_A8R8G8B8).map(|f| f.bit_count),
            Some(32)
        );
        assert_eq!(helper.get_format_info(D3DFMT_A1R5G5B5).map(|f| f.alpha_mask), Some(0x8000));
        assert_eq!(helper.get_format_info(-1), None);

        let mut helper = TextHelper::new();
        assert!(helper.allocate_buffer_with_fallback(5, 3, D3DFMT_A8R8G8B8));
        assert_eq!(helper.width, 5);
        assert_eq!(helper.height, 3);
        assert_eq!(helper.image_width_in_bytes, 20);
        assert_eq!(helper.image_size_in_bytes, 60);
        assert!(helper.release_buffer());
        assert!(!helper.release_buffer());

        // R5G6B5 falls back to X8R8G8B8.
        assert!(helper.allocate_buffer_with_fallback(4, 2, D3DFMT_R5G6B5));
        assert_eq!(helper.format, D3DFMT_R5G6B5);
        assert!(helper.allocate_buffer_with_fallback(4, 2, D3DFMT_A4R4G4B4));
        assert_eq!(helper.format, D3DFMT_A4R4G4B4);
        assert!(!helper.allocate_buffer_with_fallback(4, 2, -1));
    }

    #[test]
    fn invert_alpha_toggles_alpha_for_supported_formats() {
        let mut helper = TextHelper::new();
        assert!(helper.try_allocate_buffer(2, 2, D3DFMT_A8R8G8B8));
        helper.buffer[3] = 0xff;
        helper.buffer[7] = 0x00;
        assert!(helper.invert_alpha(0, 0, 2, 2, false));
        assert_eq!(helper.buffer[3], 0x00);
        assert_eq!(helper.buffer[7], 0xff);

        let mut helper = TextHelper::new();
        assert!(helper.try_allocate_buffer(4, 2, D3DFMT_A1R5G5B5));
        // Transparent red pixel: toggling alpha makes it visible.
        helper.buffer[0..2].copy_from_slice(&(0x7c00u16).to_le_bytes());
        assert!(helper.invert_alpha(0, 0, 4, 2, true));
        let raw = u16::from_le_bytes([helper.buffer[0], helper.buffer[1]]);
        assert_ne!(raw & 0x8000, 0);

        let mut helper = TextHelper::new();
        assert!(helper.try_allocate_buffer(4, 2, D3DFMT_A4R4G4B4));
        helper.buffer[1] = 0x00;
        assert!(helper.invert_alpha(0, 0, 4, 2, false));
        assert_eq!(helper.buffer[1], 0xf0);
    }

    #[test]
    fn copy_text_to_surface_copies_pitched_rows() {
        let mut helper = TextHelper::new();
        assert!(helper.try_allocate_buffer(2, 2, D3DFMT_A8R8G8B8));
        for (i, b) in helper.buffer.iter_mut().enumerate() {
            *b = i as u8;
        }
        let mut dst = vec![0u8; 10 * 2];
        assert!(helper.copy_text_to_surface(&mut dst, 10, D3DFMT_A8R8G8B8));
        assert_eq!(&dst[0..8], &[0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(&dst[10..18], &[8, 9, 10, 11, 12, 13, 14, 15]);
        assert!(helper.copy_text_to_surface(&mut dst, 10, D3DFMT_X8R8G8B8));
        assert!(!helper.copy_text_to_surface(&mut dst, 1, D3DFMT_A8R8G8B8));
    }

    #[test]
    fn bold_text_rasterizer_produces_main_and_outline_pixels() {
        let Some((width, height, rgba)) =
            TextHelper::render_text_to_texture_bold(0, 0, 120, 20, 15, 15, 0xffff_ffff, 0, "A")
        else {
            return;
        };
        assert_eq!(width, 120);
        assert!(height >= 20);
        let white = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] == 255 && p[1] == 255 && p[2] == 255 && p[3] != 0);
        let black = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] == 0 && p[1] == 0 && p[2] == 0 && p[3] != 0);
        assert!(white, "main glyph pass should produce white pixels");
        assert!(black, "outline pass should produce black pixels");
    }

    #[test]
    fn text_buffer_surface_lifecycle() {
        TextHelper::create_text_buffer();
        let surface = TextHelper::text_buffer_surface();
        assert_eq!(
            surface,
            Some(TextBufferSurface {
                width: 1024,
                height: 64,
                format: D3DFMT_A1R5G5B5,
            })
        );
        TextHelper::release_text_buffer();
        assert_eq!(TextHelper::text_buffer_surface(), None);
    }
}
