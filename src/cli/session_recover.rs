//! `herdr session recover`: lists a session's saved layouts and puts one back as its
//! `session.json`. Fork addition, see FORK_LOG.md.
//!
//! Restoring stops the session first: a server saves `session.json` when it stops, which would
//! overwrite the restored file. There is deliberately no way to add a layout to a running
//! server. Recovering an old layout is a reason to restart it anyway.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::persist::SessionSnapshot;

const USAGE: &str = "usage: herdr session recover [<name>] [--restore <number|path>]";

/// Long help, shared by `herdr session recover --help` and the clap spec.
pub(super) const HELP: &str = "\
Without --restore, lists the layouts herdr saved for the session, newest first, with
when each was saved, how many spaces and panes it holds, and its file. Nothing changes.

With --restore, puts one back as the session's layout:
  1. stops the session if it is running, which closes every pane in it
  2. keeps the current session.json in session-recovery/, so it can be restored too
  3. writes the chosen layout as session.json
Then start herdr as usual. Agents with a saved session resume where they can.

--restore takes a number from the latest list, or a file path. Numbers shift whenever
a layout is saved, including by --restore itself, so list again or use the path.

Without <name>, the session is the one herdr would use here: --session, then
HERDR_SESSION, then the default session.

Where saved layouts come from, all beside session.json:
  recovery   session-recovery/   written when several panes exit at once, and by
                                 --restore before it replaces session.json
  snapshot   session-snapshots/  rolling history, at most one every 15 minutes
  unloaded   session-backups/    session files a server could not load

Run it from a terminal outside herdr. Stopping the session from one of its own panes
would end this command before it finishes.

Examples:
  herdr session recover              list the current session's saved layouts
  herdr session recover --restore 1  restore the newest one
  herdr session recover work         list the layouts of the session named work";

const SOURCES: [(&str, &str); 3] = [
    ("session-recovery", "recovery"),
    ("session-snapshots", "snapshot"),
    ("session-backups", "unloaded"),
];

struct SavedLayout {
    path: PathBuf,
    kind: &'static str,
    modified: SystemTime,
    /// Spaces and panes, or `None` when the file does not load as a layout.
    counts: Option<(usize, usize)>,
}

struct Args {
    name: Option<String>,
    restore: Option<String>,
}

pub(super) fn run(args: &[String]) -> std::io::Result<i32> {
    let args = match parse(args) {
        Ok(args) => args,
        Err(code) => return Ok(code),
    };
    // Without a name, the session herdr would use here: `--session`, `HERDR_SESSION`, or default.
    let target = match args.name.as_deref() {
        Some(name) => match crate::session::parse_target_name(name) {
            Ok(target) => target,
            Err(message) => {
                eprintln!("{message}");
                return Ok(2);
            }
        },
        None => crate::session::active_name(),
    };
    let session_dir = crate::session::data_dir_for(target.as_deref());
    let layouts = saved_layouts(&session_dir);

    let Some(choice) = args.restore else {
        print_layouts(&layouts, target.as_deref(), &session_dir);
        return Ok(0);
    };
    match restore(target.as_deref(), &session_dir, &choice, &layouts) {
        Ok(message) => {
            println!("{message}");
            Ok(0)
        }
        Err(message) => {
            eprintln!("{message}");
            Ok(1)
        }
    }
}

fn parse(args: &[String]) -> Result<Args, i32> {
    let mut parsed = Args {
        name: None,
        restore: None,
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "help" | "--help" | "-h" => {
                println!("{USAGE}\n\n{HELP}");
                return Err(0);
            }
            "--restore" => match args.next() {
                Some(value) if parsed.restore.is_none() => parsed.restore = Some(value.clone()),
                _ => {
                    eprintln!("{USAGE}");
                    return Err(2);
                }
            },
            value if !value.starts_with('-') && parsed.name.is_none() => {
                parsed.name = Some(value.to_owned());
            }
            _ => {
                eprintln!("{USAGE}");
                return Err(2);
            }
        }
    }
    Ok(parsed)
}

/// Every saved layout of the session, newest first. The numbers `--restore` takes index this.
fn saved_layouts(session_dir: &Path) -> Vec<SavedLayout> {
    let mut layouts = Vec::new();
    for (directory, kind) in SOURCES {
        let Ok(entries) = std::fs::read_dir(session_dir.join(directory)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            // Skips in-progress `.json.tmp` and `.pending` files.
            let is_layout = path
                .extension()
                .is_some_and(|extension| extension == "json")
                && entry.file_type().is_ok_and(|file_type| file_type.is_file());
            let Ok(modified) = entry.metadata().and_then(|metadata| metadata.modified()) else {
                continue;
            };
            if is_layout {
                let counts = read_layout(&path).ok().map(|(_, layout)| counts(&layout));
                layouts.push(SavedLayout {
                    path,
                    kind,
                    modified,
                    counts,
                });
            }
        }
    }
    layouts.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| b.path.cmp(&a.path))
    });
    layouts
}

/// The file's content and its parsed layout. Parsed as the server would load it, so a layout that
/// lists as restorable also starts.
fn read_layout(path: &Path) -> Result<(String, SessionSnapshot), String> {
    let content = std::fs::read_to_string(path)
        .map_err(|err| format!("cannot read {}: {err}", path.display()))?;
    let layout = crate::persist::parse_session_file(&content)
        .map_err(|err| format!("{} does not load as a herdr layout: {err}", path.display()))?;
    Ok((content, layout))
}

fn counts(layout: &SessionSnapshot) -> (usize, usize) {
    let panes = layout
        .workspaces
        .iter()
        .flat_map(|workspace| &workspace.tabs)
        .map(|tab| tab.panes.len())
        .sum();
    (layout.workspaces.len(), panes)
}

fn print_layouts(layouts: &[SavedLayout], target: Option<&str>, session_dir: &Path) {
    let name = target.unwrap_or("default");
    if layouts.is_empty() {
        println!(
            "no saved layouts for session {name} in {}",
            session_dir.display()
        );
        return;
    }
    println!("saved layouts for session {name}, newest first (times in UTC):");
    let now = SystemTime::now();
    for (index, layout) in layouts.iter().enumerate() {
        let counts = match layout.counts {
            Some((spaces, panes)) => format!("{spaces:>3} spaces {panes:>4} panes"),
            None => format!("{:<20}", "does not load"),
        };
        let file = layout
            .path
            .strip_prefix(session_dir)
            .unwrap_or(&layout.path);
        println!(
            "{:>4}  {}  {:<8}  {counts}  {}",
            index + 1,
            describe_time(layout.modified, now),
            layout.kind,
            file.display(),
        );
    }
    let name_arg = target.map(|name| format!(" {name}")).unwrap_or_default();
    println!();
    // Numbers move as layouts are saved, so a path is the stable way to name one.
    println!("restore one with: herdr session recover{name_arg} --restore <number|path>");
    println!("see `herdr session recover --help` for what restoring does");
}

fn describe_time(modified: SystemTime, now: SystemTime) -> String {
    let utc = time::OffsetDateTime::from(modified);
    let age = now.duration_since(modified).unwrap_or_default().as_secs();
    let age = match age {
        0..3_600 => format!("{}m ago", age / 60),
        3_600..86_400 => format!("{}h ago", age / 3_600),
        _ => format!("{}d ago", age / 86_400),
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02} {age:>8}",
        utc.year(),
        u8::from(utc.month()),
        utc.day(),
        utc.hour(),
        utc.minute()
    )
}

/// Stops the session if needed and swaps the chosen layout in. Returns what to tell the user.
fn restore(
    target: Option<&str>,
    session_dir: &Path,
    choice: &str,
    layouts: &[SavedLayout],
) -> Result<String, String> {
    let path = match choice.parse::<usize>() {
        Ok(number) => number
            .checked_sub(1)
            .and_then(|index| layouts.get(index))
            .map(|layout| layout.path.clone())
            .ok_or_else(|| {
                format!("no saved layout {number}; run `herdr session recover` to list them")
            })?,
        Err(_) => PathBuf::from(choice),
    };
    let name = target.unwrap_or("default");
    // A mistyped name would otherwise create a new session holding the restored layout.
    if !session_dir.is_dir() {
        return Err(format!(
            "there is no session {name} at {}",
            session_dir.display()
        ));
    }
    // Read before anything changes, then restore these exact bytes.
    let (content, layout) = read_layout(&path)?;
    if layout.workspaces.is_empty() {
        return Err(format!("{} has no spaces to restore", path.display()));
    }

    let info = crate::session::session_info(target);
    // "Not running" must be certain: a live server would overwrite the restored file on exit.
    if let Some(error) = info.connection_error {
        return Err(format!(
            "cannot tell whether session {name} is running ({error}). Stop it with `{}`, then \
             try again.",
            crate::session::stop_command_for(target)
        ));
    }
    if info.running {
        if std::env::var(crate::HERDR_ENV_VAR).as_deref() == Ok(crate::HERDR_ENV_VALUE) {
            return Err(format!(
                "session {name} is running, and this terminal is inside herdr. Stopping it from \
                 one of its own panes would end this command halfway. Run this from a terminal \
                 outside herdr, or stop the session first with `{}`.",
                crate::session::stop_command_for(target)
            ));
        }
        crate::session::stop_session(target)?;
        println!("stopped session {name}");
    }

    let session_file = session_dir.join("session.json");
    let kept = crate::persist::replace_session_for_recover(&session_file, content.as_bytes())
        .map_err(|err| format!("failed to restore {}: {err}", path.display()))?;
    let (spaces, panes) = counts(&layout);
    let start = match target {
        Some(name) => format!("herdr session attach {name}"),
        None => "herdr".to_owned(),
    };
    let kept = kept
        .map(|copy| format!("\nthe previous session.json is kept as {}", copy.display()))
        .unwrap_or_default();
    Ok(format!(
        "restored {} as the layout of session {name} ({spaces} spaces, {panes} panes){kept}\n\
         start it with `{start}`",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn describes_times_in_utc_with_their_age() {
        // 2026-12-02 02:16:00 UTC.
        let saved = SystemTime::UNIX_EPOCH + Duration::from_secs(1_796_177_760);
        let later = saved + Duration::from_secs(6 * 3_600 + 59);

        assert_eq!(describe_time(saved, later), "2026-12-02 02:16   6h ago");
        assert_eq!(
            describe_time(saved, saved + Duration::from_secs(59)),
            "2026-12-02 02:16   0m ago"
        );
        assert_eq!(
            describe_time(saved, saved + Duration::from_secs(3 * 86_400)),
            "2026-12-02 02:16   3d ago"
        );
    }
}
