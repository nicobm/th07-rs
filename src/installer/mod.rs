//! Pure-Rust Touhou 07 asset verifier and rootless Linux user installer.
//!
//! Discovers `Th07.dat` and `Thbgm.dat` from either a directory tree of
//! arbitrary nesting or a `.zip` archive (Stored + Deflate via `flate2`),
//! validates SHA-256 digests against the official v1.00b Japanese release,
//! validates the 20 BGM tracks listed in `thbgm.fmt` against `Thbgm.dat`, and
//! installs the binary + assets + `.desktop` entry into the user's
//! XDG/local folders without requiring root privileges. The original
//! `Th07.exe` is never required or executed.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use flate2::read::DeflateDecoder;

use crate::assets::{default_data_dir, SHA256_TH07_DAT, SHA256_THBGM_DAT};
use crate::compat::decode_shift_jis;
use crate::pbg4::Pbg4Archive;
use crate::sound::ThBgmFormat;

const APP_ICON_SVG: &str = include_str!("../../assets/th07-rs.svg");

/// Official Touhou 07 v1.00b archive count in `thbgm.fmt`.
pub const EXPECTED_BGM_TRACK_COUNT: usize = 20;

// ---------------------------------------------------------------------------
// Pure-Rust SHA-256 (FIPS 180-4)
// ---------------------------------------------------------------------------

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Streaming pure-Rust SHA-256 hasher.
#[derive(Clone, Debug)]
pub struct Sha256 {
    state: [u32; 8],
    bit_len: u64,
    buf: [u8; 64],
    buf_len: usize,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            bit_len: 0,
            buf: [0; 64],
            buf_len: 0,
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        self.bit_len = self.bit_len.wrapping_add((data.len() as u64) * 8);
        let mut offset = 0;
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            offset += take;
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while offset + 64 <= data.len() {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[offset..offset + 64]);
            self.compress(&block);
            offset += 64;
        }
        if offset < data.len() {
            let rem = data.len() - offset;
            self.buf[..rem].copy_from_slice(&data[offset..]);
            self.buf_len = rem;
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (i, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        let next = [a, b, c, d, e, f, g, h];
        for (dst, add) in self.state.iter_mut().zip(next) {
            *dst = dst.wrapping_add(add);
        }
    }

    #[must_use]
    pub fn finalize(mut self) -> [u8; 32] {
        let len_bytes = self.bit_len.to_be_bytes();
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&len_bytes);
        let block = self.buf;
        self.compress(&block);

        let mut out = [0u8; 32];
        for (chunk, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.state) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    #[must_use]
    pub fn finalize_hex(self) -> String {
        let digest = self.finalize();
        let mut s = String::with_capacity(64);
        for b in digest {
            use std::fmt::Write;
            let _ = write!(&mut s, "{b:02x}");
        }
        s
    }
}

/// Computes lowercase hex SHA-256 of an in-memory slice.
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize_hex()
}

pub fn sha256_reader<R: Read>(mut reader: R) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    sha256_reader(BufReader::new(File::open(path)?))
}

// ---------------------------------------------------------------------------
// Minimal Pure-Rust ZIP Central Directory Reader (Stored + Deflate)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct ZipEntry {
    name: String,
    compression_method: u16,
    compressed_size: u64,
    uncompressed_size: u64,
    local_header_offset: u64,
}

fn read_u16_le(slice: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([slice[off], slice[off + 1]])
}

fn read_u32_le(slice: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([slice[off], slice[off + 1], slice[off + 2], slice[off + 3]])
}

fn decode_zip_name(raw: &[u8], flags: u16) -> String {
    if (flags & 0x0800) != 0 {
        return String::from_utf8_lossy(raw).into_owned();
    }
    if let Ok(utf8) = std::str::from_utf8(raw) {
        return utf8.to_owned();
    }
    decode_shift_jis(raw)
}

fn read_zip_directory<R: Read + Seek>(reader: &mut R) -> Result<Vec<ZipEntry>, String> {
    let file_len = reader
        .seek(SeekFrom::End(0))
        .map_err(|e| format!("seek zip EOF: {e}"))?;
    if file_len < 22 {
        return Err("file is too small to be a zip archive".to_owned());
    }
    let tail_len = file_len.min(22 + 65535) as usize;
    reader
        .seek(SeekFrom::Start(file_len - tail_len as u64))
        .map_err(|e| format!("seek zip EOCD: {e}"))?;
    let mut tail = vec![0u8; tail_len];
    reader
        .read_exact(&mut tail)
        .map_err(|e| format!("read zip EOCD: {e}"))?;

    let mut eocd_pos = None;
    for i in (0..=tail_len - 22).rev() {
        if tail[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
            let comment_len = usize::from(read_u16_le(&tail, i + 20));
            if i + 22 + comment_len == tail_len {
                eocd_pos = Some(i);
                break;
            }
        }
    }
    let eocd_pos = eocd_pos.ok_or_else(|| "invalid zip archive (missing EOCD)".to_owned())?;
    let total_entries = usize::from(read_u16_le(&tail, eocd_pos + 10));
    let cd_size = read_u32_le(&tail, eocd_pos + 12) as usize;
    let cd_offset = u64::from(read_u32_le(&tail, eocd_pos + 16));

    reader
        .seek(SeekFrom::Start(cd_offset))
        .map_err(|e| format!("seek zip central directory: {e}"))?;
    let mut cd = vec![0u8; cd_size];
    reader
        .read_exact(&mut cd)
        .map_err(|e| format!("read zip central directory: {e}"))?;

    let mut entries = Vec::with_capacity(total_entries);
    let mut pos = 0usize;
    while pos + 46 <= cd.len() {
        if cd[pos..pos + 4] != [0x50, 0x4b, 0x01, 0x02] {
            return Err("corrupt zip central directory signature".to_owned());
        }
        let flags = read_u16_le(&cd, pos + 8);
        let method = read_u16_le(&cd, pos + 10);
        let compressed_size = u64::from(read_u32_le(&cd, pos + 20));
        let uncompressed_size = u64::from(read_u32_le(&cd, pos + 24));
        let name_len = usize::from(read_u16_le(&cd, pos + 28));
        let extra_len = usize::from(read_u16_le(&cd, pos + 30));
        let comment_len = usize::from(read_u16_le(&cd, pos + 32));
        let local_header_offset = u64::from(read_u32_le(&cd, pos + 42));
        let next = pos + 46 + name_len + extra_len + comment_len;
        if next > cd.len() {
            return Err("truncated zip central directory entry".to_owned());
        }
        let name = decode_zip_name(&cd[pos + 46..pos + 46 + name_len], flags);
        entries.push(ZipEntry {
            name,
            compression_method: method,
            compressed_size,
            uncompressed_size,
            local_header_offset,
        });
        pos = next;
    }
    Ok(entries)
}

fn copy_zip_entry<R: Read + Seek, W: Write>(
    reader: &mut R,
    entry: &ZipEntry,
    writer: &mut W,
) -> Result<u64, String> {
    reader
        .seek(SeekFrom::Start(entry.local_header_offset))
        .map_err(|e| format!("seek zip local header {}: {e}", entry.name))?;
    let mut lhdr = [0u8; 30];
    reader
        .read_exact(&mut lhdr)
        .map_err(|e| format!("read zip local header {}: {e}", entry.name))?;
    if lhdr[0..4] != [0x50, 0x4b, 0x03, 0x04] {
        return Err(format!("invalid local file header for {}", entry.name));
    }
    let name_len = u64::from(read_u16_le(&lhdr, 26));
    let extra_len = u64::from(read_u16_le(&lhdr, 28));
    reader
        .seek(SeekFrom::Current((name_len + extra_len) as i64))
        .map_err(|e| format!("seek zip payload {}: {e}", entry.name))?;

    let limited = reader.take(entry.compressed_size);
    let written = match entry.compression_method {
        0 => io::copy(&mut { limited }, writer)
            .map_err(|e| format!("copy stored entry {}: {e}", entry.name))?,
        8 => {
            let mut dec = DeflateDecoder::new(limited);
            io::copy(&mut dec, writer).map_err(|e| format!("deflate decode {}: {e}", entry.name))?
        }
        other => {
            return Err(format!(
                "unsupported zip compression method {other} for {}",
                entry.name
            ));
        }
    };
    if written != entry.uncompressed_size {
        return Err(format!(
            "size mismatch for {} (expected {}, got {written})",
            entry.name, entry.uncompressed_size
        ));
    }
    Ok(written)
}

// ---------------------------------------------------------------------------
// Unified Source Discovery (Directory tree OR .zip archive)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum EntryHandle {
    Disk(PathBuf),
    Zip(ZipEntry),
}

#[derive(Clone, Debug)]
struct RankedEntry {
    rank: u8,
    display_name: String,
    handle: EntryHandle,
}

#[derive(Default)]
struct DiscoveredAssets {
    th07_dat: Option<RankedEntry>,
    thbgm_dat: Option<RankedEntry>,
    cfg: Option<EntryHandle>,
    score: Option<EntryHandle>,
    /// Loose `th07_*.wav` / `.pos` files, if a user supplies them alongside
    /// `Thbgm.dat`; reported for parity with `th06-rs`.
    loose_bgm: BTreeMap<String, EntryHandle>,
}

fn path_basename(raw: &str) -> &str {
    raw.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(raw)
}

impl DiscoveredAssets {
    fn classify_entry(&mut self, display_name: &str, handle: EntryHandle) {
        if display_name.ends_with('/') || display_name.ends_with('\\') {
            return;
        }
        let base = path_basename(display_name);
        if base.is_empty() {
            return;
        }
        let lower = base.to_ascii_lowercase();

        // Clean Japanese `Th07.dat` outranks fan-patched `th07e.dat`.
        let th07_rank = if lower == "th07.dat" {
            3
        } else if lower == "th07e.dat" {
            1
        } else {
            0
        };
        if th07_rank > 0 {
            let replace = self
                .th07_dat
                .as_ref()
                .is_none_or(|cur| th07_rank > cur.rank);
            if replace {
                self.th07_dat = Some(RankedEntry {
                    rank: th07_rank,
                    display_name: base.to_owned(),
                    handle,
                });
            }
            return;
        }

        if lower == "thbgm.dat" {
            let replace = self
                .thbgm_dat
                .as_ref()
                .is_none_or(|cur| 3 > cur.rank);
            if replace {
                self.thbgm_dat = Some(RankedEntry {
                    rank: 3,
                    display_name: base.to_owned(),
                    handle,
                });
            }
            return;
        }

        if lower == "th07.cfg" || lower == "cfg.cfg" {
            if self.cfg.is_none() {
                self.cfg = Some(handle);
            }
            return;
        }
        if lower == "score.dat" && self.score.is_none() {
            self.score = Some(handle);
            return;
        }
        if lower.starts_with("th07_") && (lower.ends_with(".wav") || lower.ends_with(".pos")) {
            self.loose_bgm.entry(lower).or_insert(handle);
        }
    }

    fn from_dir(root: &Path) -> Result<Self, String> {
        if !root.is_dir() {
            return Err(format!("directory not found: {}", root.display()));
        }
        let mut found = Self::default();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let entries =
                fs::read_dir(&dir).map_err(|e| format!("failed to read {}: {e}", dir.display()))?;
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(ftype) = entry.file_type() else {
                    continue;
                };
                if ftype.is_dir() {
                    stack.push(path);
                } else if ftype.is_file() {
                    let rel = path
                        .strip_prefix(root)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .into_owned();
                    found.classify_entry(&rel, EntryHandle::Disk(path));
                }
            }
        }
        Ok(found)
    }

    fn from_zip(zip_path: &Path) -> Result<(Self, BufReader<File>), String> {
        let file = File::open(zip_path)
            .map_err(|e| format!("failed to open {}: {e}", zip_path.display()))?;
        let mut reader = BufReader::new(file);
        let entries = read_zip_directory(&mut reader)?;
        let mut found = Self::default();
        for entry in entries {
            let name = entry.name.clone();
            found.classify_entry(&name, EntryHandle::Zip(entry));
        }
        Ok((found, reader))
    }

    fn missing_archives(&self) -> Vec<&'static str> {
        let mut missing = Vec::new();
        if self.th07_dat.is_none() {
            missing.push("Th07.dat");
        }
        if self.thbgm_dat.is_none() {
            missing.push("Thbgm.dat");
        }
        missing
    }
}

enum SourceBackend {
    Dir,
    Zip(BufReader<File>),
}

impl SourceBackend {
    fn open(source: &Path) -> Result<(DiscoveredAssets, Self), String> {
        if source.is_dir() {
            let assets = DiscoveredAssets::from_dir(source)?;
            return Ok((assets, Self::Dir));
        }
        if source.is_file()
            && source
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
        {
            let (assets, reader) = DiscoveredAssets::from_zip(source)?;
            return Ok((assets, Self::Zip(reader)));
        }
        if !source.exists() {
            return Err(format!("asset source does not exist: {}", source.display()));
        }
        Err(format!(
            "unsupported asset source (expected a folder or .zip archive): {}",
            source.display()
        ))
    }

    fn hash_handle(&mut self, handle: &EntryHandle) -> Result<String, String> {
        match (self, handle) {
            (Self::Dir, EntryHandle::Disk(path)) => {
                sha256_file(path).map_err(|e| format!("failed to hash {}: {e}", path.display()))
            }
            (Self::Zip(reader), EntryHandle::Zip(entry)) => {
                struct HashWriter(Sha256);
                impl Write for HashWriter {
                    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                        self.0.update(buf);
                        Ok(buf.len())
                    }
                    fn flush(&mut self) -> io::Result<()> {
                        Ok(())
                    }
                }
                let mut hw = HashWriter(Sha256::new());
                copy_zip_entry(reader, entry, &mut hw)?;
                Ok(hw.0.finalize_hex())
            }
            _ => Err("internal source/handle mismatch".to_owned()),
        }
    }

    fn size_handle(&self, handle: &EntryHandle) -> Result<u64, String> {
        match handle {
            EntryHandle::Disk(path) => fs::metadata(path)
                .map(|m| m.len())
                .map_err(|e| format!("failed to stat {}: {e}", path.display())),
            EntryHandle::Zip(entry) => Ok(entry.uncompressed_size),
        }
    }

    fn write_handle(&mut self, handle: &EntryHandle, dest: &Path) -> Result<u64, String> {
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
        }
        match (self, handle) {
            (Self::Dir, EntryHandle::Disk(src)) => fs::copy(src, dest).map_err(|e| {
                format!("failed to copy {} -> {}: {e}", src.display(), dest.display())
            }),
            (Self::Zip(reader), EntryHandle::Zip(entry)) => {
                let out_file = File::create(dest)
                    .map_err(|e| format!("failed to create {}: {e}", dest.display()))?;
                let mut writer = BufWriter::new(out_file);
                let n = copy_zip_entry(reader, entry, &mut writer)?;
                writer
                    .flush()
                    .map_err(|e| format!("failed to flush {}: {e}", dest.display()))?;
                Ok(n)
            }
            _ => Err("internal source/handle mismatch".to_owned()),
        }
    }

    fn read_handle_bytes(&mut self, handle: &EntryHandle) -> Result<Vec<u8>, String> {
        match (self, handle) {
            (Self::Dir, EntryHandle::Disk(path)) => fs::read(path)
                .map_err(|e| format!("failed to read {}: {e}", path.display())),
            (Self::Zip(reader), EntryHandle::Zip(entry)) => {
                let mut bytes = Vec::with_capacity(entry.uncompressed_size as usize);
                copy_zip_entry(reader, entry, &mut bytes)?;
                Ok(bytes)
            }
            _ => Err("internal source/handle mismatch".to_owned()),
        }
    }
}

// ---------------------------------------------------------------------------
// BGM / `thbgm.fmt` Verification
// ---------------------------------------------------------------------------

struct BgmReport {
    track_count: usize,
    playable_count: usize,
    names: Vec<String>,
    ok: bool,
}

/// Reads `thbgm.fmt` out of an in-memory PBG4 archive (`Th07.dat`).
fn read_pbg4_entry_from_bytes(data: &[u8], wanted: &str) -> Result<Vec<u8>, String> {
    if data.len() < 16 {
        return Err("Th07.dat is too small for a PBG4 header".to_owned());
    }
    if data.get(0..4) != Some(b"PBG4".as_slice()) {
        return Err("Th07.dat has invalid PBG4 magic".to_owned());
    }
    let num_entries = i32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    if num_entries <= 0 {
        return Err(format!("Th07.dat has invalid entry count {num_entries}"));
    }
    let header_offset = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
    let decompressed_table_size = u32::from_le_bytes([data[12], data[13], data[14], data[15]]);
    let header_offset = header_offset as usize;
    if header_offset >= data.len() {
        return Err("Th07.dat header offset is beyond EOF".to_owned());
    }
    let table = crate::pbg4::decompress(
        &data[header_offset..],
        decompressed_table_size as usize,
    );

    let mut raw_entries: Vec<(String, u32, u32)> = Vec::with_capacity(num_entries as usize);
    let mut cursor = 0usize;
    for i in 0..num_entries as usize {
        let nul = table
            .get(cursor..)
            .and_then(|slice| slice.iter().position(|&b| b == 0))
            .ok_or_else(|| format!("Th07.dat PBG4 table truncated at filename {i}"))?;
        let filename = String::from_utf8_lossy(&table[cursor..cursor + nul]).into_owned();
        cursor += nul + 1;
        if cursor + 12 > table.len() {
            return Err(format!("Th07.dat PBG4 table truncated at metadata {i}"));
        }
        let data_offset = read_u32_le(&table, cursor);
        let decompressed_size = read_u32_le(&table, cursor + 4);
        cursor += 12;
        raw_entries.push((filename, data_offset, decompressed_size));
    }

    for (i, (filename, data_offset, decompressed_size)) in raw_entries.iter().enumerate() {
        if !filename.eq_ignore_ascii_case(wanted) {
            continue;
        }
        let next_offset = raw_entries
            .get(i + 1)
            .map_or(header_offset as u32, |(_, off, _)| *off);
        let compressed_size = next_offset.saturating_sub(*data_offset) as usize;
        let start = *data_offset as usize;
        let end = start
            .checked_add(compressed_size)
            .ok_or_else(|| "PBG4 entry offset overflow".to_owned())?;
        let compressed = data
            .get(start..end)
            .ok_or_else(|| format!("PBG4 entry {wanted} extends beyond EOF"))?;
        let out = crate::pbg4::decompress(compressed, *decompressed_size as usize);
        if out.len() != *decompressed_size as usize {
            return Err(format!(
                "PBG4 entry {wanted}: expected {} bytes, got {}",
                decompressed_size,
                out.len()
            ));
        }
        return Ok(out);
    }
    Err(format!("PBG4 entry not found: {wanted}"))
}

fn read_thbgm_fmt(backend: &mut SourceBackend, handle: &EntryHandle) -> Result<Vec<u8>, String> {
    match handle {
        EntryHandle::Disk(path) => {
            let archive = Pbg4Archive::open(path)?;
            archive.read_entry("thbgm.fmt")
        }
        EntryHandle::Zip(_) => {
            let bytes = backend.read_handle_bytes(handle)?;
            read_pbg4_entry_from_bytes(&bytes, "thbgm.fmt")
        }
    }
}

fn analyze_bgm(
    backend: &mut SourceBackend,
    th07: Option<&EntryHandle>,
    thbgm: Option<&EntryHandle>,
) -> Result<BgmReport, String> {
    let (Some(th07), Some(thbgm)) = (th07, thbgm) else {
        return Ok(BgmReport {
            track_count: 0,
            playable_count: 0,
            names: Vec::new(),
            ok: false,
        });
    };
    let fmt = read_thbgm_fmt(backend, th07)?;
    let tracks = ThBgmFormat::parse_table(&fmt);
    let bgm_size = backend.size_handle(thbgm)?;
    let names: Vec<String> = tracks.iter().map(|t| t.name.clone()).collect();
    let playable_count = tracks
        .iter()
        .filter(|t| {
            let end = u64::from(t.start_offset).saturating_add(u64::from(t.total_length));
            t.total_length > 0 && end <= bgm_size && t.channels > 0 && t.sample_rate > 0
        })
        .count();
    let ok = tracks.len() == EXPECTED_BGM_TRACK_COUNT && playable_count == tracks.len();
    Ok(BgmReport {
        track_count: tracks.len(),
        playable_count,
        names,
        ok,
    })
}

// ---------------------------------------------------------------------------
// Rootless User Paths (XDG / ~/.local)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct UserInstallPaths {
    pub data_dir: PathBuf,
    pub bin_path: PathBuf,
    pub desktop_path: PathBuf,
    pub icon_path: PathBuf,
}

/// Computes `~/.local/bin/th07`, `~/.local/share/th07-rs`,
/// `~/.local/share/applications/th07-rs.desktop`, and
/// `~/.local/share/icons/hicolor/scalable/apps/th07-rs.svg` without elevated
/// privileges.
pub fn user_install_paths() -> Result<UserInstallPaths, String> {
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "HOME environment variable is not set".to_owned())?;
    let xdg_data_base = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    Ok(UserInstallPaths {
        data_dir: default_data_dir(),
        bin_path: home.join(".local/bin/th07"),
        desktop_path: xdg_data_base.join("applications/th07-rs.desktop"),
        icon_path: xdg_data_base.join("icons/hicolor/scalable/apps/th07-rs.svg"),
    })
}

fn dir_in_path(dir: &Path) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    let canonical_dir = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    std::env::split_paths(&path_var)
        .any(|p| p == dir || fs::canonicalize(&p).is_ok_and(|cp| cp == canonical_dir))
}

// ---------------------------------------------------------------------------
// Public CLI Commands
// ---------------------------------------------------------------------------

/// Prints helpful instructions when Touhou 07 assets cannot be found.
pub fn print_missing_assets_help() {
    let data_hint = default_data_dir();
    eprintln!(
        "{} assets (v1.00b) were not found.\n\
         \n\
         This repository contains NO game data. Provide your own legal Japanese v1.00b copy\n\
         (any folder layout containing Th07.dat + Thbgm.dat, or a .zip archive).\n\
         \n\
         How to install or run:\n\
         1. Install assets + desktop shortcut to ~/.local (no sudo required):\n\
              th07 install /path/to/touhou7_folder_or_archive.zip\n\
            (installs data to {})\n\
         \n\
         2. Verify a folder or .zip dump against official v1.00b SHA-256 hashes and BGM tracks:\n\
              th07 verify /path/to/touhou7_folder_or_archive.zip\n\
         \n\
         3. Or run directly from an extracted folder without installing:\n\
              th07 --assets /path/to/touhou7_folder\n\
              TH07_ASSETS_DIR=/path/to/touhou7_folder th07\n\
         \n\
         Required files (v1.00b Japanese):\n\
           - Th07.dat   (PBG4 game data archive, includes thbgm.fmt)\n\
           - Thbgm.dat  (20-track lossless stereo PCM soundtrack)\n\
         \n\
         The original Th07.exe is not required and is never executed.",
        crate::system::WINDOW_TITLE,
        data_hint.display()
    );
}

fn check_and_report(
    assets: &DiscoveredAssets,
    backend: &mut SourceBackend,
) -> Result<bool, String> {
    let mut all_official = true;
    let archives: [(&str, Option<&RankedEntry>, &str, &str); 2] = [
        (
            "Th07.dat",
            assets.th07_dat.as_ref(),
            "Th07.dat",
            SHA256_TH07_DAT,
        ),
        (
            "Thbgm.dat",
            assets.thbgm_dat.as_ref(),
            "Thbgm.dat",
            SHA256_THBGM_DAT,
        ),
    ];
    for &(label, entry, canonical_name, expected_sha) in &archives {
        match entry {
            Some(entry) => {
                let actual = backend.hash_handle(&entry.handle)?;
                if actual == expected_sha {
                    if entry.display_name.eq_ignore_ascii_case(canonical_name) {
                        println!(
                            "  ✅ {label} SHA-256 matches official v1.00b: {actual}"
                        );
                    } else {
                        println!(
                            "  ✅ {label} ({} -> {canonical_name}) SHA-256 matches official v1.00b: {actual}",
                            entry.display_name
                        );
                    }
                } else {
                    all_official = false;
                    println!(
                        "  ❌ {label} ({}) hash differs from clean Japanese v1.00b\n\
                         \x20        got:      {actual}\n\
                         \x20        expected: {expected_sha}",
                        entry.display_name
                    );
                }
            }
            None => {
                all_official = false;
                println!("  ❌ {label} ({canonical_name}) NOT FOUND");
            }
        }
    }

    let bgm = analyze_bgm(
        backend,
        assets.th07_dat.as_ref().map(|e| &e.handle),
        assets.thbgm_dat.as_ref().map(|e| &e.handle),
    );
    match bgm {
        Ok(report) if report.ok => {
            println!(
                "  ✅ BGM: found {} track(s) in Thbgm.dat: {}",
                report.playable_count,
                report.names.join(", ")
            );
        }
        Ok(report) => {
            let wav_count = assets
                .loose_bgm
                .keys()
                .filter(|name| name.ends_with(".wav"))
                .count();
            let pos_count = assets
                .loose_bgm
                .keys()
                .filter(|name| name.ends_with(".pos"))
                .count();
            println!(
                "  ❌ BGM: found {}/{} playable track(s) in Thbgm.dat (thbgm.fmt: {} track(s); loose {} .wav, {} .pos)",
                report.playable_count,
                EXPECTED_BGM_TRACK_COUNT,
                report.track_count,
                wav_count,
                pos_count
            );
        }
        Err(err) => {
            println!("  ❌ BGM: could not verify songs in Thbgm.dat: {err}");
        }
    }

    let missing = assets.missing_archives();
    if !missing.is_empty() {
        return Err(format!(
            "missing required archive(s): {}",
            missing.join(", ")
        ));
    }
    Ok(all_official)
}

/// Verifies Touhou 07 v1.00b assets from a directory or `.zip` archive.
pub fn verify_source(input: &Path) -> Result<(), String> {
    println!(
        "Verifying Touhou 07 assets in {} ...",
        input.display()
    );
    let (assets, mut backend) = SourceBackend::open(input)?;
    let clean = check_and_report(&assets, &mut backend)?;
    if clean {
        println!(
            "Verification succeeded: clean Japanese v1.00b asset set (Th07.dat + {} songs in Thbgm.dat).",
            EXPECTED_BGM_TRACK_COUNT
        );
    } else {
        println!(
            "Required archives found (note: one or more digests differ from clean Japanese v1.00b)."
        );
    }
    Ok(())
}

/// Builds the `.desktop` launcher content using the canonical game title for
/// `Name`, `Name[ja]`, and `Comment`.
fn desktop_entry(bin_path: &Path, data_dir: &Path) -> String {
    let title = crate::system::WINDOW_TITLE;
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={title}\n\
         Name[ja]={title}\n\
         Comment=Pure-Rust translation of {title}\n\
         Exec={bin}\n\
         Path={data}\n\
         Icon=th07-rs\n\
         StartupWMClass=th07\n\
         Terminal=false\n\
         Categories=Game;ArcadeGame;\n",
        bin = bin_path.display(),
        data = data_dir.display()
    )
}

/// Verifies and installs Touhou 07 assets, the `th07` binary, icon, and
/// `.desktop` launcher under `~/.local` without root privileges.
pub fn install_from_source(source: &Path) -> Result<(), String> {
    println!("Scanning {} ...", source.display());
    let (assets, mut backend) = SourceBackend::open(source)?;
    let _ = check_and_report(&assets, &mut backend)?;

    let paths = user_install_paths()?;
    fs::create_dir_all(&paths.data_dir)
        .map_err(|e| format!("failed to create {}: {e}", paths.data_dir.display()))?;
    fs::create_dir_all(paths.data_dir.join("replay"))
        .map_err(|e| format!("failed to create replay dir: {e}"))?;

    let th07 = assets
        .th07_dat
        .as_ref()
        .ok_or_else(|| "missing required archive: Th07.dat".to_owned())?;
    let thbgm = assets
        .thbgm_dat
        .as_ref()
        .ok_or_else(|| "missing required archive: Thbgm.dat".to_owned())?;

    println!(
        "Installing Th07.dat -> {}",
        paths.data_dir.join("Th07.dat").display()
    );
    let dat_hash = backend.hash_handle(&th07.handle)?;
    backend.write_handle(&th07.handle, &paths.data_dir.join("Th07.dat"))?;
    println!("  SHA-256: {dat_hash}");

    println!(
        "Installing Thbgm.dat -> {}",
        paths.data_dir.join("Thbgm.dat").display()
    );
    let bgm_hash = backend.hash_handle(&thbgm.handle)?;
    backend.write_handle(&thbgm.handle, &paths.data_dir.join("Thbgm.dat"))?;
    println!("  SHA-256: {bgm_hash}");

    if let Some(cfg) = &assets.cfg {
        let dest = paths.data_dir.join("Th07.cfg");
        if !dest.exists() {
            backend.write_handle(cfg, &dest)?;
        }
    }
    if let Some(score) = &assets.score {
        let dest = paths.data_dir.join("Score.dat");
        if !dest.exists() {
            backend.write_handle(score, &dest)?;
        }
    }

    if let Some(bin_parent) = paths.bin_path.parent() {
        fs::create_dir_all(bin_parent)
            .map_err(|e| format!("failed to create {}: {e}", bin_parent.display()))?;
    }
    let current_exe =
        std::env::current_exe().map_err(|e| format!("failed to locate current executable: {e}"))?;
    let same_bin = fs::canonicalize(&current_exe).ok() == fs::canonicalize(&paths.bin_path).ok()
        && paths.bin_path.exists();
    if !same_bin {
        fs::copy(&current_exe, &paths.bin_path).map_err(|e| {
            format!(
                "failed to install binary {} -> {}: {e}",
                current_exe.display(),
                paths.bin_path.display()
            )
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&paths.bin_path, fs::Permissions::from_mode(0o755));
        }
    }

    if let Some(icon_parent) = paths.icon_path.parent() {
        fs::create_dir_all(icon_parent)
            .map_err(|e| format!("failed to create {}: {e}", icon_parent.display()))?;
    }
    fs::write(&paths.icon_path, APP_ICON_SVG)
        .map_err(|e| format!("failed to write {}: {e}", paths.icon_path.display()))?;

    if let Some(apps_parent) = paths.desktop_path.parent() {
        fs::create_dir_all(apps_parent)
            .map_err(|e| format!("failed to create {}: {e}", apps_parent.display()))?;
    }
    let desktop = desktop_entry(&paths.bin_path, &paths.data_dir);
    fs::write(&paths.desktop_path, desktop)
        .map_err(|e| format!("failed to write {}: {e}", paths.desktop_path.display()))?;

    println!("\nInstallation complete (user-local, no sudo required):");
    println!("  Binary:   {}", paths.bin_path.display());
    println!("  Assets:   {}", paths.data_dir.display());
    println!("  Icon:     {}", paths.icon_path.display());
    println!("  Desktop:  {}", paths.desktop_path.display());
    if let Some(bin_dir) = paths.bin_path.parent()
        && !dir_in_path(bin_dir) {
            println!(
                "  Note:     {} is not in PATH; run directly or add it to PATH.",
                bin_dir.display()
            );
        }
    println!(
        "\nLaunch from your application menu or run:\n  {}",
        paths.bin_path.display()
    );
    Ok(())
}

/// Backwards-compatible alias for [`verify_source`].
pub fn verify_command(input: &Path) -> Result<(), String> {
    verify_source(input)
}

/// Backwards-compatible alias for [`install_from_source`].
pub fn install_command(input: &Path) -> Result<(), String> {
    install_from_source(input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::DeflateEncoder;
    use flate2::Compression;

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    fn build_test_zip(entries: &[(&[u8], &[u8], bool)]) -> Vec<u8> {
        let mut out = Vec::new();
        struct CdMeta<'a> {
            name: &'a [u8],
            method: u16,
            crc: u32,
            comp_size: u32,
            uncomp_size: u32,
            offset: u32,
        }
        let mut cd_list = Vec::new();
        for &(name, data, deflate) in entries {
            let mut crc: u32 = 0xffff_ffff;
            for &b in data {
                crc ^= u32::from(b);
                for _ in 0..8 {
                    let mask = (crc & 1).wrapping_neg();
                    crc = (crc >> 1) ^ (0xedb8_8320 & mask);
                }
            }
            crc = !crc;
            let (method, payload) = if deflate {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(data).expect("deflate write");
                (8u16, enc.finish().expect("deflate finish"))
            } else {
                (0u16, data.to_vec())
            };
            let offset = out.len() as u32;
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name);
            out.extend_from_slice(&payload);
            cd_list.push(CdMeta {
                name,
                method,
                crc,
                comp_size: payload.len() as u32,
                uncomp_size: data.len() as u32,
                offset,
            });
        }
        let cd_offset = out.len() as u32;
        for m in &cd_list {
            out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&m.method.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&m.crc.to_le_bytes());
            out.extend_from_slice(&m.comp_size.to_le_bytes());
            out.extend_from_slice(&m.uncomp_size.to_le_bytes());
            out.extend_from_slice(&(m.name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&m.offset.to_le_bytes());
            out.extend_from_slice(m.name);
        }
        let cd_size = (out.len() as u32) - cd_offset;
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(cd_list.len() as u16).to_le_bytes());
        out.extend_from_slice(&(cd_list.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn zip_reader_supports_stored_deflate_nested_and_shift_jis_names() {
        let zip_path = std::env::temp_dir().join("th07_installer_zip_test.zip");
        // UTF-8 "nested/Th07e.dat" patched and Shift-JIS "clean/Th07.DAT" clean.
        let sjis_clean = b"deep/\x8b\xc7\x8e\x9f/Th07.DAT";
        let bytes = build_test_zip(&[
            ("nested/Th07e.dat".as_bytes(), b"patched-dat", true),
            ("deep/bgm/THBGM.DAT".as_bytes(), b"bgm-data", true),
            ("deep/Th07.cfg".as_bytes(), b"cfg", false),
            ("deep/Score.dat".as_bytes(), b"score", true),
            (sjis_clean, b"clean-dat", false),
            ("nested/Th07.exe".as_bytes(), b"ignored", true),
        ]);
        fs::write(&zip_path, bytes).expect("write test zip");
        let (assets, mut backend) = SourceBackend::open(&zip_path).expect("open test zip");
        assert!(assets.missing_archives().is_empty());
        assert_eq!(
            backend
                .hash_handle(&assets.th07_dat.as_ref().expect("th07").handle)
                .expect("hash th07"),
            sha256_hex(b"clean-dat")
        );
        assert_eq!(
            backend
                .hash_handle(&assets.thbgm_dat.as_ref().expect("thbgm").handle)
                .expect("hash thbgm"),
            sha256_hex(b"bgm-data")
        );
        assert!(assets.cfg.is_some());
        assert!(assets.score.is_some());
        let _ = fs::remove_file(&zip_path);
    }

    #[test]
    fn nested_directory_prefers_clean_over_patched() {
        let root = std::env::temp_dir().join("th07_installer_dir_test");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("a/b/c")).expect("create nested dir");
        fs::write(root.join("th07e.dat"), b"patched").expect("write patched dat");
        fs::write(root.join("a/b/c/Th07.dat"), b"clean").expect("write clean dat");
        fs::write(root.join("a/b/c/Thbgm.dat"), b"bgm").expect("write bgm");
        let (assets, mut backend) = SourceBackend::open(&root).expect("open test dir");
        assert!(assets.missing_archives().is_empty());
        assert_eq!(
            backend
                .hash_handle(&assets.th07_dat.as_ref().expect("th07").handle)
                .expect("hash th07"),
            sha256_hex(b"clean")
        );
        assert!(assets.thbgm_dat.is_some());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pbg4_bytes_reader_extracts_thbgm_fmt() {
        let mut record = [0u8; 52];
        record[..11].copy_from_slice(b"th07_01.wav");
        record[16..20].copy_from_slice(&0x10u32.to_le_bytes());
        record[28..32].copy_from_slice(&176_400u32.to_le_bytes());
        record[32..34].copy_from_slice(&1u16.to_le_bytes());
        record[34..36].copy_from_slice(&2u16.to_le_bytes());
        record[36..40].copy_from_slice(&44_100u32.to_le_bytes());
        record[44..46].copy_from_slice(&4u16.to_le_bytes());
        record[46..48].copy_from_slice(&16u16.to_le_bytes());

        let comp_entry = crate::pbg4::compress(&record);
        let data_offset = 16u32;
        let header_offset = data_offset + comp_entry.len() as u32;
        let mut table = Vec::new();
        table.extend_from_slice(b"thbgm.fmt\0");
        table.extend_from_slice(&data_offset.to_le_bytes());
        table.extend_from_slice(&(record.len() as u32).to_le_bytes());
        table.extend_from_slice(&0u32.to_le_bytes());
        let comp_table = crate::pbg4::compress(&table);

        let mut blob = Vec::new();
        blob.extend_from_slice(b"PBG4");
        blob.extend_from_slice(&1i32.to_le_bytes());
        blob.extend_from_slice(&header_offset.to_le_bytes());
        blob.extend_from_slice(&(table.len() as u32).to_le_bytes());
        blob.extend_from_slice(&comp_entry);
        blob.extend_from_slice(&comp_table);

        let fmt = read_pbg4_entry_from_bytes(&blob, "thbgm.fmt").expect("extract fmt");
        assert_eq!(fmt, record);
        let tracks = ThBgmFormat::parse_table(&fmt);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].name, "th07_01.wav");
    }

    #[test]
    fn embedded_svg_and_icon_install_path_are_valid() {
        let trimmed = APP_ICON_SVG.trim();
        assert!(trimmed.starts_with("<svg"));
        assert!(trimmed.ends_with("</svg>"));
        assert!(trimmed.contains("viewBox=\"0 0 128 128\""));

        let paths = user_install_paths().expect("resolve user install paths");
        let icon_str = paths.icon_path.to_string_lossy().replace('\\', "/");
        assert!(icon_str.ends_with("icons/hicolor/scalable/apps/th07-rs.svg"));
    }

    #[test]
    fn desktop_entry_uses_canonical_game_title() {
        let entry = desktop_entry(Path::new("/tmp/th07"), Path::new("/tmp/data"));
        let title = crate::system::WINDOW_TITLE;
        assert!(entry.contains(&format!("Name={title}\n")));
        assert!(entry.contains(&format!("Name[ja]={title}\n")));
        assert!(entry.contains(&format!("Comment=Pure-Rust translation of {title}\n")));
        assert!(entry.contains("Exec=/tmp/th07\n"));
        assert!(entry.contains("Path=/tmp/data\n"));
    }
}
