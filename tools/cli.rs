//! CLI integration checks that do not require game assets.

use std::process::Command;

fn stdout(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn version_reports_package_and_commit_without_assets() {
    let cwd = std::env::temp_dir().join(format!("th07_cli_version_{}", std::process::id()));
    std::fs::create_dir_all(&cwd).expect("create temp dir");
    for args in [&["--version"][..], &["-V"][..], &["version"][..]] {
        let output = Command::new(env!("CARGO_BIN_EXE_th07"))
            .env_clear()
            .current_dir(&cwd)
            .args(args)
            .output()
            .expect("run version");
        assert!(
            output.status.success(),
            "version {args:?} failed: {}",
            stderr(&output)
        );
        let text = stdout(&output);
        assert_eq!(text.trim_end(), th07::version::label());
        assert!(text.contains(th07::version::VERSION));
        assert!(text.contains(th07::version::GIT_COMMIT));
    }
    let _ = std::fs::remove_dir_all(&cwd);
}
