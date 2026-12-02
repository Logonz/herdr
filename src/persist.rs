//! Session persistence — save/restore workspaces, layouts, and working directories.
//!
//! Stored at `~/.config/herdr/session.json`.
//! Optional pane screen history is stored separately at `session-history.json`.
//! Installed plugins are persisted separately at `plugins.json`.

mod io;
pub mod plugin_registry;
mod restore;
mod snapshot;
mod writer;

pub use self::io::{clear_history, load, load_history};
pub use self::restore::restore;
pub(crate) use self::restore::restored_worktree_space_membership;
#[cfg(unix)]
pub use self::restore::{handoff_pane_aliases, restore_handoff};
pub use self::snapshot::{
    capture, capture_history, DirectionSnapshot, LayoutSnapshot, SessionHistorySnapshot,
    SessionSnapshot, TabSnapshot, WorkspaceSnapshot,
};
pub(crate) use self::writer::{preserve_exit_burst, replace_session_for_recover, SessionWriter};

/// Parses a session file the way the server loads `session.json`: older formats migrate, newer
/// versions are refused. Fork addition for `herdr session recover`, see FORK_LOG.md.
pub(crate) fn parse_session_file(content: &str) -> Result<SessionSnapshot, String> {
    snapshot::parse_snapshot(content)
}
