//! Byte-exact LZSS compression and decompression matching
//! `some100/th07/src/th07/pbg4/Lzss.cpp` (13-bit offset, 4-bit length + 3,
//! 8192-byte sliding dictionary initialized at `dict_head = 1`).

pub const LZSS_OFFSET_BITS: usize = 13;
pub const LZSS_LENGTH_BITS: usize = 4;
pub const LZSS_DICT_SIZE: usize = 1 << LZSS_OFFSET_BITS; // 8192
pub const LZSS_DICT_MASK: usize = LZSS_DICT_SIZE - 1;
pub const LZSS_MIN_MATCH: usize = 3;
pub const LZSS_MAX_MATCH: usize = (1 << LZSS_LENGTH_BITS) + LZSS_MIN_MATCH - 1; // 18

struct BitReader<'a> {
    src: &'a [u8],
    pos: usize,
    cur_byte: u8,
    bit_mask: u8,
}

impl<'a> BitReader<'a> {
    fn new(src: &'a [u8]) -> Self {
        Self {
            src,
            pos: 0,
            cur_byte: 0,
            bit_mask: 0x80,
        }
    }

    #[inline]
    fn read_bit(&mut self) -> bool {
        if self.bit_mask == 0x80 {
            if self.pos < self.src.len() {
                self.cur_byte = self.src[self.pos];
                self.pos += 1;
            } else {
                self.cur_byte = 0;
            }
        }
        let bit = (self.cur_byte & self.bit_mask) != 0;
        self.bit_mask >>= 1;
        if self.bit_mask == 0 {
            self.bit_mask = 0x80;
        }
        bit
    }

    #[inline]
    fn read_bits(&mut self, count: usize) -> u32 {
        let mut out = 0u32;
        for _ in 0..count {
            out = (out << 1) | u32::from(self.read_bit());
        }
        out
    }
}

/// Decompresses an LZSS stream produced by Touhou 07's `Lzss::Compress`.
///
/// Mirrors `Lzss::Decompress` (`TH07`) bit-for-bit.
#[must_use]
pub fn decompress(src: &[u8], decompressed_size: usize) -> Vec<u8> {
    let mut dst = Vec::with_capacity(decompressed_size);
    let mut dict = [0u8; LZSS_DICT_SIZE];
    let mut dict_head: usize = 1;
    let mut reader = BitReader::new(src);

    loop {
        if reader.read_bit() {
            let byte = reader.read_bits(8) as u8;
            dst.push(byte);
            dict[dict_head] = byte;
            dict_head = (dict_head + 1) & LZSS_DICT_MASK;
        } else {
            let match_offset = reader.read_bits(LZSS_OFFSET_BITS) as usize;
            if match_offset == 0 {
                break;
            }
            let match_len = reader.read_bits(LZSS_LENGTH_BITS) as usize + LZSS_MIN_MATCH;
            for i in 0..match_len {
                let b = dict[(match_offset + i) & LZSS_DICT_MASK];
                dst.push(b);
                dict[dict_head] = b;
                dict_head = (dict_head + 1) & LZSS_DICT_MASK;
            }
        }
        if decompressed_size > 0 && dst.len() >= decompressed_size {
            break;
        }
    }

    dst
}

struct BitWriter {
    out: Vec<u8>,
    cur_byte: u8,
    bit_mask: u8,
}

impl BitWriter {
    fn with_capacity(cap: usize) -> Self {
        Self {
            out: Vec::with_capacity(cap),
            cur_byte: 0,
            bit_mask: 0x80,
        }
    }

    #[inline]
    fn write_bit(&mut self, bit: bool) {
        if bit {
            self.cur_byte |= self.bit_mask;
        }
        self.bit_mask >>= 1;
        if self.bit_mask == 0 {
            self.out.push(self.cur_byte);
            self.cur_byte = 0;
            self.bit_mask = 0x80;
        }
    }

    #[inline]
    fn write_bits(&mut self, value: u32, count: usize) {
        for shift in (0..count).rev() {
            self.write_bit(((value >> shift) & 1) != 0);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bit_mask != 0x80 {
            self.out.push(self.cur_byte);
        }
        self.out
    }
}

/// Compresses `src` using Touhou 07's LZSS bitstream format.
#[must_use]
pub fn compress(src: &[u8]) -> Vec<u8> {
    if src.is_empty() {
        let mut w = BitWriter::with_capacity(4);
        w.write_bit(false);
        w.write_bits(0, LZSS_OFFSET_BITS);
        return w.finish();
    }

    let mut dict = [0u8; LZSS_DICT_SIZE];
    let mut dict_head: usize = 1;
    let mut valid_len: usize = 0;
    let mut pos: usize = 0;
    let mut writer = BitWriter::with_capacity(src.len());

    while pos < src.len() {
        let max_len = (src.len() - pos).min(LZSS_MAX_MATCH);
        let mut best_len = 0usize;
        let mut best_offset = 0usize;

        if max_len >= LZSS_MIN_MATCH && valid_len >= LZSS_MIN_MATCH {
            let search_back = valid_len.min(LZSS_DICT_SIZE - 1);
            let mut back = 1usize;
            while back <= search_back {
                let candidate = (dict_head.wrapping_sub(back)) & LZSS_DICT_MASK;
                if candidate != 0 && dict[candidate] == src[pos] {
                    let mut len = 1usize;
                    while len < max_len
                        && dict[(candidate + len) & LZSS_DICT_MASK] == src[pos + len]
                    {
                        // Avoid matching past the current write head into stale data
                        if len >= back {
                            break;
                        }
                        len += 1;
                    }
                    if len > best_len {
                        best_len = len;
                        best_offset = candidate;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
                back += 1;
            }
        }

        if best_len >= LZSS_MIN_MATCH {
            writer.write_bit(false);
            writer.write_bits(best_offset as u32, LZSS_OFFSET_BITS);
            writer.write_bits((best_len - LZSS_MIN_MATCH) as u32, LZSS_LENGTH_BITS);
            for i in 0..best_len {
                dict[dict_head] = src[pos + i];
                dict_head = (dict_head + 1) & LZSS_DICT_MASK;
            }
            pos += best_len;
            valid_len = (valid_len + best_len).min(LZSS_DICT_SIZE - 1);
        } else {
            let b = src[pos];
            writer.write_bit(true);
            writer.write_bits(u32::from(b), 8);
            dict[dict_head] = b;
            dict_head = (dict_head + 1) & LZSS_DICT_MASK;
            pos += 1;
            valid_len = (valid_len + 1).min(LZSS_DICT_SIZE - 1);
        }
    }

    writer.write_bit(false);
    writer.write_bits(0, LZSS_OFFSET_BITS);
    writer.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_ascii_and_binary() {
        let sample = b"Touhou Youyoumu ~ Perfect Cherry Blossom. Touhou Youyoumu ~ Perfect Cherry Blossom. 0123456789";
        let packed = compress(sample);
        assert!(packed.len() < sample.len());
        let unpacked = decompress(&packed, sample.len());
        assert_eq!(unpacked, sample);
    }

    #[test]
    fn roundtrip_empty() {
        let packed = compress(b"");
        let unpacked = decompress(&packed, 0);
        assert!(unpacked.is_empty());
    }
}
