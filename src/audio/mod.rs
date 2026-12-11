//! Port of `src/zwave.hpp` / `src/zwave.cpp`: the DirectSound framework used
//! by th07 for sound effects and streamed music.
//!
//! `zwave` holds the four original classes; `dsound_shim` holds the small
//! DirectSound/WinMM stand-ins they call into.

pub mod dsound_shim;
pub mod output;
pub mod zwave;

pub use dsound_shim::*;
pub use zwave::*;
