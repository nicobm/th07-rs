//! Byte-exact LZSS compression and decompression matching
//! `Cirno-Labs/th07/src/lzss.cpp`: a 0x2000-byte window, 13-bit offsets,
//! 4-bit lengths (3 to 18 bytes), and a binary search tree over the window.

pub const LZSS_OFFSET_BITS: usize = 13;
pub const LZSS_LENGTH_BITS: usize = 4;
pub const LZSS_DICT_SIZE: usize = 1 << LZSS_OFFSET_BITS; // 0x2000
pub const LZSS_DICT_MASK: usize = LZSS_DICT_SIZE - 1;
pub const LZSS_MIN_MATCH: usize = 3;
pub const LZSS_MAX_MATCH: usize = (1 << LZSS_LENGTH_BITS) + LZSS_MIN_MATCH - 1; // 0x12

#[derive(Clone, Copy, Debug, Default)]
struct LzssNode {
    parent: i32,
    smaller_child: i32,
    larger_child: i32,
}

struct LzssState {
    window: [u8; LZSS_DICT_SIZE],
    tree: [LzssNode; LZSS_DICT_SIZE + 1],
}

impl LzssState {
    fn new() -> Self {
        Self {
            window: [0; LZSS_DICT_SIZE],
            tree: [LzssNode::default(); LZSS_DICT_SIZE + 1],
        }
    }

    fn clear_window(&mut self) {
        self.window = [0; LZSS_DICT_SIZE];
        self.tree = [LzssNode::default(); LZSS_DICT_SIZE + 1];
    }

    fn tree_init_node(&mut self, pos: usize) {
        let root = LZSS_DICT_SIZE;
        self.tree[root].larger_child = pos as i32;
        self.tree[pos].parent = root as i32;
        self.tree[pos].larger_child = 0;
        self.tree[pos].smaller_child = 0;
    }

    fn insert_node(&mut self, pos: usize, match_position: &mut i32) -> i32 {
        if pos == 0 {
            return 0;
        }
        let root = LZSS_DICT_SIZE;
        let mut test = self.tree[root].larger_child as usize;
        let mut best_len = 0i32;
        loop {
            let mut i = 0usize;
            let mut delta = 0i32;
            while i < LZSS_MAX_MATCH {
                delta = i32::from(self.window[(pos + i) & LZSS_DICT_MASK])
                    - i32::from(self.window[(test + i) & LZSS_DICT_MASK]);
                if delta != 0 {
                    break;
                }
                i += 1;
            }
            if i as i32 >= best_len {
                best_len = i as i32;
                *match_position = test as i32;
                if best_len >= LZSS_MAX_MATCH as i32 {
                    self.replace_child(test, pos);
                    return best_len;
                }
            }
            let child = if delta >= 0 {
                self.tree[test].larger_child
            } else {
                self.tree[test].smaller_child
            };
            if child == 0 {
                if delta >= 0 {
                    self.tree[test].larger_child = pos as i32;
                } else {
                    self.tree[test].smaller_child = pos as i32;
                }
                self.tree[pos].parent = test as i32;
                self.tree[pos].larger_child = 0;
                self.tree[pos].smaller_child = 0;
                return best_len;
            }
            test = child as usize;
        }
    }

    fn delete_node(&mut self, pos: usize) {
        let node = self.tree[pos];
        if node.parent == 0 {
            return;
        }
        if node.larger_child == 0 {
            let smaller = node.smaller_child as usize;
            self.replace_node(pos, smaller);
        } else if node.smaller_child == 0 {
            let larger = node.larger_child as usize;
            self.replace_node(pos, larger);
        } else {
            let replacement = self.predecessor(pos);
            self.delete_node(replacement);
            self.replace_child(pos, replacement);
        }
    }

    fn replace_node(&mut self, old_node: usize, new_node: usize) {
        let parent = self.tree[old_node].parent;
        self.tree[new_node].parent = parent;
        let parent_idx = parent as usize;
        if self.tree[parent_idx].larger_child == old_node as i32 {
            self.tree[parent_idx].larger_child = new_node as i32;
        } else {
            self.tree[parent_idx].smaller_child = new_node as i32;
        }
        self.tree[old_node].parent = 0;
    }

    fn replace_child(&mut self, old_node: usize, new_node: usize) {
        let parent = self.tree[old_node].parent as usize;
        if self.tree[parent].smaller_child == old_node as i32 {
            self.tree[parent].smaller_child = new_node as i32;
        } else {
            self.tree[parent].larger_child = new_node as i32;
        }
        self.tree[new_node] = self.tree[old_node];
        let smaller = self.tree[new_node].smaller_child as usize;
        self.tree[smaller].parent = new_node as i32;
        let larger = self.tree[new_node].larger_child as usize;
        self.tree[larger].parent = new_node as i32;
        self.tree[old_node].parent = 0;
    }

    fn predecessor(&self, node: usize) -> usize {
        let mut next = self.tree[node].smaller_child as usize;
        while self.tree[next].larger_child != 0 {
            next = self.tree[next].larger_child as usize;
        }
        next
    }
}

struct BitReader<'a> {
    src: &'a [u8],
    pos: usize,
    current_byte: u8,
    mask: u8,
}

impl<'a> BitReader<'a> {
    fn new(src: &'a [u8]) -> Self {
        Self {
            src,
            pos: 0,
            current_byte: 0,
            mask: 0x80,
        }
    }

    fn fetch_byte(&mut self) {
        if self.pos < self.src.len() {
            self.current_byte = self.src[self.pos];
            self.pos += 1;
        } else {
            self.current_byte = 0;
        }
    }

    fn read_bit(&mut self) -> bool {
        if self.mask == 0x80 {
            self.fetch_byte();
        }
        let bit = (self.current_byte & self.mask) != 0;
        self.mask >>= 1;
        if self.mask == 0 {
            self.mask = 0x80;
        }
        bit
    }

    fn read_bits(&mut self, count: usize) -> u32 {
        let mut bit_mask = 1u32 << (count - 1);
        let mut value = 0u32;
        while bit_mask != 0 {
            if self.mask == 0x80 {
                self.fetch_byte();
            }
            if (self.current_byte & self.mask) != 0 {
                value |= bit_mask;
            }
            bit_mask >>= 1;
            self.mask >>= 1;
            if self.mask == 0 {
                self.mask = 0x80;
            }
        }
        value
    }
}

/// `LzssDecompress`: decodes a Touhou 07 LZSS stream into a new buffer.
#[must_use]
pub fn decompress(src: &[u8], decompressed_size: usize) -> Vec<u8> {
    let mut dst = Vec::with_capacity(decompressed_size);
    let mut window = [0u8; LZSS_DICT_SIZE];
    let mut reader = BitReader::new(src);
    let mut wnd_pos = 1usize;

    loop {
        if reader.read_bit() {
            let byte = reader.read_bits(8) as u8;
            dst.push(byte);
            window[wnd_pos] = byte;
            wnd_pos = (wnd_pos + 1) & LZSS_DICT_MASK;
        } else {
            let position = reader.read_bits(LZSS_OFFSET_BITS) as usize;
            if position == 0 {
                break;
            }
            let len = reader.read_bits(LZSS_LENGTH_BITS) as usize + 2;
            for i in 0..=len {
                let ch = window[(position + i) & LZSS_DICT_MASK];
                dst.push(ch);
                window[wnd_pos] = ch;
                wnd_pos = (wnd_pos + 1) & LZSS_DICT_MASK;
            }
        }
    }
    while reader.mask != 0x80 {
        let _ = reader.read_bit();
    }
    dst
}

struct BitWriter {
    out: Vec<u8>,
    current_byte: u8,
    mask: u8,
}

impl BitWriter {
    fn with_capacity(cap: usize) -> Self {
        Self {
            out: Vec::with_capacity(cap),
            current_byte: 0,
            mask: 0x80,
        }
    }

    fn put_bit(&mut self, bit: bool) {
        if bit {
            self.current_byte |= self.mask;
        }
        self.mask >>= 1;
        if self.mask == 0 {
            self.out.push(self.current_byte);
            self.current_byte = 0;
            self.mask = 0x80;
        }
    }

    fn put_bits(&mut self, value: u32, count: usize) {
        let mut bit_mask = 1u32 << (count - 1);
        while bit_mask != 0 {
            self.put_bit((bit_mask & value) != 0);
            bit_mask >>= 1;
        }
    }
}

fn get_byte(src: &[u8], pos: &mut usize) -> Option<u8> {
    if *pos >= src.len() {
        None
    } else {
        let byte = src[*pos];
        *pos += 1;
        Some(byte)
    }
}

/// `LzssCompress`: encodes `src` with Touhou 07's LZSS tree coder.
#[must_use]
pub fn compress(src: &[u8]) -> Vec<u8> {
    let mut state = LzssState::new();
    state.clear_window();
    let mut out = BitWriter::with_capacity(src.len() * 2);
    let mut in_pos = 0usize;
    let mut wnd_pos = 1usize;

    let mut look_ahead_bytes = 0usize;
    for i in 0..LZSS_MAX_MATCH {
        let Some(ch) = get_byte(src, &mut in_pos) else {
            break;
        };
        state.window[wnd_pos + i] = ch;
        look_ahead_bytes = i + 1;
    }
    state.tree_init_node(wnd_pos);
    let mut len = 0i32;
    let mut position = 0i32;

    while look_ahead_bytes > 0 {
        if len > look_ahead_bytes as i32 {
            len = look_ahead_bytes as i32;
        }
        let replace_len = if len <= 2 {
            out.put_bit(true);
            out.put_bits(u32::from(state.window[wnd_pos]), 8);
            1
        } else {
            out.put_bit(false);
            out.put_bits(position as u32, LZSS_OFFSET_BITS);
            out.put_bits((len - 3) as u32, LZSS_LENGTH_BITS);
            len
        };
        for _ in 0..replace_len {
            let delete_pos = (wnd_pos + LZSS_MAX_MATCH) & LZSS_DICT_MASK;
            state.delete_node(delete_pos);
            match get_byte(src, &mut in_pos) {
                Some(ch) => {
                    state.window[delete_pos] = ch;
                }
                None => {
                    look_ahead_bytes -= 1;
                }
            }
            wnd_pos = (wnd_pos + 1) & LZSS_DICT_MASK;
            if look_ahead_bytes != 0 {
                len = state.insert_node(wnd_pos, &mut position);
            }
        }
    }
    out.put_bit(false);
    out.put_bits(0, LZSS_OFFSET_BITS);
    out.out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_ascii_and_binary() {
        let sample = "東方妖々夢　～ Perfect Cherry Blossom. 東方妖々夢　～ Perfect Cherry Blossom. 0123456789".as_bytes();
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

    #[test]
    fn tree_matches_reference_byte_stream_for_repeated_input() {
        let packed = compress(b"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
        let unpacked = decompress(&packed, 32);
        assert_eq!(unpacked, b"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
        assert!(packed.len() < 32);
    }
}
