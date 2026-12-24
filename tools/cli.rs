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

#[test]
fn help_accepts_bare_help_alias() {
    let cwd = std::env::temp_dir().join(format!("th07_cli_help_{}", std::process::id()));
    std::fs::create_dir_all(&cwd).expect("create temp dir");
    for args in [&["-h"][..], &["--help"][..], &["help"][..]] {
        let output = Command::new(env!("CARGO_BIN_EXE_th07"))
            .env_clear()
            .current_dir(&cwd)
            .args(args)
            .output()
            .expect("run help");
        assert!(output.status.success(), "help {args:?} failed");
        assert!(stdout(&output).contains("USAGE:"));
    }
    let _ = std::fs::remove_dir_all(&cwd);
}

#[test]
fn usage_errors_exit_with_code_two() {
    let cwd = std::env::temp_dir().join(format!("th07_cli_usage_{}", std::process::id()));
    std::fs::create_dir_all(&cwd).expect("create temp dir");
    for args in [&["--unknown"][..], &["--assets="][..], &["--assets"][..]] {
        let output = Command::new(env!("CARGO_BIN_EXE_th07"))
            .env_clear()
            .current_dir(&cwd)
            .args(args)
            .output()
            .expect("run invalid CLI");
        assert_eq!(output.status.code(), Some(2), "args {args:?}");
    }
    let _ = std::fs::remove_dir_all(&cwd);
}
