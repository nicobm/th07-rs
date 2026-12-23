//! Touhou 07 ANM v2 binary parser (`AnmRawEntry`, `ZunImageInfoEmbedded`,
//! sprites, scripts, and THTX RGBA decoding), translated from
//! `some100/th07/src/th07/AnmManager.hpp` and `AnmManager.cpp`.

use std::io::Cursor;

#[derive(Clone, Debug)]
pub struct AnmSpriteDef {
    pub id: i32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug)]
pub struct AnmInstr {
    pub opcode: i16,
    pub size: u16,
    pub time: i16,
    pub flags: u16,
    /// Byte offset inside the script stream: `ANM_JUMP` / `ANM_DEC_JUMP` targets
    /// are relative to `beginningOfScript` (`AnmManager::ExecuteScript`).
    pub offset: usize,
    pub args: Vec<u8>,
}

impl AnmInstr {
    #[must_use]
    pub fn arg_i32(&self, idx: usize) -> i32 {
        let off = idx * 4;
        if off + 4 <= self.args.len() {
            i32::from_le_bytes([
                self.args[off],
                self.args[off + 1],
                self.args[off + 2],
                self.args[off + 3],
            ])
        } else {
            0
        }
    }

    #[must_use]
    pub fn arg_u32(&self, idx: usize) -> u32 {
        self.arg_i32(idx) as u32
    }

    #[must_use]
    pub fn arg_f32(&self, idx: usize) -> f32 {
        f32::from_bits(self.arg_u32(idx))
    }
}

#[derive(Clone, Debug)]
pub struct AnmScriptDef {
    pub id: u32,
    pub instrs: Vec<AnmInstr>,
}

#[derive(Clone, Debug)]
pub struct AnmTextureData {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct AnmEntryData {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub format: i32,
    pub color_key: u32,
    pub version: i32,
    pub priority: i32,
    pub has_data: bool,
    pub sprites: Vec<AnmSpriteDef>,
    pub scripts: Vec<AnmScriptDef>,
    pub embedded_texture: Option<AnmTextureData>,
}

#[derive(Clone, Debug)]
pub struct AnmFile {
    pub entries: Vec<AnmEntryData>,
}

fn read_u16(data: &[u8], off: usize) -> u16 {
    if off + 2 <= data.len() {
        u16::from_le_bytes([data[off], data[off + 1]])
    } else {
        0
    }
}

fn read_i16(data: &[u8], off: usize) -> i16 {
    read_u16(data, off) as i16
}

fn read_u32(data: &[u8], off: usize) -> u32 {
    if off + 4 <= data.len() {
        u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
    } else {
        0
    }
}

fn read_i32(data: &[u8], off: usize) -> i32 {
    read_u32(data, off) as i32
}

fn read_f32(data: &[u8], off: usize) -> f32 {
    f32::from_bits(read_u32(data, off))
}

fn read_cstr(data: &[u8], off: usize) -> String {
    if off == 0 || off >= data.len() {
        return String::new();
    }
    let end = data[off..]
        .iter()
        .position(|&b| b == 0)
        .map(|p| off + p)
        .unwrap_or(data.len());
    String::from_utf8_lossy(&data[off..end]).into_owned()
}

/// Decodes a TH07 `ZunImageInfoEmbedded` (`THTX`) block into RGBA8888 pixels.
pub fn decode_thtx(slice: &[u8]) -> Result<AnmTextureData, String> {
    if slice.len() < 16 {
        return Err("THTX header truncated".to_owned());
    }
    // Header: magic(4: "THTX"), zero(2), format(2), width(2), height(2), data_size(4)
    // Note: in AnmManager.hpp `ZunImageInfoEmbedded` maps:
    //   0..2: magic[0..2] ("TH")
    //   2..4: colorDepth ("TX")
    //   4..6: imageType (0)
    //   6..8: format (1=A8R8G8B8, 2=A1R5G5B5, 3=R5G6B5, 4=R8G8B8, 5=A4R4G4B4, 7=Gray8)
    //   8..10: width
    //   10..12: height
    //   12..16: data_size / unused
    let format = read_i16(slice, 6);
    let width = read_u16(slice, 8) as u32;
    let height = read_u16(slice, 10) as u32;
    let pixel_count = (width as usize).saturating_mul(height as usize);
    let raw = &slice[16..];
    let mut rgba = vec![0u8; pixel_count * 4];

    match format {
        1 => {
            // D3DFMT_A8R8G8B8 (BGRA in little-endian memory)
            let n = pixel_count.min(raw.len() / 4);
            for i in 0..n {
                rgba[i * 4] = raw[i * 4 + 2];
                rgba[i * 4 + 1] = raw[i * 4 + 1];
                rgba[i * 4 + 2] = raw[i * 4];
                rgba[i * 4 + 3] = raw[i * 4 + 3];
            }
        }
        2 => {
            // D3DFMT_A1R5G5B5
            let n = pixel_count.min(raw.len() / 2);
            for i in 0..n {
                let px = u16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]);
                let b = (((px & 0x1f) * 255) / 31) as u8;
                let g = ((((px >> 5) & 0x1f) * 255) / 31) as u8;
                let r = ((((px >> 10) & 0x1f) * 255) / 31) as u8;
                let a = if (px & 0x8000) != 0 { 255 } else { 0 };
                rgba[i * 4] = r;
                rgba[i * 4 + 1] = g;
                rgba[i * 4 + 2] = b;
                rgba[i * 4 + 3] = a;
            }
        }
        3 => {
            // D3DFMT_R5G6B5
            let n = pixel_count.min(raw.len() / 2);
            for i in 0..n {
                let px = u16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]);
                let b = (((px & 0x1f) * 255) / 31) as u8;
                let g = ((((px >> 5) & 0x3f) * 255) / 63) as u8;
                let r = ((((px >> 11) & 0x1f) * 255) / 31) as u8;
                rgba[i * 4] = r;
                rgba[i * 4 + 1] = g;
                rgba[i * 4 + 2] = b;
                rgba[i * 4 + 3] = 255;
            }
        }
        4 => {
            // D3DFMT_R8G8B8 (BGR)
            let n = pixel_count.min(raw.len() / 3);
            for i in 0..n {
                rgba[i * 4] = raw[i * 3 + 2];
                rgba[i * 4 + 1] = raw[i * 3 + 1];
                rgba[i * 4 + 2] = raw[i * 3];
                rgba[i * 4 + 3] = 255;
            }
        }
        5 => {
            // D3DFMT_A4R4G4B4
            let n = pixel_count.min(raw.len() / 2);
            for i in 0..n {
                let px = u16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]);
                let b = ((px & 0x0f) as u8) * 17;
                let g = (((px >> 4) & 0x0f) as u8) * 17;
                let r = (((px >> 8) & 0x0f) as u8) * 17;
                let a = (((px >> 12) & 0x0f) as u8) * 17;
                rgba[i * 4] = r;
                rgba[i * 4 + 1] = g;
                rgba[i * 4 + 2] = b;
                rgba[i * 4 + 3] = a;
            }
        }
        7 => {
            // Gray8
            let n = pixel_count.min(raw.len());
            for i in 0..n {
                let v = raw[i];
                rgba[i * 4] = v;
                rgba[i * 4 + 1] = v;
                rgba[i * 4 + 2] = v;
                rgba[i * 4 + 3] = 255;
            }
        }
        other => {
            return Err(format!("unsupported THTX format {other}"));
        }
    }

    Ok(AnmTextureData {
        width,
        height,
        rgba,
    })
}

/// Decodes an external PNG/JPG image buffer (e.g. `*.png` / `*.jpg` in `Th07.dat`).
pub fn decode_image_bytes(bytes: &[u8]) -> Result<AnmTextureData, String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|e| format!("PNG info: {e}"))?;
        let mut buf = vec![0u8; reader.output_buffer_size().unwrap_or(0)];
        let info = reader
            .next_frame(&mut buf)
            .map_err(|e| format!("PNG frame: {e}"))?;
        let raw = &buf[..info.buffer_size()];
        let rgba = match info.color_type {
            png::ColorType::Rgba => raw.to_vec(),
            png::ColorType::Rgb => {
                let mut out = Vec::with_capacity((raw.len() / 3) * 4);
                for px in raw.as_chunks::<3>().0 {
                    out.extend_from_slice(&[px[0], px[1], px[2], 255]);
                }
                out
            }
            png::ColorType::GrayscaleAlpha => {
                let mut out = Vec::with_capacity((raw.len() / 2) * 4);
                for px in raw.as_chunks::<2>().0 {
                    out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
                }
                out
            }
            png::ColorType::Grayscale => {
                let mut out = Vec::with_capacity(raw.len() * 4);
                for &v in raw {
                    out.extend_from_slice(&[v, v, v, 255]);
                }
                out
            }
            other => return Err(format!("unsupported PNG color type: {other:?}")),
        };
        return Ok(AnmTextureData {
            width: info.width,
            height: info.height,
            rgba,
        });
    }

    // Try JPEG
    let mut decoder = jpeg_decoder::Decoder::new(Cursor::new(bytes));
    let pixels = decoder.decode().map_err(|e| format!("JPEG decode: {e}"))?;
    let info = decoder.info().ok_or_else(|| "missing JPEG info".to_owned())?;
    let rgba = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => {
            let mut out = Vec::with_capacity((pixels.len() / 3) * 4);
            for px in pixels.as_chunks::<3>().0 {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        jpeg_decoder::PixelFormat::L8 => {
            let mut out = Vec::with_capacity(pixels.len() * 4);
            for &v in &pixels {
                out.extend_from_slice(&[v, v, v, 255]);
            }
            out
        }
        other => return Err(format!("unsupported JPEG format: {other:?}")),
    };
    Ok(AnmTextureData {
        width: u32::from(info.width),
        height: u32::from(info.height),
        rgba,
    })
}

impl AnmFile {
    /// Parses a TH07 `.anm` file (which may chain multiple `AnmRawEntry` blocks
    /// via `next_offset`).
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        let mut entries = Vec::new();
        let mut base = 0usize;

        while base + 0x40 <= data.len() {
            let chunk = &data[base..];
            let num_sprites = read_i32(chunk, 0x00).max(0) as usize;
            let num_scripts = read_i32(chunk, 0x04).max(0) as usize;
            let width = read_u32(chunk, 0x0c);
            let height = read_u32(chunk, 0x10);
            let format = read_i32(chunk, 0x14);
            let color_key = read_u32(chunk, 0x18);
            let name_offset = read_u32(chunk, 0x1c) as usize;
            let version = read_i32(chunk, 0x28);
            let priority = read_i32(chunk, 0x2c);
            let texture_offset = read_u32(chunk, 0x30) as usize;
            let has_data = chunk[0x34] != 0;
            let next_offset = read_u32(chunk, 0x38) as usize;

            let entry_end = if next_offset > 0 && base + next_offset <= data.len() {
                next_offset
            } else {
                chunk.len()
            };
            let entry_slice = &chunk[..entry_end];
            let name = read_cstr(entry_slice, name_offset);

            // Sprite offset table starts at 0x40 (num_sprites * 4 bytes)
            let sprite_table_off = 0x40usize;
            let mut sprites = Vec::with_capacity(num_sprites);
            for i in 0..num_sprites {
                let off_pos = sprite_table_off + i * 4;
                if off_pos + 4 > entry_slice.len() {
                    break;
                }
                let sp_off = read_u32(entry_slice, off_pos) as usize;
                if sp_off + 20 > entry_slice.len() {
                    continue;
                }
                sprites.push(AnmSpriteDef {
                    id: read_i32(entry_slice, sp_off),
                    x: read_f32(entry_slice, sp_off + 4),
                    y: read_f32(entry_slice, sp_off + 8),
                    width: read_f32(entry_slice, sp_off + 12),
                    height: read_f32(entry_slice, sp_off + 16),
                });
            }

            // Script table follows immediately after sprite_offsets (each entry: id u32, offset u32)
            let script_table_off = sprite_table_off + num_sprites * 4;
            let mut scripts = Vec::with_capacity(num_scripts);
            for i in 0..num_scripts {
                let st_pos = script_table_off + i * 8;
                if st_pos + 8 > entry_slice.len() {
                    break;
                }
                let id = read_u32(entry_slice, st_pos);
                let script_start = read_u32(entry_slice, st_pos + 4) as usize;
                let mut pc = script_start;
                let mut instrs = Vec::new();
                let mut guard = 0usize;
                while pc + 8 <= entry_slice.len() && guard < 4096 {
                    guard += 1;
                    let opcode = read_i16(entry_slice, pc);
                    let size = read_u16(entry_slice, pc + 2);
                    let time = read_i16(entry_slice, pc + 4);
                    let flags = read_u16(entry_slice, pc + 6);
                    let step = (size as usize).max(8);
                    let arg_end = (pc + step).min(entry_slice.len());
                    let args = entry_slice[pc + 8..arg_end].to_vec();
                    instrs.push(AnmInstr {
                        opcode,
                        size,
                        time,
                        flags,
                        // Jump targets are relative to `beginningOfScript`.
                        offset: pc - script_start,
                        args,
                    });
                    if opcode == -1 || opcode == 1 || opcode == 2 || opcode == 20 || opcode == 23 {
                        // Continue parsing in case of jump/interrupt labels after stop,
                        // unless opcode == -1 (end of script stream).
                        if opcode == -1 {
                            break;
                        }
                    }
                    if size == 0 {
                        break;
                    }
                    pc += step;
                }
                scripts.push(AnmScriptDef { id, instrs });
            }

            let embedded_texture = if has_data && texture_offset > 0 && texture_offset < entry_slice.len()
            {
                decode_thtx(&entry_slice[texture_offset..]).ok()
            } else {
                None
            };

            entries.push(AnmEntryData {
                name,
                width,
                height,
                format,
                color_key,
                version,
                priority,
                has_data,
                sprites,
                scripts,
                embedded_texture,
            });

            if next_offset == 0 {
                break;
            }
            base += next_offset;
        }

        Ok(Self { entries })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::ZlibEncoder;
    use std::io::Write;

    fn thtx(format: i16, width: u16, height: u16, pixels: &[u8]) -> Vec<u8> {
        let mut raw = Vec::with_capacity(16 + pixels.len());
        raw.extend_from_slice(b"THTX");
        raw.extend_from_slice(&0u16.to_le_bytes());
        raw.extend_from_slice(&format.to_le_bytes());
        raw.extend_from_slice(&width.to_le_bytes());
        raw.extend_from_slice(&height.to_le_bytes());
        raw.extend_from_slice(&(pixels.len() as u32).to_le_bytes());
        raw.extend_from_slice(pixels);
        raw
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + data.len());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut crc_input = Vec::with_capacity(4 + data.len());
        crc_input.extend_from_slice(kind);
        crc_input.extend_from_slice(data);
        out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
        out
    }

    #[test]
    fn decode_thtx_formats_match_d3d_pixel_layouts() {
        // Format 1: A8R8G8B8 stored as little-endian BGRA.
        let bgra = thtx(1, 1, 1, &[0x11, 0x22, 0x33, 0x44]);
        let img = decode_thtx(&bgra).expect("decode A8R8G8B8");
        assert_eq!((img.width, img.height), (1, 1));
        assert_eq!(img.rgba, vec![0x33, 0x22, 0x11, 0x44]);

        // Format 2: A1R5G5B5 pure red with alpha bit.
        let raw = 0xfc00u16.to_le_bytes();
        let a1r5g5b5 = thtx(2, 1, 1, &raw);
        let img = decode_thtx(&a1r5g5b5).expect("decode A1R5G5B5");
        assert_eq!(img.rgba, vec![255, 0, 0, 255]);

        // Format 3: R5G6B5 pure green.
        let raw = 0x07e0u16.to_le_bytes();
        let r5g6b5 = thtx(3, 1, 1, &raw);
        let img = decode_thtx(&r5g6b5).expect("decode R5G6B5");
        assert_eq!(img.rgba, vec![0, 255, 0, 255]);

        // Format 4: R8G8B8 stored as BGR.
        let r8g8b8 = thtx(4, 1, 1, &[0x33, 0x22, 0x11]);
        let img = decode_thtx(&r8g8b8).expect("decode R8G8B8");
        assert_eq!(img.rgba, vec![0x11, 0x22, 0x33, 255]);

        // Format 5: A4R4G4B4.
        let raw = 0xff81u16.to_le_bytes();
        let a4r4g4b4 = thtx(5, 1, 1, &raw);
        let img = decode_thtx(&a4r4g4b4).expect("decode A4R4G4B4");
        assert_eq!(img.rgba, vec![255, 136, 17, 255]);

        // Format 7: Gray8.
        let gray8 = thtx(7, 1, 1, &[0x7f]);
        let img = decode_thtx(&gray8).expect("decode Gray8");
        assert_eq!(img.rgba, vec![0x7f, 0x7f, 0x7f, 255]);

        assert!(decode_thtx(&[0u8; 8]).is_err());
        assert!(decode_thtx(&thtx(9, 1, 1, &[0, 0, 0, 0])).is_err());
    }

    // Synthetic 1x1 red baseline JPEG generated for this test (286 bytes).
    const TINY_JPEG: &[u8] = &[
        0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00, 0x00,
        0x01, 0x00, 0x01, 0x00, 0x00, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x03, 0x02, 0x02, 0x03, 0x02,
        0x02, 0x03, 0x03, 0x03, 0x03, 0x04, 0x03, 0x03, 0x04, 0x05, 0x08, 0x05, 0x05, 0x04, 0x04,
        0x05, 0x0a, 0x07, 0x07, 0x06, 0x08, 0x0c, 0x0a, 0x0c, 0x0c, 0x0b, 0x0a, 0x0b, 0x0b, 0x0d,
        0x0e, 0x12, 0x10, 0x0d, 0x0e, 0x11, 0x0e, 0x0b, 0x0b, 0x10, 0x16, 0x10, 0x11, 0x13, 0x14,
        0x15, 0x15, 0x15, 0x0c, 0x0f, 0x17, 0x18, 0x16, 0x14, 0x18, 0x12, 0x14, 0x15, 0x14, 0xff,
        0xdb, 0x00, 0x43, 0x01, 0x03, 0x04, 0x04, 0x05, 0x04, 0x05, 0x09, 0x05, 0x05, 0x09, 0x14,
        0x0d, 0x0b, 0x0d, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14,
        0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14,
        0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14,
        0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x00, 0x01,
        0x00, 0x01, 0x03, 0x01, 0x11, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xff, 0xc4, 0x00,
        0x14, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x08, 0xff, 0xc4, 0x00, 0x14, 0x10, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xc4, 0x00, 0x15,
        0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x07, 0x09, 0xff, 0xc4, 0x00, 0x14, 0x11, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xda, 0x00, 0x0c,
        0x03, 0x01, 0x00, 0x02, 0x11, 0x03, 0x11, 0x00, 0x3f, 0x00, 0x3a, 0x03, 0x15, 0x4d, 0xff,
        0xd9,
    ];

    #[test]
    fn decode_png_and_jpeg_images_to_rgba8888() {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&[0, 255, 0, 0, 128]).expect("zlib scanline");
        let idat = encoder.finish().expect("finish zlib");
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&1u32.to_be_bytes());
        ihdr.extend_from_slice(&1u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
        png.extend_from_slice(&png_chunk(b"IDAT", &idat));
        png.extend_from_slice(&png_chunk(b"IEND", &[]));
        let img = decode_image_bytes(&png).expect("decode synthetic PNG");
        assert_eq!((img.width, img.height), (1, 1));
        assert_eq!(img.rgba, vec![255, 0, 0, 128]);

        let img = decode_image_bytes(TINY_JPEG).expect("decode synthetic JPEG");
        assert_eq!((img.width, img.height), (1, 1));
        assert_eq!(img.rgba.len(), 4);
        assert!(img.rgba[0] > 200 && img.rgba[1] < 40 && img.rgba[2] < 40);
        assert_eq!(img.rgba[3], 255);

        assert!(decode_image_bytes(b"not an image").is_err());
    }
}
