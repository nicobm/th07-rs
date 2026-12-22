//! `DatArchive` PBG4 reader matching `Cirno-Labs/th07/src/archive.cpp`
//! (`Pbg4Archive` is the legacy public name of `DatArchive`).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use super::lzss;

pub const PBG4_MAGIC: [u8; 4] = *b"PBG4";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pbg4Entry {
    pub filename: String,
    pub data_offset: u32,
    pub compressed_size: u32,
    pub decompressed_size: u32,
    /// `DatArchiveEntry::checksum`.
    pub checksum: u32,
}

#[derive(Clone, Debug)]
pub struct Pbg4Archive {
    path: PathBuf,
    entries: Vec<Pbg4Entry>,
    header_offset: u32,
}

impl Pbg4Archive {
    /// Opens and parses a PBG4 archive (such as `Th07.dat`).
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, String> {
        let path = path.as_ref().to_path_buf();
        let mut file = File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let file_size = file
            .metadata()
            .map_err(|e| format!("{}: {e}", path.display()))?
            .len();

        if file_size < 16 {
            return Err(format!("{}: file too small for PBG4 header", path.display()));
        }

        let mut header = [0u8; 16];
        file.read_exact(&mut header)
            .map_err(|e| format!("{}: {e}", path.display()))?;

        if header[0..4] != PBG4_MAGIC {
            return Err(format!("{}: invalid PBG4 magic", path.display()));
        }

        let num_entries = i32::from_le_bytes([header[4], header[5], header[6], header[7]]);
        if num_entries <= 0 {
            return Err(format!("{}: invalid entry count {num_entries}", path.display()));
        }
        let header_offset = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
        let decompressed_table_size =
            u32::from_le_bytes([header[12], header[13], header[14], header[15]]);

        if u64::from(header_offset) >= file_size {
            return Err(format!(
                "{}: header offset {header_offset} >= file size {file_size}",
                path.display()
            ));
        }

        let compressed_table_len = (file_size - u64::from(header_offset)) as usize;
        file.seek(SeekFrom::Start(u64::from(header_offset)))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let mut compressed_table = vec![0u8; compressed_table_len];
        file.read_exact(&mut compressed_table)
            .map_err(|e| format!("{}: {e}", path.display()))?;

        let table_bytes = lzss::decompress(&compressed_table, decompressed_table_size as usize);
        let entries = parse_entries(&table_bytes, num_entries as usize, header_offset)?;

        Ok(Self {
            path,
            entries,
            header_offset,
        })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub fn header_offset(&self) -> u32 {
        self.header_offset
    }

    #[must_use]
    pub fn entries(&self) -> &[Pbg4Entry] {
        &self.entries
    }

    #[must_use]
    pub fn find_entry(&self, name: &str) -> Option<&Pbg4Entry> {
        let clean = name.trim_start_matches("./").trim_start_matches('/');
        self.entries
            .iter()
            .find(|e| e.filename.eq_ignore_ascii_case(clean))
    }

    #[must_use]
    pub fn get_entry_size(&self, name: &str) -> Option<u32> {
        self.find_entry(name).map(|e| e.decompressed_size)
    }

    /// Reads and LZSS-decompresses a single entry from the archive.
    pub fn read_entry(&self, name: &str) -> Result<Vec<u8>, String> {
        let entry = self
            .find_entry(name)
            .ok_or_else(|| format!("PBG4 entry not found: {name}"))?;

        let mut file = File::open(&self.path)
            .map_err(|e| format!("{}: {e}", self.path.display()))?;
        file.seek(SeekFrom::Start(u64::from(entry.data_offset)))
            .map_err(|e| format!("{}: {e}", self.path.display()))?;
        let mut compressed = vec![0u8; entry.compressed_size as usize];
        file.read_exact(&mut compressed)
            .map_err(|e| format!("{}: {e}", self.path.display()))?;

        let decompressed = lzss::decompress(&compressed, entry.decompressed_size as usize);
        if decompressed.len() != entry.decompressed_size as usize {
            return Err(format!(
                "PBG4 entry {name}: expected {} bytes, got {}",
                entry.decompressed_size,
                decompressed.len()
            ));
        }
        Ok(decompressed)
    }
}

fn parse_entries(data: &[u8], count: usize, header_offset: u32) -> Result<Vec<Pbg4Entry>, String> {
    let mut raw = Vec::with_capacity(count);
    let mut cursor = 0usize;

    for i in 0..count {
        let nul = data[cursor..]
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| format!("PBG4 table truncated at filename {i}"))?;
        let filename = String::from_utf8_lossy(&data[cursor..cursor + nul]).into_owned();
        cursor += nul + 1;
        if cursor + 12 > data.len() {
            return Err(format!("PBG4 table truncated at metadata {i}"));
        }
        let data_offset = u32::from_le_bytes([
            data[cursor],
            data[cursor + 1],
            data[cursor + 2],
            data[cursor + 3],
        ]);
        let decompressed_size = u32::from_le_bytes([
            data[cursor + 4],
            data[cursor + 5],
            data[cursor + 6],
            data[cursor + 7],
        ]);
        let checksum = u32::from_le_bytes([
            data[cursor + 8],
            data[cursor + 9],
            data[cursor + 10],
            data[cursor + 11],
        ]);
        cursor += 12;
        raw.push((filename, data_offset, decompressed_size, checksum));
    }

    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let next_offset = if i + 1 < count {
            raw[i + 1].1
        } else {
            header_offset
        };
        let compressed_size = next_offset.saturating_sub(raw[i].1);
        entries.push(Pbg4Entry {
            filename: raw[i].0.clone(),
            data_offset: raw[i].1,
            compressed_size,
            decompressed_size: raw[i].2,
            checksum: raw[i].3,
        });
    }

    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_pbg4_roundtrip() {
        let payload_a = "Hello from 東方妖々夢　～ Perfect Cherry Blossom.".as_bytes();
        let payload_b = b"CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC";
        let comp_a = lzss::compress(payload_a);
        let comp_b = lzss::compress(payload_b);

        let off_a = 16u32;
        let off_b = off_a + comp_a.len() as u32;
        let header_off = off_b + comp_b.len() as u32;

        let mut table = Vec::new();
        table.extend_from_slice(b"hello.txt\0");
        table.extend_from_slice(&off_a.to_le_bytes());
        table.extend_from_slice(&(payload_a.len() as u32).to_le_bytes());
        table.extend_from_slice(&0u32.to_le_bytes());
        table.extend_from_slice(b"cherry.bin\0");
        table.extend_from_slice(&off_b.to_le_bytes());
        table.extend_from_slice(&(payload_b.len() as u32).to_le_bytes());
        table.extend_from_slice(&0u32.to_le_bytes());

        let comp_table = lzss::compress(&table);

        let mut blob = Vec::new();
        blob.extend_from_slice(&PBG4_MAGIC);
        blob.extend_from_slice(&2i32.to_le_bytes());
        blob.extend_from_slice(&header_off.to_le_bytes());
        blob.extend_from_slice(&(table.len() as u32).to_le_bytes());
        blob.extend_from_slice(&comp_a);
        blob.extend_from_slice(&comp_b);
        blob.extend_from_slice(&comp_table);

        let tmp = std::env::temp_dir().join("th07_test_pbg4.dat");
        std::fs::write(&tmp, &blob).expect("write temp pbg4");

        let arc = Pbg4Archive::open(&tmp).expect("open pbg4");
        assert_eq!(arc.entries().len(), 2);
        assert_eq!(arc.read_entry("HELLO.TXT").expect("read HELLO.TXT"), payload_a);
        assert_eq!(arc.read_entry("cherry.bin").expect("read cherry.bin"), payload_b);
        let _ = std::fs::remove_file(&tmp);
    }
}
