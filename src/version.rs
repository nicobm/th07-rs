//! Build/version identity printed by `th07 --version`.

/// Project version from the repository-root `VERSION` file.
pub const VERSION: &str = env!("TH07_VERSION");

/// Short git commit embedded at build time, with `-dirty` when tracked files
/// were modified, or `unknown` when built outside a git checkout.
pub const GIT_COMMIT: &str = env!("TH07_GIT_COMMIT");

/// Single-line terminal version label.
pub fn label() -> String {
    format!("th07 {VERSION} (commit {GIT_COMMIT})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_label_contains_package_and_build_identity() {
        let text = label();
        assert_eq!(text, format!("th07 {VERSION} (commit {GIT_COMMIT})"));
        assert_eq!(
            VERSION,
            env!("CARGO_PKG_VERSION"),
            "root VERSION and Cargo.toml package version must stay in sync"
        );
        assert!(text.starts_with("th07 "));
        assert!(text.contains(" (commit "));
        assert!(text.ends_with(')'));
    }
}
