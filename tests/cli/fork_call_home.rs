use std::path::Path;
use std::process::{Command, Output};

use super::harness::{app_dir_name, unique_test_dir};

/// Runs the herdr binary with config, state, and runtime dirs under `base`, outside any herdr.
pub(super) fn run_isolated(base: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_herdr"))
        .args(args)
        .env("XDG_CONFIG_HOME", base.join("config"))
        .env("XDG_STATE_HOME", base.join("state"))
        .env("XDG_RUNTIME_DIR", base.join("runtime"))
        .env_remove("HERDR_SOCKET_PATH")
        .env_remove("HERDR_CLIENT_SOCKET_PATH")
        .env_remove("HERDR_ENV")
        .env_remove("HERDR_SESSION")
        .output()
        .expect("herdr should run")
}

#[test]
fn update_commands_refuse_without_changing_config() {
    let base = unique_test_dir();

    let cases: [(&[&str], &str); 3] = [
        (&["update"], "self-update is disabled in this fork"),
        (
            &["channel", "set", "preview"],
            "update channels are disabled in this fork",
        ),
        (
            &["server", "update-agent-manifests"],
            "remote manifest updates are disabled in this fork",
        ),
    ];
    for (args, expected_error) in cases {
        let output = run_isolated(&base, args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {stderr}");
        assert!(stderr.contains(expected_error), "{args:?}: {stderr}");
    }

    // `channel set` used to persist the channel before attempting the download.
    let config = base.join("config").join(app_dir_name()).join("config.toml");
    assert!(!config.exists(), "{} was written", config.display());

    let _ = std::fs::remove_dir_all(&base);
}
