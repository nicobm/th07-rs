//! `Cirno-Labs/th07/src/debugprint.cpp` — no-op in release builds, like the
//! original.

/// Mirrors `DebugPrint(fmt, ...)`; only emits output in debug builds.
pub fn debug_print(args: std::fmt::Arguments<'_>) {
    #[cfg(debug_assertions)]
    println!("DEBUG: {args}");
    #[cfg(not(debug_assertions))]
    let _ = args;
}

#[macro_export]
macro_rules! debug_print {
    ($($arg:tt)*) => {
        $crate::debugprint::debug_print(format_args!($($arg)*))
    };
}
