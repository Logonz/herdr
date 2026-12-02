use super::*;
use crate::protocol::FrameData;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

const COLS: u16 = 106;
const ROWS: u16 = 30;
static NEXT_TEMP_DIR: AtomicU32 = AtomicU32::new(0);

/// Isolated preferences location, removed when the test ends.
struct TempPreferences {
    dir: PathBuf,
    path: PathBuf,
}

impl TempPreferences {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "herdr-categories-{}-{}",
            std::process::id(),
            NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        let path = dir.join("local-test.json");
        Self { dir, path }
    }

    fn categories_file(&self) -> PathBuf {
        self.path.with_extension("categories.json")
    }
}

impl Drop for TempPreferences {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Spaces `ws_1`..`ws_n` labelled `space-1`..`space-n`, with `ws_1` focused.
fn spaces(count: usize) -> ClientShellSnapshot {
    let mut projected = snapshot();
    projected.workspaces[0].label = "space-1".into();
    projected.workspaces[0].branch = None;
    for index in 2..=count {
        let mut workspace = projected.workspaces[0].clone();
        workspace.workspace_id = format!("ws_{index}");
        workspace.number = index;
        workspace.label = format!("space-{index}");
        workspace.focused = false;
        projected.workspaces.push(workspace);
    }
    projected
}

fn worktree(is_linked_worktree: bool) -> ClientShellWorktree {
    ClientShellWorktree {
        key: "repo".into(),
        label: "repo".into(),
        is_linked_worktree,
    }
}

fn shell_at(path: &Path, projected: ClientShellSnapshot) -> ClientShellState {
    let config =
        ClientShellConfig::from_config(&Config::default()).with_preferences_path(path.to_owned());
    let mut state = ClientShellState::new(config);
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    state.compose(COLS, ROWS).expect("initial frame");
    state
}

fn mouse(
    state: &mut ClientShellState,
    kind: MouseEventKind,
    (column, row): (u16, u16),
) -> ClientShellInput {
    state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::empty(),
    })])
}

fn click(state: &mut ClientShellState, rect: Rect) -> ClientShellInput {
    let point = (rect.x, rect.y);
    let mut outcome = mouse(state, MouseEventKind::Down(MouseButton::Left), point);
    outcome
        .actions
        .extend(mouse(state, MouseEventKind::Up(MouseButton::Left), point).actions);
    outcome
}

fn workspace_rect(state: &ClientShellState, workspace_id: &str) -> Rect {
    state
        .hits
        .workspaces
        .iter()
        .find(|hit| hit.workspace_id == workspace_id)
        .unwrap_or_else(|| panic!("{workspace_id} is not visible"))
        .rect
}

fn header_rect(state: &ClientShellState, index: usize) -> Rect {
    state.hits.categories[index].rect
}

/// Drags a space to `target` and releases it, returning what the release sent to the server.
fn drop_space(
    state: &mut ClientShellState,
    workspace_id: &str,
    target: (u16, u16),
) -> ClientShellInput {
    let rect = workspace_rect(state, workspace_id);
    mouse(
        state,
        MouseEventKind::Down(MouseButton::Left),
        (rect.x + 2, rect.y),
    );
    mouse(state, MouseEventKind::Drag(MouseButton::Left), target);
    let release = mouse(state, MouseEventKind::Up(MouseButton::Left), target);
    state.compose(COLS, ROWS).expect("frame after drop");
    release
}

fn drop_on_header(state: &mut ClientShellState, workspace_id: &str, index: usize) {
    let header = header_rect(state, index);
    drop_space(state, workspace_id, (header.x + 2, header.y));
}

fn create_category(state: &mut ClientShellState, name: &str) {
    let button = state.hits.new_category;
    click(state, button);
    state.handle_input_bytes(name.as_bytes());
    state.handle_input_bytes(b"\r");
    state.compose(COLS, ROWS).expect("frame after create");
}

fn frame_sidebar_lines(frame: &FrameData) -> Vec<String> {
    frame
        .cells
        .chunks(frame.width as usize)
        .map(|row| {
            row.iter()
                .take(24)
                .map(|cell| cell.symbol.as_str())
                .collect::<String>()
                .trim()
                .to_owned()
        })
        .collect()
}

/// The space and category rows, top to bottom, without the surrounding sidebar chrome.
fn sidebar_order(state: &mut ClientShellState) -> Vec<String> {
    let frame = state.compose(COLS, ROWS).expect("sidebar frame");
    frame_sidebar_lines(&frame)
        .into_iter()
        .filter(|line| line.contains("space-") || line.contains('▾') || line.contains('▸'))
        .map(|line| {
            // Agent status glyphs vary by config and are asserted separately.
            line.trim_start_matches(|c: char| !c.is_ascii_alphanumeric() && c != '▾' && c != '▸')
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

fn workspace_ids_in(state: &ClientShellState, entries: Vec<WorkspaceEntry>) -> Vec<String> {
    let snapshot = state.snapshot.as_deref().expect("snapshot");
    entries
        .into_iter()
        .map(|entry| snapshot.workspaces[entry.index].workspace_id.clone())
        .collect()
}

fn navigation_order(state: &ClientShellState) -> Vec<String> {
    let snapshot = state.snapshot.as_deref().expect("snapshot");
    workspace_ids_in(state, state.navigation_workspace_entries(snapshot))
}

fn endpoint_methods(input: &ClientShellInput) -> Vec<&crate::api::schema::Method> {
    input
        .actions
        .iter()
        .filter_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => Some(&request.method),
            _ => None,
        })
        .collect()
}

#[test]
fn category_button_sits_beside_new_and_creates_a_category_that_survives_restart() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(1));
    let (new, category, menu) = (
        state.hits.new_workspace,
        state.hits.new_category,
        state.hits.global_launcher,
    );
    assert_eq!((category.y, category.x), (new.y, new.right()));
    assert!(category.right() < menu.x);

    let button = click(&mut state, category);
    assert!(endpoint_methods(&button).is_empty());
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            target: ClientRenameTarget::NewCategory,
            ..
        }))
    ));
    state.handle_input_bytes(b"Work");
    let saved = state.handle_input_bytes(b"\r");

    assert!(endpoint_methods(&saved).is_empty());
    assert_eq!(sidebar_order(&mut state), ["space-1", "▾ Work 0"]);
    let mut restarted = shell_at(&preferences.path, spaces(1));
    assert_eq!(sidebar_order(&mut restarted), ["space-1", "▾ Work 0"]);
}

#[test]
fn blank_category_name_creates_nothing() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(1));

    create_category(&mut state, "   ");

    assert!(state.workspace_categories.categories.is_empty());
    assert!(!preferences.categories_file().exists());
}

#[test]
fn category_button_is_hidden_when_it_would_hit_the_menu() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(1));

    state.sidebar_width = 18;
    state.compose(COLS, ROWS).expect("narrow sidebar");

    assert!(state.hits.new_category.is_empty());
    assert!(!state.hits.new_workspace.is_empty());
    assert!(!state.hits.global_launcher.is_empty());
}

#[test]
fn dropping_a_space_on_a_header_moves_it_into_the_category_and_persists() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(3));
    create_category(&mut state, "Work");

    let header = header_rect(&state, 0);
    let release = drop_space(&mut state, "ws_2", (header.x + 2, header.y));

    // The category was empty, so the server order has nothing to change.
    assert!(endpoint_methods(&release).is_empty());
    let expected = ["space-1", "space-3", "▾ Work 1", "space-2"];
    assert_eq!(sidebar_order(&mut state), expected);
    let mut restarted = shell_at(&preferences.path, spaces(3));
    assert_eq!(sidebar_order(&mut restarted), expected);
}

#[test]
fn dropping_on_a_header_puts_the_space_first_in_the_category() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(3));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_3", 0);

    let header = header_rect(&state, 0);
    let release = drop_space(&mut state, "ws_1", (header.x + 2, header.y));

    assert!(matches!(
        endpoint_methods(&release)[..],
        [crate::api::schema::Method::WorkspaceMove(params)]
            if params.workspace_id == "ws_1" && params.insert_index == 2
    ));
}

#[test]
fn a_drop_that_changes_nothing_on_screen_leaves_server_order_alone() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(3));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_2", 0);
    drop_on_header(&mut state, "ws_3", 0);

    // ws_1 is already the only uncategorized space, but it sits before ws_2 and ws_3.
    let above_header = header_rect(&state, 0).y - 1;
    let release = drop_space(&mut state, "ws_1", (2, above_header));

    assert!(endpoint_methods(&release).is_empty());
}

#[test]
fn header_highlights_while_a_space_is_dragged_over_it() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(2));
    create_category(&mut state, "Work");
    let header = header_rect(&state, 0);
    let rect = workspace_rect(&state, "ws_2");
    let idle_background = state
        .compose(COLS, ROWS)
        .expect("frame")
        .to_ratatui_buffer()
        .expect("buffer")[(header.x, header.y)]
        .bg;

    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Left),
        (rect.x + 2, rect.y),
    );
    mouse(
        &mut state,
        MouseEventKind::Drag(MouseButton::Left),
        (header.x + 2, header.y),
    );
    let dragging = state
        .compose(COLS, ROWS)
        .expect("frame")
        .to_ratatui_buffer()
        .expect("buffer");

    assert_ne!(dragging[(header.x, header.y)].bg, idle_background);
    // The header stays readable: no insertion line is drawn over it.
    assert_eq!(dragging[(header.x + 1, header.y)].symbol(), "▾");
}

#[test]
fn dropping_above_the_first_header_returns_a_space_to_uncategorized() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(2));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_2", 0);
    assert_eq!(
        sidebar_order(&mut state),
        ["space-1", "▾ Work 1", "space-2"]
    );

    let above_header = header_rect(&state, 0).y - 1;
    drop_space(&mut state, "ws_2", (2, above_header));

    assert_eq!(
        sidebar_order(&mut state),
        ["space-1", "space-2", "▾ Work 0"]
    );
    assert!(state.workspace_categories.assignments.is_empty());
}

#[test]
fn spaces_can_leave_a_category_even_when_nothing_is_uncategorized() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(2));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_1", 0);
    drop_on_header(&mut state, "ws_2", 0);
    assert_eq!(sidebar_order(&mut state)[0], "▾ Work 2");

    let above_header = header_rect(&state, 0).y - 1;
    drop_space(&mut state, "ws_2", (2, above_header));

    assert_eq!(sidebar_order(&mut state)[0], "space-2");
    assert_eq!(
        state.workspace_categories.assignments.keys().next(),
        Some(&"ws_1".to_owned())
    );
}

#[test]
fn dropping_between_rows_of_another_category_joins_it_at_that_position() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(4));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_2", 0);
    drop_on_header(&mut state, "ws_3", 0);
    assert_eq!(
        navigation_order(&state),
        ["ws_1", "ws_4", "ws_2", "ws_3"],
        "fixture: server order within the category"
    );

    // The slot above ws_3 sits on the bottom row of ws_2.
    let third = workspace_rect(&state, "ws_3");
    let release = drop_space(&mut state, "ws_4", (third.x + 2, third.y - 1));

    assert!(matches!(
        endpoint_methods(&release)[..],
        [crate::api::schema::Method::WorkspaceMove(params)]
            if params.workspace_id == "ws_4" && params.insert_index == 2
    ));
    assert_eq!(
        state.workspace_categories.assignments.get("ws_4"),
        state.workspace_categories.assignments.get("ws_3")
    );
    assert!(state.workspace_categories.assignments.contains_key("ws_4"));
}

#[test]
fn collapsing_hides_spaces_and_surfaces_their_most_urgent_status() {
    let preferences = TempPreferences::new();
    let mut projected = spaces(3);
    projected.workspaces[1].agent_status = AgentStatus::Working;
    projected.workspaces[2].agent_status = AgentStatus::Blocked;
    let mut state = shell_at(&preferences.path, projected.clone());
    state.config.status_indicators = crate::config::StatusIndicatorStyle::Symbols;
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_2", 0);
    drop_on_header(&mut state, "ws_3", 0);
    let expanded = frame_sidebar_lines(&state.compose(COLS, ROWS).expect("expanded"));
    assert!(expanded
        .iter()
        .any(|line| line.starts_with('▾') && !line.contains('×')));

    let header = header_rect(&state, 0);
    let toggle = click(&mut state, header);
    assert!(endpoint_methods(&toggle).is_empty());
    state.compose(COLS, ROWS).expect("collapsed");

    let visible = state
        .hits
        .workspaces
        .iter()
        .map(|hit| hit.workspace_id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(visible, ["ws_1"]);
    let collapsed = frame_sidebar_lines(&state.compose(COLS, ROWS).expect("collapsed"));
    let header_line = collapsed
        .iter()
        .find(|line| line.starts_with('▸'))
        .expect("collapsed header");
    assert!(header_line.contains("Work"), "{header_line}");
    assert!(header_line.contains('×'), "{header_line}");
    assert!(header_line.ends_with('2'), "{header_line}");

    // Collapse is remembered, and clicking again expands.
    let mut restarted = shell_at(&preferences.path, projected);
    assert_eq!(restarted.hits.workspaces.len(), 1);
    let header = header_rect(&restarted, 0);
    click(&mut restarted, header);
    restarted.compose(COLS, ROWS).expect("expanded again");
    assert_eq!(restarted.hits.workspaces.len(), 3);
}

#[test]
fn collapsed_category_keeps_the_focused_space_visible() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(3));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_1", 0);
    drop_on_header(&mut state, "ws_2", 0);
    let header = header_rect(&state, 0);
    click(&mut state, header);
    state.compose(COLS, ROWS).expect("collapsed");

    let visible = state
        .hits
        .workspaces
        .iter()
        .map(|hit| hit.workspace_id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(visible, ["ws_3", "ws_1"]);
}

#[test]
fn navigation_follows_display_order_and_skips_collapsed_spaces() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(3));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_2", 0);
    assert_eq!(navigation_order(&state), ["ws_1", "ws_3", "ws_2"]);

    let mut switch = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::SwitchWorkspace(1)),
        &mut switch,
    );
    assert!(matches!(
        endpoint_methods(&switch)[..],
        [crate::api::schema::Method::WorkspaceFocus(target)] if target.workspace_id == "ws_3"
    ));

    let header = header_rect(&state, 0);
    click(&mut state, header);
    assert_eq!(navigation_order(&state), ["ws_1", "ws_3"]);
}

#[test]
fn worktree_children_stay_with_their_parent_when_it_changes_category() {
    let preferences = TempPreferences::new();
    let mut projected = spaces(4);
    for (index, is_linked_worktree) in [(1, false), (2, true)] {
        projected.workspaces[index].worktree = Some(worktree(is_linked_worktree));
    }
    let mut state = shell_at(&preferences.path, projected);
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_4", 0);

    let header = header_rect(&state, 0);
    let release = drop_space(&mut state, "ws_2", (header.x + 2, header.y));

    assert!(matches!(
        endpoint_methods(&release)[..],
        [crate::api::schema::Method::WorkspaceMoveBlock(params)]
            if params.workspace_ids == ["ws_2", "ws_3"]
                && params.before_workspace_id.as_deref() == Some("ws_4")
    ));
    assert_eq!(navigation_order(&state), ["ws_1", "ws_2", "ws_3", "ws_4"]);
    let child = state
        .hits
        .workspaces
        .iter()
        .find(|hit| hit.workspace_id == "ws_3")
        .expect("child visible under its parent");
    assert!(child.indented);
    assert!(child.rect.y > header_rect(&state, 0).y);
}

#[test]
fn a_worktree_child_keeps_the_category_when_its_parent_closes() {
    let preferences = TempPreferences::new();
    let mut projected = spaces(3);
    for (index, is_linked_worktree) in [(1, false), (2, true)] {
        projected.workspaces[index].worktree = Some(worktree(is_linked_worktree));
    }
    let mut state = shell_at(&preferences.path, projected.clone());
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_2", 0);

    projected.workspaces.remove(1);
    state.set_snapshot(Box::new(projected));
    state.compose(COLS, ROWS).expect("after parent closes");

    assert!(workspace_rect(&state, "ws_3").y > header_rect(&state, 0).y);
}

#[test]
fn a_second_parent_in_a_repo_joins_the_block_instead_of_splitting_it() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(4));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_2", 0);

    // ws_2 gains a linked child, and ws_4 opens as a second root of the same repo.
    let mut projected = spaces(4);
    for (index, is_linked_worktree) in [(1, false), (2, true), (3, false)] {
        projected.workspaces[index].worktree = Some(worktree(is_linked_worktree));
    }
    state.set_snapshot(Box::new(projected));
    state.compose(COLS, ROWS).expect("with second parent");

    let header = header_rect(&state, 0).y;
    for workspace_id in ["ws_2", "ws_3", "ws_4"] {
        assert!(
            workspace_rect(&state, workspace_id).y > header,
            "{workspace_id}"
        );
    }
    assert!(workspace_rect(&state, "ws_1").y < header);
}

#[test]
fn deleting_a_category_keeps_its_spaces_and_closes_nothing() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(2));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_2", 0);

    let header = header_rect(&state, 0);
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Right),
        (header.x + 2, header.y),
    );
    state.compose(COLS, ROWS).expect("context menu");
    let delete_row = state.hits.context_menu_rows[1].0;
    let deleted = click(&mut state, delete_row);

    assert!(endpoint_methods(&deleted).is_empty());
    assert_eq!(sidebar_order(&mut state), ["space-1", "space-2"]);
    let mut restarted = shell_at(&preferences.path, spaces(2));
    assert_eq!(sidebar_order(&mut restarted), ["space-1", "space-2"]);
    assert!(restarted.workspace_categories.assignments.is_empty());
}

#[test]
fn renaming_a_category_starts_from_its_current_name_and_persists() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(1));
    create_category(&mut state, "Work");

    let header = header_rect(&state, 0);
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Right),
        (header.x + 2, header.y),
    );
    state.compose(COLS, ROWS).expect("context menu");
    let rename_row = state.hits.context_menu_rows[0].0;
    click(&mut state, rename_row);
    state.handle_input_bytes(b"-2");
    state.handle_input_bytes(b"\r");

    assert_eq!(sidebar_order(&mut state), ["space-1", "▾ Work-2 0"]);
    let mut restarted = shell_at(&preferences.path, spaces(1));
    assert_eq!(sidebar_order(&mut restarted), ["space-1", "▾ Work-2 0"]);
}

#[test]
fn a_stale_client_does_not_erase_categories_another_client_saved() {
    let preferences = TempPreferences::new();
    let mut first = shell_at(&preferences.path, spaces(1));
    let mut second = shell_at(&preferences.path, spaces(1));

    create_category(&mut first, "First");
    create_category(&mut second, "Second");

    let restarted = shell_at(&preferences.path, spaces(1));
    let names = restarted
        .workspace_categories
        .categories
        .iter()
        .map(|category| category.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["First", "Second"]);
    assert_eq!(second.workspace_categories, restarted.workspace_categories);
    let ids = restarted
        .workspace_categories
        .categories
        .iter()
        .map(|category| category.id)
        .collect::<HashSet<_>>();
    assert_eq!(ids.len(), 2);
}

#[test]
fn corrupt_categories_file_is_reported_and_never_overwritten() {
    let preferences = TempPreferences::new();
    std::fs::create_dir_all(&preferences.dir).expect("temp dir");
    std::fs::write(preferences.categories_file(), b"{ not json").expect("corrupt file");

    let mut state = shell_at(&preferences.path, spaces(1));
    assert!(state
        .endpoint_error
        .as_deref()
        .is_some_and(|error| error.contains("categories.json")));

    state.endpoint_error = None;
    create_category(&mut state, "Work");

    assert!(state.endpoint_error.is_some());
    assert!(state.workspace_categories.categories.is_empty());
    assert_eq!(
        std::fs::read(preferences.categories_file()).expect("file kept"),
        b"{ not json"
    );
}

#[test]
fn reordering_without_categories_writes_no_categories_file() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(3));
    let third = workspace_rect(&state, "ws_3");

    let release = drop_space(&mut state, "ws_1", (third.x + 2, third.bottom()));

    assert!(matches!(
        endpoint_methods(&release)[..],
        [crate::api::schema::Method::WorkspaceMove(params)]
            if params.workspace_id == "ws_1" && params.insert_index == 3
    ));
    assert!(!preferences.categories_file().exists());
}

#[test]
fn a_closed_space_is_forgotten_so_a_reused_id_starts_uncategorized() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(3));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_3", 0);

    // ws_3 closes, and is forgotten on disk with no further edit.
    state.set_snapshot(Box::new(spaces(2)));
    assert!(state.workspace_categories.assignments.is_empty());
    assert!(shell_at(&preferences.path, spaces(3))
        .workspace_categories
        .assignments
        .is_empty());

    // After a server restart, a new space takes the same id.
    state.set_snapshot(Box::new(spaces(3)));
    state.compose(COLS, ROWS).expect("after id reuse");
    assert!(workspace_rect(&state, "ws_3").y < header_rect(&state, 0).y);
}

#[test]
fn an_empty_snapshot_forgets_nothing() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(2));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_2", 0);

    let mut empty = spaces(1);
    empty.workspaces.clear();
    state.set_snapshot(Box::new(empty));

    assert_eq!(state.workspace_categories.assignments.len(), 1);
}

#[test]
fn assignment_to_a_missing_category_reads_as_uncategorized() {
    let preferences = TempPreferences::new();
    std::fs::create_dir_all(&preferences.dir).expect("temp dir");
    std::fs::write(
        preferences.categories_file(),
        br#"{"assignments":{"ws_2":99}}"#,
    )
    .expect("categories file");

    let mut state = shell_at(&preferences.path, spaces(2));

    assert_eq!(sidebar_order(&mut state), ["space-1", "space-2"]);
}

#[test]
fn machines_view_stays_flat_and_reordering_there_keeps_category_assignments() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(3));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_2", 0);
    let assignments = state.workspace_categories.assignments.clone();

    let profile = SavedSshEndpoint {
        id: crate::client::endpoint::ProfileId::parse("0123456789abcdef0123456789abcdef").unwrap(),
        label: "Build".into(),
        target: "dev@build.example".into(),
        session: "agents".into(),
        enabled: true,
    };
    let remote_id = ClientEndpointId::Ssh(profile.id.clone());
    state.set_endpoint_catalog(&[profile]);
    state.set_endpoint_status(&remote_id, ClientEndpointStatus::Online);
    state.compose(COLS, ROWS).expect("machines view");
    assert!(state.hits.categories.is_empty());
    assert!(state.hits.new_category.is_empty());
    assert_eq!(navigation_order(&state), ["ws_1", "ws_2", "ws_3"]);

    let third = workspace_rect(&state, "ws_3");
    drop_space(&mut state, "ws_2", (third.x + 3, third.bottom()));
    assert_eq!(state.workspace_categories.assignments, assignments);

    // A snapshot here may belong to another machine, so it must not forget local spaces.
    state.set_snapshot(Box::new(spaces(1)));
    assert_eq!(state.workspace_categories.assignments, assignments);
}

#[test]
fn a_new_worktree_child_joins_its_parents_category_without_its_own_assignment() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(3));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_2", 0);

    // ws_3 appears as a linked worktree of ws_2 after ws_2 was categorized.
    let mut projected = spaces(3);
    for (index, is_linked_worktree) in [(1, false), (2, true)] {
        projected.workspaces[index].worktree = Some(worktree(is_linked_worktree));
    }
    state.set_snapshot(Box::new(projected));
    state
        .compose(COLS, ROWS)
        .expect("frame with worktree child");

    assert!(!state.workspace_categories.assignments.contains_key("ws_3"));
    assert_eq!(navigation_order(&state), ["ws_1", "ws_2", "ws_3"]);
    assert!(workspace_rect(&state, "ws_3").y > header_rect(&state, 0).y);
}

#[test]
fn navigate_mode_arrows_follow_display_order() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(3));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_2", 0);
    // Display order is ws_1, ws_3, ws_2, while server order is ws_1, ws_2, ws_3.

    state.mode = ClientShellMode::Navigate;
    state.move_navigate_workspace(1); // Selects the first row, ws_1.
    state.move_navigate_workspace(1);

    assert_eq!(
        state
            .navigate_workspace_id
            .as_ref()
            .map(|target| target.workspace_id.as_str()),
        Some("ws_3")
    );
}

#[test]
fn a_blank_row_above_each_header_is_a_distinct_drop_target() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(2));
    create_category(&mut state, "Work");

    // The default row gap is zero, so this blank row exists only for category headers.
    let last_space = workspace_rect(&state, "ws_2");
    let header = header_rect(&state, 0);
    assert_eq!(header.y, last_space.bottom() + 1);

    let source = workspace_rect(&state, "ws_1");
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Left),
        (2, source.y),
    );
    mouse(
        &mut state,
        MouseEventKind::Drag(MouseButton::Left),
        (2, header.y - 1),
    );
    assert!(matches!(
        state.chrome_drag,
        Some(ClientChromeDrag::Workspace {
            target: Some(WorkspaceDropTarget {
                before_workspace_id: None,
                category: None,
                marker: WorkspaceDropMarker::Line(row),
            }),
            ..
        }) if row == header.y - 1
    ));
}

#[test]
fn a_failed_save_aborts_the_whole_drop() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(3));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_3", 0);

    // A directory where the file should be makes every later read fail.
    std::fs::remove_file(preferences.categories_file()).expect("remove file");
    std::fs::create_dir(preferences.categories_file()).expect("block file");
    let header = header_rect(&state, 0);
    let release = drop_space(&mut state, "ws_1", (header.x + 2, header.y));

    assert!(endpoint_methods(&release).is_empty());
    assert!(state.endpoint_error.is_some());
    assert!(!state.workspace_categories.assignments.contains_key("ws_1"));
}

#[test]
fn plain_reordering_still_works_with_a_corrupt_categories_file() {
    let preferences = TempPreferences::new();
    std::fs::create_dir_all(&preferences.dir).expect("temp dir");
    std::fs::write(preferences.categories_file(), b"{ not json").expect("corrupt file");
    let mut state = shell_at(&preferences.path, spaces(3));

    let third = workspace_rect(&state, "ws_3");
    let release = drop_space(&mut state, "ws_1", (third.x + 2, third.bottom()));

    assert!(matches!(
        endpoint_methods(&release)[..],
        [crate::api::schema::Method::WorkspaceMove(params)] if params.workspace_id == "ws_1"
    ));
    assert_eq!(
        std::fs::read(preferences.categories_file()).expect("file kept"),
        b"{ not json"
    );
}

#[test]
fn collapse_click_acts_on_what_this_client_shows() {
    let preferences = TempPreferences::new();
    let mut first = shell_at(&preferences.path, spaces(2));
    create_category(&mut first, "Work");
    drop_on_header(&mut first, "ws_2", 0);
    let mut second = shell_at(&preferences.path, spaces(2));

    // The first client collapses, while the second still shows the category expanded.
    let header = header_rect(&first, 0);
    click(&mut first, header);
    let header = header_rect(&second, 0);
    click(&mut second, header);
    second.compose(COLS, ROWS).expect("second client");

    assert_eq!(second.hits.workspaces.len(), 1, "second client collapsed");
    assert!(
        shell_at(&preferences.path, spaces(2))
            .workspace_categories
            .categories[0]
            .collapsed
    );
}

#[test]
fn a_drop_on_a_category_another_client_deleted_never_lands_in_a_newer_one() {
    let preferences = TempPreferences::new();
    let mut first = shell_at(&preferences.path, spaces(2));
    create_category(&mut first, "Work");
    let mut second = shell_at(&preferences.path, spaces(2));

    let header = header_rect(&first, 0);
    mouse(
        &mut first,
        MouseEventKind::Down(MouseButton::Right),
        (header.x + 2, header.y),
    );
    first.compose(COLS, ROWS).expect("context menu");
    let delete_row = first.hits.context_menu_rows[1].0;
    click(&mut first, delete_row);
    // A new category must not take the deleted one's id.
    create_category(&mut first, "Other");

    // The second client still shows "Work" and drops onto it.
    drop_on_header(&mut second, "ws_2", 0);

    assert!(second.workspace_categories.assignments.is_empty());
    let mut restarted = shell_at(&preferences.path, spaces(2));
    assert_eq!(
        sidebar_order(&mut restarted),
        ["space-1", "space-2", "▾ Other 0"]
    );
}

#[test]
fn a_scrolled_off_header_leaves_a_drop_slot_above_the_first_visible_space() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(9));
    create_category(&mut state, "Work");
    for index in 1..=9 {
        drop_on_header(&mut state, &format!("ws_{index}"), 0);
    }

    // A short terminal, scrolled so the header at row zero of the list is off screen.
    let short_rows = 14;
    state.compose(COLS, short_rows).expect("short frame");
    state.workspace_scroll = 1;
    state.compose(COLS, short_rows).expect("scrolled frame");
    assert!(
        state.hits.categories.is_empty(),
        "fixture: header scrolled off"
    );
    let first_visible = state.hits.workspaces[0].workspace_id.clone();
    let source = state.hits.workspaces[1].workspace_id.clone();
    let source_rect = state.hits.workspaces[1].rect;
    let body_top = state.hits.workspace_body.y;

    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Left),
        (source_rect.x + 2, source_rect.y),
    );
    mouse(
        &mut state,
        MouseEventKind::Drag(MouseButton::Left),
        (2, body_top - 1),
    );

    assert!(matches!(
        &state.chrome_drag,
        Some(ClientChromeDrag::Workspace {
            source_workspace_id,
            target: Some(WorkspaceDropTarget {
                before_workspace_id: Some(before),
                category: Some(_),
                ..
            }),
        }) if *source_workspace_id == source && *before == first_visible
    ));
}

#[test]
fn drop_slots_work_with_a_row_gap_and_multi_row_spaces() {
    let preferences = TempPreferences::new();
    let mut projected = spaces(3);
    for workspace in &mut projected.workspaces {
        workspace.branch = Some("main".into());
    }
    let mut state = shell_at(&preferences.path, projected);
    state.config.spaces.row_gap = 1;
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_2", 0);
    drop_on_header(&mut state, "ws_3", 0);
    let third = workspace_rect(&state, "ws_3");
    assert_eq!(third.height, 2, "fixture: multi-row spaces");

    // The gap row between ws_2 and ws_3.
    let release = drop_space(&mut state, "ws_1", (third.x + 2, third.y - 1));

    assert!(matches!(
        endpoint_methods(&release)[..],
        [crate::api::schema::Method::WorkspaceMove(params)]
            if params.workspace_id == "ws_1" && params.insert_index == 2
    ));
    assert!(state.workspace_categories.assignments.contains_key("ws_1"));
}

#[test]
fn without_mouse_capture_categories_stay_flat_so_no_space_is_stranded() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(3));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_2", 0);
    let header = header_rect(&state, 0);
    click(&mut state, header);
    assert_eq!(
        navigation_order(&state),
        ["ws_1", "ws_3"],
        "fixture: collapsed"
    );

    state.config.mouse_capture = false;
    let frame = state.compose(COLS, ROWS).expect("frame without mouse");

    assert_eq!(navigation_order(&state), ["ws_1", "ws_2", "ws_3"]);
    assert!(!frame_sidebar_lines(&frame)
        .iter()
        .any(|line| line.contains("Work")));
}

#[test]
fn a_failed_save_still_forgets_closed_spaces_in_memory() {
    let preferences = TempPreferences::new();
    let mut state = shell_at(&preferences.path, spaces(2));
    create_category(&mut state, "Work");
    drop_on_header(&mut state, "ws_2", 0);

    std::fs::remove_file(preferences.categories_file()).expect("remove file");
    std::fs::create_dir(preferences.categories_file()).expect("block file");
    state.set_snapshot(Box::new(spaces(1)));
    assert!(state.endpoint_error.is_some(), "fixture: the save failed");
    state.endpoint_error = None;

    // Otherwise every later snapshot would retry the failed save and show the error again.
    state.set_snapshot(Box::new(spaces(1)));

    assert!(state.workspace_categories.assignments.is_empty());
    assert!(state.endpoint_error.is_none());
}
