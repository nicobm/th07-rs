//! `Cirno-Labs/th07/src/unsorted431a0f.cpp` / `gdisurface.h`: GDI/D3D text
//! surface helper ported to safe Rust.
//!
//! The original allocates a temporary DIB section in a D3D pixel format,
//! draws bold text with GDI, inverts/colorizes alpha, copies the buffer into a
//! D3D surface and uses the `0x400x0x40` `A1R5G5B5` text scratch surface.
//! Here the pixel buffers, format table, fallback allocation, alpha inversion
//! and surface copy follow the C++ logic; Win32 GDI `TextOutA` calls are
//! replaced by a pure-Rust `ab_glyph` CJK rasterizer writing into the same DIB
//! buffer formats before the `InvertAlpha`/surface-copy pipeline runs.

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

fn pixel_size_bytes(format: i32) -> Option<usize> {
    match format {
        D3DFMT_A8R8G8B8 | D3DFMT_X8R8G8B8 => Some(4),
        D3DFMT_R5G6B5 | D3DFMT_X1R5G5B5 | D3DFMT_A1R5G5B5 | D3DFMT_A4R4G4B4 => Some(2),
        _ => None,
    }
}

fn expand5(value: u16) -> u8 {
    (((value & 0x1f) << 3) | ((value & 0x1f) >> 2)) as u8
}

fn expand6(value: u16) -> u8 {
    (((value & 0x3f) << 2) | ((value & 0x3f) >> 4)) as u8
}

fn expand4(value: u16) -> u8 {
    ((value & 0x0f) * 17) as u8
}

fn decode_pixel_rgba(bytes: &[u8], offset: usize, format: i32) -> Option<[u8; 4]> {
    match format {
        D3DFMT_A8R8G8B8 => {
            let px = bytes.get(offset..offset + 4)?;
            Some([px[2], px[1], px[0], px[3]])
        }
        D3DFMT_X8R8G8B8 => {
            let px = bytes.get(offset..offset + 4)?;
            Some([px[2], px[1], px[0], 255])
        }
        D3DFMT_A1R5G5B5 => {
            let px = bytes.get(offset..offset + 2)?;
            let raw = u16::from_le_bytes([px[0], px[1]]);
            Some([
                expand5(raw >> 10),
                expand5(raw >> 5),
                expand5(raw),
                if raw & 0x8000 != 0 { 255 } else { 0 },
            ])
        }
        D3DFMT_A4R4G4B4 => {
            let px = bytes.get(offset..offset + 2)?;
            let raw = u16::from_le_bytes([px[0], px[1]]);
            Some([
                expand4(raw >> 8),
                expand4(raw >> 4),
                expand4(raw),
                expand4(raw >> 12),
            ])
        }
        D3DFMT_R5G6B5 => {
            let px = bytes.get(offset..offset + 2)?;
            let raw = u16::from_le_bytes([px[0], px[1]]);
            Some([expand5(raw >> 11), expand6(raw >> 5), expand5(raw), 255])
        }
        D3DFMT_X1R5G5B5 => {
            let px = bytes.get(offset..offset + 2)?;
            let raw = u16::from_le_bytes([px[0], px[1]]);
            Some([expand5(raw >> 10), expand5(raw >> 5), expand5(raw), 255])
        }
        _ => None,
    }
}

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

    /// Reads a pixel from the allocated DIB buffer in RGBA8888 order.
    #[must_use]
    pub fn read_pixel_rgba(&self, x: i32, y: i32) -> Option<[u8; 4]> {
        if !self.allocated || x < 0 || y < 0 || x >= self.width || y >= self.height {
            return None;
        }
        let bpp = pixel_size_bytes(self.format)?;
        let stride = usize::try_from(self.image_width_in_bytes).ok()?;
        let offset = (y as usize)
            .checked_mul(stride)?
            .checked_add((x as usize).checked_mul(bpp)?)?;
        decode_pixel_rgba(&self.buffer, offset, self.format)
    }

    /// Pure-Rust replacement for the GDI `TextOutA` pass in
    /// `TextHelper::RenderTextToTextureBold`: writes antialiased glyph coverage
    /// into the DIB buffer so the following `InvertAlpha` pass produces the
    /// final colored alpha mask.
    pub fn text_out(&mut self, x: i32, y: i32, text: &str, color: u32, font_px: i32) -> bool {
        if !self.allocated {
            return false;
        }
        let Some(bytes) = jp_font_bytes() else {
            return false;
        };
        let Ok(font) = FontRef::try_from_slice(bytes) else {
            return false;
        };
        let scaled = font.as_scaled(PxScale::from(font_px.max(1) as f32));
        let rgb = [
            ((color >> 16) & 0xff) as u8,
            ((color >> 8) & 0xff) as u8,
            (color & 0xff) as u8,
        ];
        let mut caret_x = x as f32;
        let baseline_y = y as f32 + scaled.ascent();
        for ch in text.chars() {
            if ch.is_control() {
                continue;
            }
            let mut glyph = scaled.scaled_glyph(ch);
            glyph.position = ab_glyph::point(caret_x, baseline_y);
            let advance = scaled.h_advance(glyph.id);
            if let Some(outline) = scaled.outline_glyph(glyph) {
                let bounds = outline.px_bounds();
                let left = bounds.min.x.floor() as i32;
                let top = bounds.min.y.floor() as i32;
                outline.draw(|gx, gy, coverage| {
                    let px = left + gx as i32;
                    let py = top + gy as i32;
                    let _ = self.blend_text_pixel(px, py, rgb, coverage);
                });
            }
            caret_x += advance;
            if caret_x > self.width as f32 {
                break;
            }
        }
        true
    }

    fn blend_text_pixel(&mut self, x: i32, y: i32, rgb: [u8; 3], coverage: f32) -> bool {
        if !self.allocated || x < 0 || y < 0 || x >= self.width || y >= self.height {
            return false;
        }
        let cov = coverage.clamp(0.0, 1.0);
        if cov <= 0.0 {
            return true;
        }
        let Some(bpp) = pixel_size_bytes(self.format) else {
            return false;
        };
        let stride = self.image_width_in_bytes.max(0) as usize;
        let Some(offset) = (y as usize)
            .checked_mul(stride)
            .and_then(|base| base.checked_add((x as usize).checked_mul(bpp)?))
        else {
            return false;
        };
        if offset + bpp > self.buffer.len() {
            return false;
        }
        match self.format {
            D3DFMT_A1R5G5B5 => {
                let raw = u16::from_le_bytes([self.buffer[offset], self.buffer[offset + 1]]);
                let old_r = f32::from((raw >> 10) & 0x1f) / 31.0;
                let old_g = f32::from((raw >> 5) & 0x1f) / 31.0;
                let old_b = f32::from(raw & 0x1f) / 31.0;
                let old_weight = if raw & 0x8000 == 0 { 1.0 - cov } else { 0.0 };
                let nr = ((f32::from(rgb[0]) / 255.0 * cov + old_r * old_weight).clamp(0.0, 1.0)
                    * 31.0)
                    .round() as u16;
                let ng = ((f32::from(rgb[1]) / 255.0 * cov + old_g * old_weight).clamp(0.0, 1.0)
                    * 31.0)
                    .round() as u16;
                let nb = ((f32::from(rgb[2]) / 255.0 * cov + old_b * old_weight).clamp(0.0, 1.0)
                    * 31.0)
                    .round() as u16;
                let out = (nb & 0x1f) | ((ng & 0x1f) << 5) | ((nr & 0x1f) << 10);
                let bytes = out.to_le_bytes();
                self.buffer[offset] = bytes[0];
                self.buffer[offset + 1] = bytes[1];
                true
            }
            D3DFMT_A8R8G8B8 => {
                let old_alpha = f32::from(self.buffer[offset + 3]) / 255.0;
                let old_cov = 1.0 - old_alpha;
                let old_r = f32::from(self.buffer[offset + 2]) / 255.0;
                let old_g = f32::from(self.buffer[offset + 1]) / 255.0;
                let old_b = f32::from(self.buffer[offset]) / 255.0;
                let remaining = old_cov * (1.0 - cov);
                let new_cov = cov + remaining;
                let (new_r, new_g, new_b) = if new_cov > 1e-6 {
                    (
                        (f32::from(rgb[0]) / 255.0 * cov + old_r * remaining) / new_cov,
                        (f32::from(rgb[1]) / 255.0 * cov + old_g * remaining) / new_cov,
                        (f32::from(rgb[2]) / 255.0 * cov + old_b * remaining) / new_cov,
                    )
                } else {
                    (0.0, 0.0, 0.0)
                };
                self.buffer[offset] = (new_b.clamp(0.0, 1.0) * 255.0).round() as u8;
                self.buffer[offset + 1] = (new_g.clamp(0.0, 1.0) * 255.0).round() as u8;
                self.buffer[offset + 2] = (new_r.clamp(0.0, 1.0) * 255.0).round() as u8;
                self.buffer[offset + 3] =
                    ((1.0 - new_cov).clamp(0.0, 1.0) * 255.0).round() as u8;
                true
            }
            D3DFMT_A4R4G4B4 => {
                let raw = u16::from_le_bytes([self.buffer[offset], self.buffer[offset + 1]]);
                let old_alpha = f32::from((raw >> 12) & 0x0f) / 15.0;
                let old_cov = 1.0 - old_alpha;
                let old_r = f32::from((raw >> 8) & 0x0f) / 15.0;
                let old_g = f32::from((raw >> 4) & 0x0f) / 15.0;
                let old_b = f32::from(raw & 0x0f) / 15.0;
                let remaining = old_cov * (1.0 - cov);
                let new_cov = cov + remaining;
                let (new_r, new_g, new_b) = if new_cov > 1e-6 {
                    (
                        (f32::from(rgb[0]) / 255.0 * cov + old_r * remaining) / new_cov,
                        (f32::from(rgb[1]) / 255.0 * cov + old_g * remaining) / new_cov,
                        (f32::from(rgb[2]) / 255.0 * cov + old_b * remaining) / new_cov,
                    )
                } else {
                    (0.0, 0.0, 0.0)
                };
                let nr = (new_r.clamp(0.0, 1.0) * 15.0).round() as u16;
                let ng = (new_g.clamp(0.0, 1.0) * 15.0).round() as u16;
                let nb = (new_b.clamp(0.0, 1.0) * 15.0).round() as u16;
                let na = ((1.0 - new_cov).clamp(0.0, 1.0) * 15.0).round() as u16;
                let out = (nb & 0x0f) | ((ng & 0x0f) << 4) | ((nr & 0x0f) << 8) | ((na & 0x0f) << 12);
                let bytes = out.to_le_bytes();
                self.buffer[offset] = bytes[0];
                self.buffer[offset + 1] = bytes[1];
                true
            }
            _ => false,
        }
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

    /// `TextHelper::RenderTextToTextureBold` (`TextHelper.cpp:379-441`):
    /// renders a 2x supersampled glyph mask into a `TextHelper` DIB buffer,
    /// runs the same pre/post `InvertAlpha` passes as the original, copies the
    /// buffer to the `1024x64` scratch surface, and blits the
    /// `(0,0,spriteWidth*2,fontHeight*2)` source rect into the destination
    /// rect at `(0,yPos,spriteWidth,yPos+fontWidth)` as RGBA8888.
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
        let sprite_width = sprite_width.max(1);
        let font_height = if font_height <= 0 { 15 } else { font_height };
        let font_width = if font_width <= 0 { 15 } else { font_width };
        let out_width = sprite_width as u32;
        let out_height = sprite_height.max(y_pos.saturating_add(font_width)).max(1) as u32;
        let surface = Self::text_buffer_surface().unwrap_or(TextBufferSurface {
            width: TEXT_BUFFER_WIDTH as i32,
            height: TEXT_BUFFER_HEIGHT as i32,
            format: D3DFMT_A1R5G5B5,
        });
        let surface_width = surface.width.max(1);
        let surface_height = surface.height.max(1);

        let mut helper = Self::new();
        if !helper.allocate_buffer_with_fallback(surface_width, surface_height, surface.format) {
            return None;
        }
        let scratch_width = sprite_width.saturating_mul(2);
        let scratch_height = font_height.saturating_mul(2).saturating_add(6);
        // `g_TextBufferSurface` is 1024x64; `InvertAlpha` uses the surface
        // stride (passed as `spriteWidth << 1` in the C++ call) so the full
        // 1024x(2*fontHeight+6) row band is processed.
        let _ = helper.invert_alpha(0, 0, surface_width, scratch_height, false);

        let font_px = font_height.saturating_mul(2).saturating_sub(2).max(1);
        let x2 = x_pos.saturating_mul(2);
        if outline_type != 0xffff_ffff {
            let _ = helper.text_out(x2 + 4, 2, string, 0xff00_0000, font_px);
            let _ = helper.text_out(x2, 2, string, 0xff00_0000, font_px);
            let _ = helper.text_out(x2 + 2, 0, string, 0xff00_0000, font_px);
            let _ = helper.text_out(x2 + 2, 4, string, 0xff00_0000, font_px);
        } else {
            let _ = helper.text_out(x2 + 3, 2, string, 0xff00_0000, font_px);
            let _ = helper.text_out(x2 + 1, 2, string, 0xff00_0000, font_px);
            let _ = helper.text_out(x2 + 2, 1, string, 0xff00_0000, font_px);
            let _ = helper.text_out(x2 + 2, 3, string, 0xff00_0000, font_px);
        }
        let _ = helper.text_out(x2 + 2, 2, string, text_color, font_px);
        let _ = helper.invert_alpha(
            0,
            0,
            surface_width,
            scratch_height,
            outline_type == 0xffff_ffff,
        );

        let bpp = pixel_size_bytes(helper.format)?;
        let pitch = usize::try_from(surface_width).ok()?.checked_mul(bpp)?;
        let surface_len = pitch.checked_mul(usize::try_from(surface_height).ok()?)?;
        let mut scratch_surface = vec![0u8; surface_len];
        if !helper.copy_text_to_surface(&mut scratch_surface, pitch, surface.format) {
            return None;
        }

        let src_w = scratch_width
            .min(surface_width)
            .max(0) as usize;
        let src_h = font_height
            .saturating_mul(2)
            .min(surface_height)
            .max(0) as usize;
        let mut rgba = vec![0u8; (out_width as usize) * (out_height as usize) * 4];
        if src_w == 0 || src_h == 0 || font_width <= 0 || sprite_width <= 0 {
            return Some((out_width, out_height, rgba));
        }
        let dst_width = sprite_width as usize;
        let dst_height = font_width as usize;
        for dy in 0..dst_height {
            let dst_y = y_pos.saturating_add(dy as i32);
            if dst_y < 0 || dst_y >= out_height as i32 {
                continue;
            }
            let sy0 = dy * src_h / dst_height;
            let sy1 = (((dy + 1) * src_h) / dst_height)
                .max(sy0 + 1)
                .min(src_h);
            for dx in 0..dst_width {
                let sx0 = dx * src_w / dst_width;
                let sx1 = (((dx + 1) * src_w) / dst_width)
                    .max(sx0 + 1)
                    .min(src_w);
                let mut sum_a = 0u64;
                let mut sum_r = 0u64;
                let mut sum_g = 0u64;
                let mut sum_b = 0u64;
                let mut count = 0u64;
                for sy in sy0..sy1 {
                    for sx in sx0..sx1 {
                        let offset = sy
                            .saturating_mul(pitch)
                            .saturating_add(sx.saturating_mul(bpp));
                        if let Some(px) =
                            decode_pixel_rgba(&scratch_surface, offset, surface.format)
                        {
                            let alpha = u64::from(px[3]);
                            sum_a += alpha;
                            sum_r += u64::from(px[0]) * alpha;
                            sum_g += u64::from(px[1]) * alpha;
                            sum_b += u64::from(px[2]) * alpha;
                            count += 1;
                        }
                    }
                }
                if count == 0 || sum_a == 0 {
                    continue;
                }
                let out_idx =
                    ((dst_y as usize) * (out_width as usize) + dx) * 4;
                rgba[out_idx] = (sum_r / sum_a).min(255) as u8;
                rgba[out_idx + 1] = (sum_g / sum_a).min(255) as u8;
                rgba[out_idx + 2] = (sum_b / sum_a).min(255) as u8;
                rgba[out_idx + 3] = (sum_a / count).min(255) as u8;
            }
        }
        Some((out_width, out_height, rgba))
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
            .any(|p| p[0] >= 200 && p[1] >= 200 && p[2] >= 200 && p[3] != 0);
        let black = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] == 0 && p[1] == 0 && p[2] == 0 && p[3] != 0);
        assert!(white, "main glyph pass should produce bright pixels");
        assert!(black, "outline pass should produce black pixels");
    }

    #[test]
    fn render_text_to_texture_pipeline_clips_to_dest_rect_and_honors_x_pos() {
        let Some((width, height, rgba)) =
            TextHelper::render_text_to_texture_bold(
                0, 3, 120, 40, 15, 15, 0xffff_ffff, 0, "A",
            )
        else {
            return;
        };
        assert_eq!((width, height), (120, 40));
        let pixel = |x: usize, y: usize| {
            let i = (y * width as usize + x) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        let mut visible_in_rect = 0usize;
        for y in 0..height as usize {
            for x in 0..width as usize {
                let p = pixel(x, y);
                let inside = (3..18).contains(&y);
                if p[3] != 0 {
                    assert!(inside, "pixel outside destination rect at {x},{y}");
                    visible_in_rect += 1;
                }
            }
        }
        assert!(visible_in_rect > 0, "destination rect should contain glyph pixels");

        let Some((_, _, shifted)) =
            TextHelper::render_text_to_texture_bold(
                30, 3, 120, 40, 15, 15, 0xffff_ffff, 0, "A",
            )
        else {
            return;
        };
        let min_visible_x = |data: &[u8]| {
            (0..40usize)
                .flat_map(|y| (0..120usize).map(move |x| (x, y)))
                .filter(|&(x, y)| data[(y * 120 + x) * 4 + 3] != 0)
                .map(|(x, _)| x)
                .min()
                .unwrap_or(120)
        };
        assert!(min_visible_x(&rgba) + 20 <= min_visible_x(&shifted));

        let Some((width, height, thin_outline)) =
            TextHelper::render_text_to_texture_bold(
                0,
                3,
                120,
                40,
                15,
                15,
                0xffff_ffff,
                0xffff_ffff,
                "A",
            )
        else {
            return;
        };
        assert_eq!((width, height), (120, 40));
        assert!(
            thin_outline
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] != 0)
        );
    }

    #[test]
    fn text_out_writes_into_dib_buffers_and_invert_alpha_colorizes() {
        let mut helper = TextHelper::new();
        assert!(helper.try_allocate_buffer(200, 36, D3DFMT_A1R5G5B5));
        assert!(helper.invert_alpha(0, 0, 200, 36, false));
        assert!(helper.text_out(4, 2, "A", 0xffff_ffff, 28));
        let mut touched = 0usize;
        for y in 0..36 {
            for x in 0..200 {
                if let Some(px) = helper.read_pixel_rgba(x, y)
                    && px[3] == 0
                    && px[0] != 0
                {
                    touched += 1;
                }
            }
        }
        assert!(touched > 0, "text_out should write glyph pixels into the DIB");
        assert!(helper.invert_alpha(0, 0, 200, 36, false));
        let mut visible = 0usize;
        for y in 0..36 {
            for x in 0..200 {
                if let Some(px) = helper.read_pixel_rgba(x, y)
                    && px[3] != 0
                {
                    visible += 1;
                }
            }
        }
        assert!(visible > 0, "second InvertAlpha pass should expose glyph alpha");
        assert!(helper.read_pixel_rgba(-1, 0).is_none());
        assert!(helper.read_pixel_rgba(200, 0).is_none());

        // A8R8G8B8 fallback format: buffer bytes = 200*18*4 = 14400 and
        // doubleArea = 400*18*2 covers it in the C++ layout convention.
        let mut fallback = TextHelper::new();
        assert!(fallback.try_allocate_buffer(200, 18, D3DFMT_A8R8G8B8));
        assert!(fallback.invert_alpha(0, 0, 400, 18, false));
        assert!(fallback.text_out(4, 2, "A", 0xffff_ffff, 12));
        assert!(fallback.invert_alpha(0, 0, 400, 18, false));
        let fallback_visible = (0..18)
            .flat_map(|y| (0..200).map(move |x| (x, y)))
            .filter_map(|(x, y)| fallback.read_pixel_rgba(x, y))
            .filter(|px| px[3] != 0 && px[0] != 0)
            .count();
        assert!(fallback_visible > 0);

        let mut nibble = TextHelper::new();
        assert!(nibble.try_allocate_buffer(200, 18, D3DFMT_A4R4G4B4));
        assert!(nibble.invert_alpha(0, 0, 200, 18, false));
        assert!(nibble.text_out(4, 2, "A", 0xffff_ffff, 12));
        assert!(nibble.invert_alpha(0, 0, 200, 18, false));
        let nibble_visible = (0..18)
            .flat_map(|y| (0..200).map(move |x| (x, y)))
            .filter_map(|(x, y)| nibble.read_pixel_rgba(x, y))
            .filter(|px| px[3] != 0)
            .count();
        assert!(nibble_visible > 0);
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
