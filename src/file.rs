//! `Cirno-Labs/th07/src/file.cpp` `File` implementation using safe Rust I/O.

use std::fs::{File as StdFile, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    Read,
    Write,
}

/// Safe equivalent of the C++ `File` class (`handle` + `access`).
#[derive(Debug, Default)]
pub struct File {
    handle: Option<StdFile>,
    access: Option<Access>,
}

impl File {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens `path` in the first mode character `r`, `w` or `a`, matching
    /// `File::Open`.
    pub fn open(&mut self, path: &str, mode: &str) -> bool {
        self.close();
        let mut append = false;
        let mut chosen = None;
        for byte in mode.bytes() {
            match byte {
                b'r' => {
                    self.access = Some(Access::Read);
                    chosen = Some(false);
                    break;
                }
                b'w' => {
                    let _ = std::fs::remove_file(path);
                    self.access = Some(Access::Write);
                    chosen = Some(false);
                    break;
                }
                b'a' => {
                    append = true;
                    self.access = Some(Access::Write);
                    chosen = Some(true);
                    break;
                }
                _ => {}
            }
        }
        let Some(append_mode) = chosen else {
            self.access = None;
            return false;
        };
        let mut options = OpenOptions::new();
        if self.access == Some(Access::Read) {
            options.read(true);
        } else {
            options.write(true).create(true);
            if append_mode {
                options.append(true);
            } else {
                options.truncate(true);
            }
        }
        match options.open(path) {
            Ok(file) => {
                self.handle = Some(file);
                if append
                    && let Some(handle) = self.handle.as_mut()
                {
                    let _ = handle.seek(SeekFrom::End(0));
                }
                true
            }
            Err(_) => {
                self.handle = None;
                self.access = None;
                false
            }
        }
    }

    pub fn close(&mut self) {
        if self.handle.is_some() {
            self.handle = None;
            self.access = None;
        }
    }

    /// `File::Read`: returns the number of bytes read, or 0 on error/wrong mode.
    pub fn read(&mut self, buffer: &mut [u8]) -> u32 {
        if self.access != Some(Access::Read) {
            return 0;
        }
        let Some(file) = self.handle.as_mut() else {
            return 0;
        };
        match file.read(buffer) {
            Ok(read) => read as u32,
            Err(_) => 0,
        }
    }

    /// `File::Write`: true only when every byte was written.
    pub fn write(&mut self, buffer: &[u8]) -> bool {
        if self.access != Some(Access::Write) {
            return false;
        }
        let Some(file) = self.handle.as_mut() else {
            return false;
        };
        file.write_all(buffer).is_ok()
    }

    /// `File::Tell`: current file offset, or 0 with no open handle.
    pub fn tell(&mut self) -> u32 {
        let Some(file) = self.handle.as_mut() else {
            return 0;
        };
        file.stream_position()
            .ok()
            .and_then(|pos| u32::try_from(pos).ok())
            .unwrap_or(0)
    }

    /// `File::GetSize`.
    pub fn get_size(&self) -> u32 {
        let Some(file) = self.handle.as_ref() else {
            return 0;
        };
        file.metadata()
            .ok()
            .and_then(|meta| u32::try_from(meta.len()).ok())
            .unwrap_or(0)
    }

    /// `File::Seek(offset, origin)` with Win32 origins 0/1/2.
    pub fn seek(&mut self, offset: i32, origin: u32) -> bool {
        let Some(file) = self.handle.as_mut() else {
            return false;
        };
        let position = match origin {
            0 => SeekFrom::Start(u64::from(offset.max(0) as u32)),
            1 => SeekFrom::Current(i64::from(offset)),
            2 => SeekFrom::End(i64::from(offset)),
            _ => return false,
        };
        let _ = file.seek(position);
        true
    }

    /// `File::ReadAll(max_size)`: reads the whole file when its size is at
    /// most `max_size`, restoring the previous offset on success.
    pub fn read_all(&mut self, max_size: u32) -> Option<Vec<u8>> {
        if self.access != Some(Access::Read) {
            return None;
        }
        let size = self.get_size();
        if size > max_size {
            return None;
        }
        let position = self.tell();
        if !self.seek(0, 0) {
            return None;
        }
        let mut buffer = vec![0u8; size as usize];
        if self.read(&mut buffer) == 0 {
            return None;
        }
        self.seek(position as i32, 0);
        Some(buffer)
    }
}

impl Drop for File {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> String {
        std::env::temp_dir()
            .join(format!("th07_file_{}_{name}", std::process::id()))
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn write_read_append_and_read_all_match_file_cpp() {
        let path = temp_path("roundtrip.bin");
        let _ = std::fs::remove_file(&path);

        let mut file = File::new();
        assert!(file.open(&path, "w"));
        assert!(file.write(b"abc"));
        assert_eq!(file.tell(), 3);
        assert_eq!(file.get_size(), 3);
        file.close();

        assert!(file.open(&path, "a"));
        assert!(file.write(b"de"));
        file.close();

        assert!(file.open(&path, "r"));
        let mut buf = [0u8; 2];
        assert_eq!(file.read(&mut buf), 2);
        assert_eq!(&buf, b"ab");
        assert!(file.seek(0, 0));
        assert_eq!(file.read_all(16).as_deref(), Some(&b"abcde"[..]));
        assert_eq!(file.read(&mut buf), 2);
        assert_eq!(&buf, b"ab");
        assert!(file.read_all(4).is_none());
        file.close();

        assert!(!file.open(&path, "?"));
        let _ = std::fs::remove_file(&path);
    }
}
