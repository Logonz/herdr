use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::fork_call_home::run_isolated;
use super::harness::{app_dir_name, unique_test_dir};

/// The fixture session, cut down to its first `spaces` spaces with `selected` space chosen, so
/// each layout in a test has distinct bytes.
fn layout(spaces: usize, selected: usize) -> String {
    let mut layout: serde_json::Value = serde_json::from_str(include_str!(
        "../fixtures/session/current-herdr-session.json"
    ))
    .unwrap();
    layout["workspaces"]
        .as_array_mut()
        .unwrap()
        .truncate(spaces);
    layout["active"] = selected.into();
    layout["selected"] = selected.into();
    layout.to_string()
}

fn write_aged(path: &Path, content: &str, age: Duration) {
    fs::write(path, content).unwrap();
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - age)
        .unwrap();
}

fn files_in(directory: &Path) -> Vec<PathBuf> {
    fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect()
}

#[test]
fn recover_lists_saved_layouts_newest_first_and_restores_the_chosen_one() {
    let base = unique_test_dir();
    let session_dir = base.join("config").join(app_dir_name());
    let snapshots = session_dir.join("session-snapshots");
    let session_file = session_dir.join("session.json");
    fs::create_dir_all(&snapshots).unwrap();
    let (current, newer, older) = (layout(2, 0), layout(2, 1), layout(1, 0));
    fs::write(&session_file, &current).unwrap();
    write_aged(
        &snapshots.join(format!("session-{:039}-1-0.json", 2)),
        &newer,
        Duration::from_secs(3_600),
    );
    write_aged(
        &snapshots.join(format!("session-{:039}-1-0.json", 1)),
        &older,
        Duration::from_secs(7_200),
    );

    let list = run_isolated(&base, &["session", "recover"]);
    let stdout = String::from_utf8_lossy(&list.stdout);
    assert_eq!(list.status.code(), Some(0), "{stdout}");
    let newer_line = stdout.find(" 2 spaces").expect(&stdout);
    let older_line = stdout.find(" 1 spaces").expect(&stdout);
    assert!(newer_line < older_line, "newest must come first:\n{stdout}");
    assert_eq!(fs::read_to_string(&session_file).unwrap(), current);

    // Number 2 in that list is the older snapshot.
    let restore = run_isolated(&base, &["session", "recover", "--restore", "2"]);
    let stdout = String::from_utf8_lossy(&restore.stdout);
    assert_eq!(
        restore.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&restore.stderr)
    );
    assert_eq!(fs::read_to_string(&session_file).unwrap(), older);
    let kept = files_in(&session_dir.join("session-recovery"));
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(fs::read_to_string(&kept[0]).unwrap(), current);
    assert!(stdout.contains(&kept[0].display().to_string()), "{stdout}");

    // Undo by path, the stable way to name a layout.
    let undo = run_isolated(
        &base,
        &["session", "recover", "--restore", kept[0].to_str().unwrap()],
    );
    assert_eq!(
        undo.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&undo.stderr)
    );
    assert_eq!(fs::read_to_string(&session_file).unwrap(), current);

    let missing = run_isolated(&base, &["session", "recover", "--restore", "9"]);
    let stderr = String::from_utf8_lossy(&missing.stderr);
    assert_eq!(missing.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("no saved layout 9"), "{stderr}");
    assert_eq!(fs::read_to_string(&session_file).unwrap(), current);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn recover_refuses_a_session_that_does_not_exist() {
    let base = unique_test_dir();
    let session_dir = base.join("config").join(app_dir_name());
    fs::create_dir_all(&session_dir).unwrap();
    let saved = base.join("saved.json");
    fs::write(&saved, layout(1, 0)).unwrap();

    let restore = run_isolated(
        &base,
        &[
            "session",
            "recover",
            "wrok",
            "--restore",
            saved.to_str().unwrap(),
        ],
    );
    let stderr = String::from_utf8_lossy(&restore.stderr);
    assert_eq!(restore.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("there is no session wrok"), "{stderr}");
    assert!(!session_dir.join("sessions").join("wrok").exists());

    let _ = fs::remove_dir_all(&base);
}
