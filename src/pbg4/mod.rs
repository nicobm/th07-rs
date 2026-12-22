//! PBG4 archive format and LZSS compression/decompression.
//! `lzss` is translated from `Cirno-Labs/th07/src/lzss.cpp`; the archive
//! reader is pending the Cirno-Labs rewrite of `archive.cpp`.

pub use crate::archive;
pub use crate::archive::{Pbg4Archive, Pbg4Entry, PBG4_MAGIC};
pub use crate::lzss;
pub use crate::lzss::{compress, decompress};
