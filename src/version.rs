//! Build identity printed by `th07 --version`.

/// Short git commit embedded at build time, with `-dirty` when tracked files
/// were modified, or `unknown` when built outside a git checkout.
pub const GIT_COMMIT: &str = env!("TH07_GIT_COMMIT");

/// Single-line terminal build label.
#[must_use]
pub fn label() -> String {
    format!("th07 (commit {GIT_COMMIT})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_label_contains_build_identity() {
        let text = label();
        assert_eq!(text, format!("th07 (commit {GIT_COMMIT})"));
        assert!(text.starts_with("th07 (commit "));
        assert!(text.ends_with(')'));
    }
}
