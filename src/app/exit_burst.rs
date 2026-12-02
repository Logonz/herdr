//! Keeps a recovery copy of the layout when several panes exit on their own at once.
//!
//! Something outside herdr can kill every pane's process together: a system update, a crashed
//! console host. Herdr sees ordinary exits, removes each pane and then each empty space, and the
//! next autosave replaces the layout. This spots such a burst and writes the layout from just
//! before its first exit to `session-recovery/` beside `session.json`. `herdr session recover`
//! lists it and puts it back.
//!
//! Only exits herdr did not cause count. Closing a pane through herdr removes it from the layout
//! before its process ends, so its exit never reaches `note_pane_exit_for_recovery` with the pane
//! still present. Fork addition, see FORK_LOG.md.

use std::time::{Duration, Instant};

use super::App;

/// The longest gap between exits that still builds up a burst.
const GAP: Duration = Duration::from_secs(2);
/// Exits, each within `GAP` of the one before, that make a burst. Nobody types `exit` in three
/// panes that fast. In the incident that prompted this, 15 panes ended within 60 ms.
const THRESHOLD: usize = 3;
/// After a burst fires, exits keep belonging to it until this long passes without one. The
/// incident had stragglers up to 3 s apart for 11 s. A new burst there would capture a layout
/// already missing the first cluster, and its file would be the newest and the worst.
const QUIET: Duration = Duration::from_secs(30);

/// Groups pane exits into bursts. `T` is the layout type, generic so tests can use markers.
pub(super) struct ExitBurst<T> {
    current: Option<Burst<T>>,
}

struct Burst<T> {
    last_exit: Instant,
    exits: usize,
    fired: bool,
    /// The layout before the burst's first exit, until it is handed out.
    before: Option<T>,
}

impl<T> Default for ExitBurst<T> {
    fn default() -> Self {
        Self { current: None }
    }
}

impl<T> ExitBurst<T> {
    /// Records one exit at `now`. `capture` reads the layout before this exit is applied, and only
    /// runs for the first exit of a burst. Returns that first layout once per burst, when it
    /// reaches `THRESHOLD` exits.
    pub(super) fn record(&mut self, now: Instant, capture: impl FnOnce() -> T) -> Option<T> {
        let ended = self.current.as_ref().is_none_or(|burst| {
            let limit = if burst.fired { QUIET } else { GAP };
            now.saturating_duration_since(burst.last_exit) > limit
        });
        if ended {
            self.current = Some(Burst {
                last_exit: now,
                exits: 0,
                fired: false,
                before: Some(capture()),
            });
        }
        let burst = self.current.as_mut()?;
        burst.last_exit = now;
        burst.exits += 1;
        if burst.fired || burst.exits < THRESHOLD {
            return None;
        }
        burst.fired = true;
        burst.before.take()
    }
}

/// Handoff exits are herdr replacing its own server, not panes dying.
#[cfg(unix)]
fn exited_outside_herdr(reason: crate::platform::ChildExitReason) -> bool {
    reason != crate::platform::ChildExitReason::Handoff
}

/// Handoff exists only on Unix, so every exit counts here.
#[cfg(not(unix))]
fn exited_outside_herdr(_reason: crate::platform::ChildExitReason) -> bool {
    true
}

impl App {
    /// Call for every pane exit, before the pane is removed from the layout.
    pub(super) fn note_pane_exit_for_recovery(
        &mut self,
        pane_id: crate::layout::PaneId,
        reason: crate::platform::ChildExitReason,
    ) {
        if !self.policy.persist_session
            || !exited_outside_herdr(reason)
            || self.find_pane(pane_id).is_none()
            || self.overlay_panes.contains_key(&pane_id)
        {
            return;
        }
        let (workspaces, terminals, runtimes) = (
            &self.state.workspaces,
            &self.state.terminals,
            &self.terminal_runtimes,
        );
        let (active, selected) = (self.state.active, self.state.selected);
        let Some(before) = self.exit_burst.record(Instant::now(), || {
            crate::persist::capture(workspaces, terminals, runtimes, active, selected)
        }) else {
            return;
        };
        match crate::persist::preserve_exit_burst(&before) {
            Ok(path) => tracing::warn!(
                event = "persist.exit_burst", subsystem = "persist", outcome = "ok",
                path = %path.display(), workspaces = before.workspaces.len(),
                "several panes exited at once; preserved the layout from before. List and restore it with `herdr session recover`"
            ),
            Err(err) => tracing::warn!(
                event = "persist.exit_burst", subsystem = "persist", outcome = "error",
                err = %err, "several panes exited at once; failed to preserve the layout"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::AppEvent;
    use crate::persist::SessionSnapshot;

    fn at(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    /// An app that persists into a throwaway config dir, with one space of three panes.
    fn persisting_app_with_three_panes(
        name: &str,
    ) -> (App, [crate::layout::PaneId; 3], std::path::PathBuf) {
        let config_home = std::env::temp_dir().join(format!(
            "herdr-exit-burst-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::env::set_var("XDG_CONFIG_HOME", &config_home);
        std::env::remove_var(crate::session::SESSION_ENV_VAR);

        let (_api_tx, api_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(
            &crate::config::Config::default(),
            crate::app::AppPolicy::TEST,
            None,
            api_rx,
            crate::api::EventHub::default(),
        );
        app.state.default_shell = super::super::api::test_support::exiting_test_command().into();
        app.policy.persist_session = true;
        let mut workspace = crate::workspace::Workspace::test_new("doomed");
        let first = workspace.tabs[0].root_pane;
        let second = workspace.test_split(ratatui::layout::Direction::Horizontal);
        let third = workspace.test_split(ratatui::layout::Direction::Vertical);
        app.state.workspaces = vec![workspace];
        app.state.active = Some(0);
        app.state.ensure_test_terminals();
        (app, [first, second, third], config_home)
    }

    fn die(app: &mut App, panes: [crate::layout::PaneId; 3]) {
        for pane_id in panes {
            app.handle_internal_event(AppEvent::PaneDied {
                pane_id,
                exit_reason: crate::platform::ChildExitReason::Exited,
            });
        }
    }

    fn recovery_files() -> Vec<std::path::PathBuf> {
        match std::fs::read_dir(crate::session::data_dir().join("session-recovery")) {
            Ok(entries) => entries.map(|entry| entry.unwrap().path()).collect(),
            Err(_) => Vec::new(),
        }
    }

    #[test]
    fn panes_dying_together_leave_a_recovery_copy_of_the_whole_layout() {
        let _guard = crate::config::test_config_env_lock().lock().unwrap();
        let (mut app, panes, config_home) = persisting_app_with_three_panes("burst");

        die(&mut app, panes);

        assert!(app.state.workspaces.is_empty());
        let files = recovery_files();
        assert_eq!(files.len(), 1, "{files:?}");
        let saved =
            serde_json::from_slice::<SessionSnapshot>(&std::fs::read(&files[0]).unwrap()).unwrap();
        assert_eq!(saved.workspaces.len(), 1);
        assert_eq!(saved.workspaces[0].tabs[0].panes.len(), 3);

        std::env::remove_var("XDG_CONFIG_HOME");
        let _ = std::fs::remove_dir_all(config_home);
    }

    #[test]
    fn closing_a_space_through_herdr_is_not_a_burst() {
        let _guard = crate::config::test_config_env_lock().lock().unwrap();
        let (mut app, panes, config_home) = persisting_app_with_three_panes("close");

        // Closing removes the panes first; their processes end afterwards.
        app.state.close_selected_workspace();
        die(&mut app, panes);

        assert!(recovery_files().is_empty());

        std::env::remove_var("XDG_CONFIG_HOME");
        let _ = std::fs::remove_dir_all(config_home);
    }

    #[test]
    fn a_burst_returns_the_layout_from_before_its_first_exit_once() {
        let start = Instant::now();
        let mut burst = ExitBurst::default();
        let mut captures = 0;
        let mut exit = |millis, layout| {
            burst.record(at(start, millis), || {
                captures += 1;
                layout
            })
        };

        assert_eq!(exit(0, "before first exit"), None);
        assert_eq!(exit(30, "after one exit"), None);
        assert_eq!(exit(60, "after two exits"), Some("before first exit"));
        assert_eq!(exit(90, "after three exits"), None);
        assert_eq!(captures, 1);
    }

    #[test]
    fn exits_further_apart_than_the_gap_are_not_a_burst() {
        let start = Instant::now();
        let mut burst = ExitBurst::default();

        assert_eq!(burst.record(at(start, 0), || 1), None);
        assert_eq!(burst.record(at(start, 2_500), || 2), None);
        // Each slow exit starts over, so the burst below captures from its own first exit.
        assert_eq!(burst.record(at(start, 5_000), || 3), None);
        assert_eq!(burst.record(at(start, 5_100), || 4), None);
        assert_eq!(burst.record(at(start, 5_200), || 5), Some(3));
    }

    #[test]
    fn stragglers_after_a_burst_never_replace_its_layout() {
        let start = Instant::now();
        let mut burst = ExitBurst::default();
        let mut captures = Vec::new();
        let mut exit = |millis| {
            burst.record(at(start, millis), || {
                captures.push(millis);
                millis
            })
        };

        // The 2026-12-02 timing: a tight cluster, then stragglers up to 3 s apart.
        assert_eq!(exit(0), None);
        assert_eq!(exit(30), None);
        assert_eq!(exit(60), Some(0));
        for straggler in [900, 3_900, 5_500, 6_300, 8_700, 11_100] {
            assert_eq!(exit(straggler), None);
        }
        // A quiet period ends the incident; a later burst gets its own capture.
        assert_eq!(exit(42_000), None);
        assert_eq!(exit(42_100), None);
        assert_eq!(exit(42_200), Some(42_000));
        assert_eq!(captures, [0, 42_000]);
    }
}
