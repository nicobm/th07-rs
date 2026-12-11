//! PBG4 archive format and LZSS compression/decompression, translated from
//! `some100/th07/src/th07/pbg4/` (`Pbg4Archive.cpp`, `Lzss.cpp`).

pub mod archive;
pub mod lzss;

pub use archive::{Pbg4Archive, Pbg4Entry, PBG4_MAGIC};
pub use lzss::{compress, decompress};
