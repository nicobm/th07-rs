//! Byte-exact binary format verification tests for Touhou 07 (`PBG4`, `LZSS`,
//! `Th07.cfg`, `T7RP` replay headers, `thbgm.fmt` 52-byte records).

use th07::archive::PBG4_MAGIC;
use th07::lzss::{compress, decompress};
use th07::replay::{
    decrypt_replay_payload, encrypt_replay_payload, replay_checksum, ReplayHeader, Th07Config,
    CFG_SIZE, REPLAY_HEADER_SIZE, REPLAY_MAGIC,
};
use th07::sound::{ThBgmFormat, THBGM_FMT_RECORD_SIZE};

#[test]
fn struct_sizes_match_th07_decomp_c_asserts() {
    assert_eq!(std::mem::size_of::<Th07Config>(), 0x38);
    assert_eq!(CFG_SIZE, 0x38);
    assert_eq!(std::mem::size_of::<ReplayHeader>(), 0x54);
    assert_eq!(REPLAY_HEADER_SIZE, 0x54);
    assert_eq!(THBGM_FMT_RECORD_SIZE, 0x34);
    assert_eq!(&PBG4_MAGIC, b"PBG4");
    assert_eq!(&REPLAY_MAGIC, b"T7RP");
}

#[test]
fn lzss_roundtrip_matches_pbg4_codec() {
    let mut data = Vec::with_capacity(4096);
    for i in 0..4096u32 {
        data.push(((i * 7 + (i >> 3)) & 0xff) as u8);
    }
    let packed = compress(&data);
    let unpacked = decompress(&packed, data.len());
    assert_eq!(unpacked, data);
}

#[test]
fn th07_cfg_roundtrip_exact_56_bytes() {
    let cfg = Th07Config::default();
    let raw = cfg.to_bytes();
    assert_eq!(raw.len(), 56);
    assert_eq!(Th07Config::from_bytes(&raw).expect("valid Th07.cfg"), cfg);
}

#[test]
fn replay_obfuscation_and_checksum() {
    let orig = "T7RP 東方妖々夢　～ Perfect Cherry Blossom.".as_bytes().to_vec();
    let header = [0u8; REPLAY_HEADER_SIZE];
    let csum = replay_checksum(&header, &orig);
    let mut buf = orig.clone();
    encrypt_replay_payload(&mut buf, 0x3c);
    assert_ne!(buf, orig);
    decrypt_replay_payload(&mut buf, 0x3c);
    assert_eq!(buf, orig);
    assert_eq!(replay_checksum(&header, &buf), csum);
}

#[test]
fn thbgm_fmt_record_parsing() {
    let mut rec = [0u8; THBGM_FMT_RECORD_SIZE];
    rec[..11].copy_from_slice(b"th07_13.wav");
    rec[16..20].copy_from_slice(&0x0010_0000u32.to_le_bytes());
    rec[24..28].copy_from_slice(&441_000u32.to_le_bytes());
    rec[28..32].copy_from_slice(&4_410_000u32.to_le_bytes());
    rec[32..34].copy_from_slice(&1u16.to_le_bytes());
    rec[34..36].copy_from_slice(&2u16.to_le_bytes());
    rec[36..40].copy_from_slice(&44_100u32.to_le_bytes());
    rec[44..46].copy_from_slice(&4u16.to_le_bytes());
    rec[46..48].copy_from_slice(&16u16.to_le_bytes());
    let parsed = ThBgmFormat::parse_table(&rec);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].name, "th07_13.wav");
    assert_eq!(parsed[0].start_offset, 0x0010_0000);
}
