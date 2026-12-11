//! Pure-Rust Touhou 07 asset verifier and rootless Linux user installer.
//!
//! Discovers `Th07.dat`, `Thbgm.dat`, and optional `Th07.exe` from either a
//! directory tree or a `.zip` archive (Stored + Deflate via `flate2`),
//! validates SHA-256 digests against the official v1.00b Japanese release,
//! and installs into `~/.local` without root privileges.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use flate2::read::DeflateDecoder;

use crate::assets::{default_data_dir, SHA256_TH07_DAT, SHA256_TH07_EXE, SHA256_THBGM_DAT};

const APP_ICON_SVG: &str = include_str!("../../assets/th07-rs.svg");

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
        for (i, chunk) in block.chunks_exact(4).enumerate() {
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
        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }

    #[must_use]
    pub fn finalize_hex(mut self) -> String {
        let bit_len = self.bit_len;
        let mut pad = [0u8; 72];
        pad[0] = 0x80;
        let pad_len = if self.buf_len < 56 {
            56 - self.buf_len
        } else {
            120 - self.buf_len
        };
        self.update(&pad[..pad_len]);
        self.update(&bit_len.to_be_bytes());
        let mut out = String::with_capacity(64);
        for word in self.state {
            use std::fmt::Write as _;
            let _ = write!(out, "{word:08x}");
        }
        out
    }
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
    local_header_offset: u64,
}

fn read_zip_entries(file: &mut File) -> Result<Vec<ZipEntry>, String> {
    let file_len = file.metadata().map_err(|e| format!("zip stat: {e}"))?.len();
    let search_len = file_len.min(65557) as usize;
    file.seek(SeekFrom::End(-(search_len as i64)))
        .map_err(|e| format!("zip seek: {e}"))?;
    let mut tail = vec![0u8; search_len];
    file.read_exact(&mut tail)
        .map_err(|e| format!("zip read tail: {e}"))?;

    let eocd_pos = tail
        .windows(4)
        .rposition(|w| w == [0x50, 0x4b, 0x05, 0x06])
        .ok_or_else(|| "not a valid ZIP archive (missing EOCD)".to_owned())?;
    if eocd_pos + 22 > tail.len() {
        return Err("truncated ZIP EOCD".to_owned());
    }
    let cd_size = u32::from_le_bytes([
        tail[eocd_pos + 12],
        tail[eocd_pos + 13],
        tail[eocd_pos + 14],
        tail[eocd_pos + 15],
    ]) as usize;
    let cd_offset = u32::from_le_bytes([
        tail[eocd_pos + 16],
        tail[eocd_pos + 17],
        tail[eocd_pos + 18],
        tail[eocd_pos + 19],
    ]) as u64;

    file.seek(SeekFrom::Start(cd_offset))
        .map_err(|e| format!("zip seek CD: {e}"))?;
    let mut cd = vec![0u8; cd_size];
    file.read_exact(&mut cd)
        .map_err(|e| format!("zip read CD: {e}"))?;

    let mut entries = Vec::new();
    let mut pos = 0usize;
    while pos + 46 <= cd.len() {
        if &cd[pos..pos + 4] != b"PK\x01\x02" {
            break;
        }
        let method = u16::from_le_bytes([cd[pos + 10], cd[pos + 11]]);
        let comp_size = u32::from_le_bytes([cd[pos + 20], cd[pos + 21], cd[pos + 22], cd[pos + 23]]) as u64;
        let name_len = u16::from_le_bytes([cd[pos + 28], cd[pos + 29]]) as usize;
        let extra_len = u16::from_le_bytes([cd[pos + 30], cd[pos + 31]]) as usize;
        let comment_len = u16::from_le_bytes([cd[pos + 32], cd[pos + 33]]) as usize;
        let local_off = u32::from_le_bytes([cd[pos + 42], cd[pos + 43], cd[pos + 44], cd[pos + 45]]) as u64;
        if pos + 46 + name_len > cd.len() {
            break;
        }
        let name = String::from_utf8_lossy(&cd[pos + 46..pos + 46 + name_len]).into_owned();
        entries.push(ZipEntry {
            name,
            compression_method: method,
            compressed_size: comp_size,
            local_header_offset: local_off,
        });
        pos += 46 + name_len + extra_len + comment_len;
    }
    Ok(entries)
}

fn stream_zip_entry<W: Write>(file: &mut File, entry: &ZipEntry, mut writer: W) -> Result<String, String> {
    file.seek(SeekFrom::Start(entry.local_header_offset))
        .map_err(|e| format!("zip local seek: {e}"))?;
    let mut lh = [0u8; 30];
    file.read_exact(&mut lh)
        .map_err(|e| format!("zip local header: {e}"))?;
    let name_len = u16::from_le_bytes([lh[26], lh[27]]) as u64;
    let extra_len = u16::from_le_bytes([lh[28], lh[29]]) as u64;
    file.seek(SeekFrom::Start(entry.local_header_offset + 30 + name_len + extra_len))
        .map_err(|e| format!("zip data seek: {e}"))?;

    let limited = file.take(entry.compressed_size);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];

    match entry.compression_method {
        0 => {
            let mut r = limited;
            loop {
                let n = r.read(&mut buf).map_err(|e| format!("zip read: {e}"))?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                writer.write_all(&buf[..n]).map_err(|e| format!("write: {e}"))?;
            }
        }
        8 => {
            let mut r = DeflateDecoder::new(limited);
            loop {
                let n = r.read(&mut buf).map_err(|e| format!("zip deflate: {e}"))?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                writer.write_all(&buf[..n]).map_err(|e| format!("write: {e}"))?;
            }
        }
        other => return Err(format!("unsupported ZIP compression method {other}")),
    }

    Ok(hasher.finalize_hex())
}

enum DiscoveredSource {
    File(PathBuf),
    Zip(PathBuf, ZipEntry),
}

struct DiscoveredBundle {
    th07_dat: Option<DiscoveredSource>,
    thbgm_dat: Option<DiscoveredSource>,
    th07_exe: Option<DiscoveredSource>,
}

fn discover_source(input: &Path) -> Result<DiscoveredBundle, String> {
    if input.is_file() {
        let mut f = File::open(input).map_err(|e| format!("{}: {e}", input.display()))?;
        let entries = read_zip_entries(&mut f)?;
        let mut bundle = DiscoveredBundle {
            th07_dat: None,
            thbgm_dat: None,
            th07_exe: None,
        };
        for entry in entries {
            let base = entry.name.rsplit(['/', '\\']).next().unwrap_or("");
            let lower = base.to_ascii_lowercase();
            if lower == "th07.dat" {
                bundle.th07_dat = Some(DiscoveredSource::Zip(input.to_path_buf(), entry));
            } else if lower == "thbgm.dat" {
                bundle.thbgm_dat = Some(DiscoveredSource::Zip(input.to_path_buf(), entry));
            } else if lower == "th07.exe" {
                bundle.th07_exe = Some(DiscoveredSource::Zip(input.to_path_buf(), entry));
            }
        }
        Ok(bundle)
    } else if input.is_dir() {
        let idx = crate::assets::AssetIndex::scan(input);
        Ok(DiscoveredBundle {
            th07_dat: idx.th07_dat.map(DiscoveredSource::File),
            thbgm_dat: idx.thbgm_dat.map(DiscoveredSource::File),
            th07_exe: idx.th07_exe.map(DiscoveredSource::File),
        })
    } else {
        Err(format!("path does not exist: {}", input.display()))
    }
}

fn hash_source(src: &DiscoveredSource) -> Result<String, String> {
    match src {
        DiscoveredSource::File(p) => sha256_file(p).map_err(|e| format!("{}: {e}", p.display())),
        DiscoveredSource::Zip(zip_path, entry) => {
            let mut f = File::open(zip_path).map_err(|e| format!("{}: {e}", zip_path.display()))?;
            stream_zip_entry(&mut f, entry, io::sink())
        }
    }
}

fn copy_source(src: &DiscoveredSource, dst: &Path) -> Result<String, String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    match src {
        DiscoveredSource::File(p) => {
            let mut r = BufReader::new(File::open(p).map_err(|e| format!("{}: {e}", p.display()))?);
            let mut w = BufWriter::new(File::create(dst).map_err(|e| format!("{}: {e}", dst.display()))?);
            let mut hasher = Sha256::new();
            let mut buf = [0u8; 65536];
            loop {
                let n = r.read(&mut buf).map_err(|e| format!("read: {e}"))?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                w.write_all(&buf[..n]).map_err(|e| format!("write: {e}"))?;
            }
            w.flush().map_err(|e| format!("flush: {e}"))?;
            Ok(hasher.finalize_hex())
        }
        DiscoveredSource::Zip(zip_path, entry) => {
            let mut f = File::open(zip_path).map_err(|e| format!("{}: {e}", zip_path.display()))?;
            let w = BufWriter::new(File::create(dst).map_err(|e| format!("{}: {e}", dst.display()))?);
            stream_zip_entry(&mut f, entry, w)
        }
    }
}

/// Verifies Touhou 07 v1.00b assets from a directory or `.zip` archive.
pub fn verify_command(input: &Path) -> Result<(), String> {
    println!("Verifying Touhou 07 (東方妖々夢 ～ Perfect Cherry Blossom v1.00b) assets from: {}", input.display());
    let bundle = discover_source(input)?;

    let mut ok = true;
    match &bundle.th07_dat {
        Some(src) => {
            let hash = hash_source(src)?;
            if hash == SHA256_TH07_DAT {
                println!("  [OK]   Th07.dat  ({hash})");
            } else {
                println!("  [WARN] Th07.dat  ({hash}) — differs from official v1.00b ({SHA256_TH07_DAT})");
            }
        }
        None => {
            println!("  [MISS] Th07.dat (required)");
            ok = false;
        }
    }

    match &bundle.thbgm_dat {
        Some(src) => {
            let hash = hash_source(src)?;
            if hash == SHA256_THBGM_DAT {
                println!("  [OK]   Thbgm.dat ({hash})");
            } else {
                println!("  [WARN] Thbgm.dat ({hash}) — differs from official v1.00b ({SHA256_THBGM_DAT})");
            }
        }
        None => {
            println!("  [WARN] Thbgm.dat (missing — game will run without WAV BGM)");
        }
    }

    match &bundle.th07_exe {
        Some(src) => {
            let hash = hash_source(src)?;
            if hash == SHA256_TH07_EXE {
                println!("  [OK]   Th07.exe  ({hash}) [optional reference]");
            } else {
                println!("  [INFO] Th07.exe  ({hash}) [non-1.00b reference]");
            }
        }
        None => {
            println!("  [INFO] Th07.exe not present (optional reference check skipped)");
        }
    }

    if ok {
        println!("Verification complete.");
        Ok(())
    } else {
        Err("Missing required Touhou 07 assets (Th07.dat).".to_owned())
    }
}

/// Installs the `th07` binary, verified game assets, icon, and `.desktop`
/// launcher into `~/.local` (no root required).
pub fn install_command(input: &Path) -> Result<(), String> {
    let bundle = discover_source(input)?;
    let dat_src = bundle
        .th07_dat
        .as_ref()
        .ok_or_else(|| "Missing required Th07.dat in input path/archive".to_owned())?;

    let home = std::env::var("HOME").map_err(|_| "HOME environment variable not set".to_owned())?;
    let home = PathBuf::from(home);
    let data_dir = default_data_dir();
    let bin_dir = home.join(".local/bin");
    let icon_dir = home.join(".local/share/icons/hicolor/scalable/apps");
    let app_dir = home.join(".local/share/applications");

    fs::create_dir_all(&data_dir).map_err(|e| format!("{}: {e}", data_dir.display()))?;
    fs::create_dir_all(data_dir.join("replay")).map_err(|e| format!("replay dir: {e}"))?;
    fs::create_dir_all(&bin_dir).map_err(|e| format!("{}: {e}", bin_dir.display()))?;
    fs::create_dir_all(&icon_dir).map_err(|e| format!("{}: {e}", icon_dir.display()))?;
    fs::create_dir_all(&app_dir).map_err(|e| format!("{}: {e}", app_dir.display()))?;

    println!("Installing Th07.dat -> {}", data_dir.join("Th07.dat").display());
    let dat_hash = copy_source(dat_src, &data_dir.join("Th07.dat"))?;
    println!("  SHA-256: {dat_hash}");

    if let Some(bgm_src) = &bundle.thbgm_dat {
        println!("Installing Thbgm.dat -> {}", data_dir.join("Thbgm.dat").display());
        let bgm_hash = copy_source(bgm_src, &data_dir.join("Thbgm.dat"))?;
        println!("  SHA-256: {bgm_hash}");
    }

    let current_exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let bin_dst = bin_dir.join("th07");
    if current_exe != bin_dst {
        fs::copy(&current_exe, &bin_dst).map_err(|e| format!("copy binary: {e}"))?;
    }

    let icon_dst = icon_dir.join("th07-rs.svg");
    fs::write(&icon_dst, APP_ICON_SVG).map_err(|e| format!("write icon: {e}"))?;

    let desktop_dst = app_dir.join("th07-rs.desktop");
    let desktop_entry = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Touhou 07 ~ Perfect Cherry Blossom\n\
         Name[ja]=東方妖々夢 ～ Perfect Cherry Blossom\n\
         Comment=Pure-Rust translation of Touhou Youyoumu (v1.00b)\n\
         Exec={}\n\
         Icon=th07-rs\n\
         Terminal=false\n\
         Categories=Game;ArcadeGame;\n",
        bin_dst.display()
    );
    fs::write(&desktop_dst, desktop_entry).map_err(|e| format!("write desktop: {e}"))?;

    println!("Installed successfully:");
    println!("  Binary:  {}", bin_dst.display());
    println!("  Assets:  {}", data_dir.display());
    println!("  Icon:    {}", icon_dst.display());
    println!("  Desktop: {}", desktop_dst.display());
    Ok(())
}

/// Prints helpful instructions when `Th07.dat` cannot be found at startup.
pub fn print_missing_assets_help() {
    eprintln!(
        "Touhou 07 (東方妖々夢 ～ Perfect Cherry Blossom v1.00b) assets were not found.\n\
         \n\
         Required files (from your legal copy of Touhou 07):\n\
           - Th07.dat   (game data archive, PBG4)\n\
           - Thbgm.dat  (soundtrack archive, optional for silent mode)\n\
         \n\
         Install once from a folder or .zip:\n\
           th07 verify \"/path/to/TH07 ~ Perfect Cherry Blossom.zip\"\n\
           th07 install \"/path/to/TH07 ~ Perfect Cherry Blossom.zip\"\n\
         \n\
         Or run directly:\n\
           th07 --assets \"/path/to/TH07_folder\""
    );
}
