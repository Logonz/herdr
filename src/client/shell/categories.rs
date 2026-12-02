//! Named, collapsible groups of spaces in the spaces view.
//!
//! Categories are client presentation, not session state. They live in their own file beside the
//! chrome preferences and the server never sees them. The server's workspace order stays the only
//! source of truth for ordering; a category just partitions that order for display.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::*;

// --- Stored model ---

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub(super) struct WorkspaceCategories {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) categories: Vec<WorkspaceCategory>,
    /// Workspace id to category id. A map, so a space cannot sit in two categories.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) assignments: BTreeMap<String, u64>,
    /// The id the next category gets. Ids are never reused, so a client still showing a deleted
    /// category cannot drop a space into a newer one that took its id. Files written before this
    /// field existed fall back to one past the highest id in use.
    #[serde(default)]
    next_id: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(super) struct WorkspaceCategory {
    pub(super) id: u64,
    pub(super) name: String,
    #[serde(default)]
    pub(super) collapsed: bool,
}

impl WorkspaceCategories {
    fn create(&mut self, name: String) {
        let after_highest = self
            .categories
            .iter()
            .map(|category| category.id)
            .max()
            .map_or(1, |max| max + 1);
        let id = self.next_id.max(after_highest);
        self.next_id = id + 1;
        self.categories.push(WorkspaceCategory {
            id,
            name,
            collapsed: false,
        });
    }

    fn rename(&mut self, id: u64, name: String) {
        if let Some(category) = self
            .categories
            .iter_mut()
            .find(|category| category.id == id)
        {
            category.name = name;
        }
    }

    /// Removes only the grouping. Its spaces become uncategorized and keep running.
    fn delete(&mut self, id: u64) {
        self.categories.retain(|category| category.id != id);
        self.assignments.retain(|_, category_id| *category_id != id);
    }

    fn set_collapsed(&mut self, id: u64, collapsed: bool) {
        if let Some(category) = self
            .categories
            .iter_mut()
            .find(|category| category.id == id)
        {
            category.collapsed = collapsed;
        }
    }

    /// Ignores a category another client has since deleted. Its id is never handed out again, so
    /// the space cannot land in a category this client has not seen.
    fn assign(&mut self, workspace_id: String, category: Option<u64>) {
        match category {
            Some(id) if self.categories.iter().any(|category| category.id == id) => {
                self.assignments.insert(workspace_id, id);
            }
            Some(_) => {}
            None => {
                self.assignments.remove(&workspace_id);
            }
        }
    }

    /// An assignment to a category that no longer exists reads as uncategorized.
    fn category_of(&self, workspace_id: &str) -> Option<u64> {
        let id = *self.assignments.get(workspace_id)?;
        self.categories
            .iter()
            .any(|category| category.id == id)
            .then_some(id)
    }
}

// --- Persistence ---

fn path_for(preferences_path: &Path) -> PathBuf {
    preferences_path.with_extension("categories.json")
}

/// A missing file means no categories yet. A corrupt one is an error, so that the next edit cannot
/// silently replace the user's categories with an empty list.
fn load(path: &Path) -> Result<WorkspaceCategories, String> {
    match std::fs::read(path) {
        Ok(content) => serde_json::from_slice(&content)
            .map_err(|error| format!("failed to parse {}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(WorkspaceCategories::default())
        }
        Err(error) => Err(format!("failed to read {}: {error}", path.display())),
    }
}

/// Loads the categories for a new client, along with any error to show the user.
pub(super) fn load_for_startup(
    preferences_path: Option<&Path>,
) -> (WorkspaceCategories, Option<String>) {
    let Some(preferences_path) = preferences_path else {
        return Default::default();
    };
    match load(&path_for(preferences_path)) {
        Ok(categories) => (categories, None),
        Err(error) => {
            // The on-screen error clears on the next input, so keep a durable record too.
            tracing::warn!(%error, "failed to load space categories");
            (WorkspaceCategories::default(), Some(error))
        }
    }
}

// --- Display rows ---

/// One row of the spaces view: a category header, or a space in its section.
pub(super) enum SidebarRow<'a> {
    Category(CategoryRow<'a>),
    Workspace {
        entry: WorkspaceEntry,
        category: Option<u64>,
    },
}

pub(super) struct CategoryRow<'a> {
    pub(super) id: u64,
    pub(super) name: &'a str,
    pub(super) collapsed: bool,
    pub(super) space_count: usize,
    /// Most urgent agent status inside a collapsed category, since its rows are hidden. `None`
    /// while expanded or empty.
    pub(super) hidden_status: Option<crate::api::schema::AgentStatus>,
}

impl SidebarRow<'_> {
    pub(super) fn category(&self) -> Option<u64> {
        match self {
            Self::Category(category) => Some(category.id),
            Self::Workspace { category, .. } => *category,
        }
    }
}

/// Lays out the spaces view: uncategorized spaces first, then each category in creation order.
///
/// `entries` keep their server order within a section. A worktree block stays together under its
/// first parent's category, including a child or second parent opened after that parent was
/// categorized. A collapsed category still shows the focused space, matching how collapsed
/// worktree groups keep their focused child visible.
pub(super) fn sidebar_rows<'a>(
    snapshot: &ClientShellSnapshot,
    entries: Vec<WorkspaceEntry>,
    categories: &'a WorkspaceCategories,
    collapsed_groups: &HashSet<String>,
) -> Vec<SidebarRow<'a>> {
    // Split entries into sections.
    let mut uncategorized = Vec::new();
    let mut sections = HashMap::<u64, Vec<WorkspaceEntry>>::new();
    let mut block_category = None;
    let mut block_key = None;
    for entry in entries {
        let workspace = &snapshot.workspaces[entry.index];
        let key = workspace.worktree.as_ref().map(|worktree| &worktree.key);
        if !entry.indented && (key.is_none() || key != block_key) {
            block_category = categories.category_of(&workspace.workspace_id);
            block_key = key;
        }
        match block_category {
            Some(id) => sections.entry(id).or_default().push(entry),
            None => uncategorized.push(entry),
        }
    }

    // Uncategorized spaces have no header.
    let mut rows = uncategorized
        .into_iter()
        .map(|entry| SidebarRow::Workspace {
            entry,
            category: None,
        })
        .collect::<Vec<_>>();

    // One header per category, then whichever of its spaces are visible.
    for category in &categories.categories {
        let section = sections.remove(&category.id).unwrap_or_default();
        let hidden_status = section
            .iter()
            .filter(|_| category.collapsed)
            .map(|entry| {
                sidebar::displayed_workspace_status(
                    snapshot,
                    &snapshot.workspaces[entry.index],
                    collapsed_groups,
                )
            })
            .max_by_key(|status| status_priority(*status));
        rows.push(SidebarRow::Category(CategoryRow {
            id: category.id,
            name: &category.name,
            collapsed: category.collapsed,
            space_count: section.iter().filter(|entry| !entry.indented).count(),
            hidden_status,
        }));
        rows.extend(
            section
                .into_iter()
                .filter(|entry| !category.collapsed || snapshot.workspaces[entry.index].focused)
                .map(|entry| SidebarRow::Workspace {
                    entry,
                    category: Some(category.id),
                }),
        );
    }
    rows
}

/// The space and any others sharing its worktree key, which move together.
fn worktree_block<'a>(
    snapshot: &'a ClientShellSnapshot,
    workspace_id: &str,
) -> impl Iterator<Item = &'a ClientShellWorkspace> {
    let workspace_id = workspace_id.to_owned();
    let key = snapshot
        .workspaces
        .iter()
        .find(|workspace| workspace.workspace_id == workspace_id)
        .and_then(|workspace| workspace.worktree.as_ref())
        .map(|worktree| worktree.key.as_str());
    snapshot.workspaces.iter().filter(move |workspace| {
        workspace.workspace_id == workspace_id
            || key.is_some_and(|key| {
                workspace
                    .worktree
                    .as_ref()
                    .is_some_and(|worktree| worktree.key == key)
            })
    })
}

// --- Client actions ---

impl ClientShellState {
    /// Whether the last frame drew the spaces view. Input follows what the user can see, so this
    /// reads the render result instead of re-deriving which sidebar was chosen. The machines view,
    /// collapsed sidebar, mobile layout, and a disabled mouse all stay flat.
    pub(super) fn categories_visible(&self) -> bool {
        self.hits.categories_shown
    }

    /// The rows the sidebar shows, in display order, which navigation must also follow.
    pub(super) fn displayed_sidebar_rows(
        &self,
        snapshot: &ClientShellSnapshot,
    ) -> Vec<SidebarRow<'_>> {
        let entries = self.flat_navigation_entries(snapshot);
        if self.categories_visible() {
            return sidebar_rows(
                snapshot,
                entries,
                &self.workspace_categories,
                &self.collapsed_groups,
            );
        }
        entries
            .into_iter()
            .map(|entry| SidebarRow::Workspace {
                entry,
                category: None,
            })
            .collect()
    }

    /// Applies one edit on top of what is on disk, so a stale client cannot erase what another
    /// client saved. Returns false, with the error on screen, when nothing could be saved.
    fn update_workspace_categories(
        &mut self,
        edit: impl FnOnce(&mut WorkspaceCategories),
        outcome: &mut ClientShellInput,
    ) -> bool {
        outcome.repaint = true;
        let path = self.config.preferences_path.as_deref().map(path_for);
        let mut next = match path.as_deref().map(load).transpose() {
            Ok(saved) => saved.unwrap_or_else(|| self.workspace_categories.clone()),
            Err(error) => {
                self.set_endpoint_error(error);
                return false;
            }
        };
        edit(&mut next);
        if let Some(path) = path.as_deref() {
            if let Err(error) = preferences::store(path, &next) {
                self.set_endpoint_error(error);
                return false;
            }
        }
        self.workspace_categories = next;
        true
    }

    /// Forgets spaces the latest snapshot no longer has, so a new space that reuses a closed
    /// space's id after a server restart does not inherit its category.
    pub(super) fn forget_closed_workspaces(&mut self) {
        // With several endpoints the snapshot may be another machine's, whose ids mean nothing here.
        if self.endpoints.len() > 1 {
            return;
        }
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        // An empty snapshot says nothing about which spaces exist.
        if snapshot.workspaces.is_empty() {
            return;
        }
        let live = snapshot
            .workspaces
            .iter()
            .map(|workspace| workspace.workspace_id.clone())
            .collect::<HashSet<_>>();
        if self
            .workspace_categories
            .assignments
            .keys()
            .all(|workspace_id| live.contains(workspace_id))
        {
            return;
        }

        let saved = self.update_workspace_categories(
            |categories| {
                categories
                    .assignments
                    .retain(|workspace_id, _| live.contains(workspace_id));
            },
            &mut ClientShellInput::default(),
        );
        // Still forget in memory on failure, or every later snapshot would retry the failed save.
        if !saved {
            self.workspace_categories
                .assignments
                .retain(|workspace_id, _| live.contains(workspace_id));
        }
    }

    pub(super) fn open_new_category_overlay(&mut self) {
        self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            title: "new category",
            input: TextEditor::new("", false),
            target: ClientRenameTarget::NewCategory,
        }));
    }

    pub(super) fn create_category(&mut self, name: String, outcome: &mut ClientShellInput) {
        self.update_workspace_categories(|categories| categories.create(name), outcome);
    }

    pub(super) fn rename_category(
        &mut self,
        id: u64,
        name: String,
        outcome: &mut ClientShellInput,
    ) {
        self.update_workspace_categories(|categories| categories.rename(id, name), outcome);
    }

    /// Flips what this client shows, which may differ from what another client last saved.
    pub(super) fn toggle_category_collapsed(&mut self, id: u64, outcome: &mut ClientShellInput) {
        let collapse = self
            .workspace_categories
            .categories
            .iter()
            .any(|category| category.id == id && !category.collapsed);
        self.update_workspace_categories(
            |categories| categories.set_collapsed(id, collapse),
            outcome,
        );
    }

    /// Moves a dropped space into `category`, with any worktree block it heads, mirroring how the
    /// server-side move carries that block. Returns false when saving failed, in which case the
    /// caller must not reorder either: a drop happens completely or not at all.
    pub(super) fn assign_dropped_workspace(
        &mut self,
        source_workspace_id: &str,
        category: Option<u64>,
        outcome: &mut ClientShellInput,
    ) -> bool {
        // A plain reorder must keep working without ever touching the categories file.
        if !self.categories_visible()
            || self.workspace_categories.category_of(source_workspace_id) == category
        {
            return true;
        }
        let Some(snapshot) = self.snapshot.as_deref() else {
            return true;
        };
        let block = worktree_block(snapshot, source_workspace_id)
            .map(|workspace| workspace.workspace_id.clone())
            .collect::<Vec<_>>();
        self.update_workspace_categories(
            |categories| {
                for workspace_id in block {
                    categories.assign(workspace_id, category);
                }
            },
            outcome,
        )
    }

    /// Whether a drop at the end of `category` needs no server move, because the space already sits
    /// behind every other space in that section. Moving it anyway would renumber spaces for a drop
    /// that changes nothing on screen.
    pub(super) fn is_already_last_in_section(
        &self,
        source_workspace_id: &str,
        category: Option<u64>,
    ) -> bool {
        if !self.categories_visible() {
            return false;
        }
        let Some(snapshot) = self.snapshot.as_deref() else {
            return false;
        };
        let block = worktree_block(snapshot, source_workspace_id)
            .map(|workspace| workspace.workspace_id.as_str())
            .collect::<HashSet<_>>();
        snapshot
            .workspaces
            .iter()
            // A block displays at its first member, wherever the dragged space sits in it.
            .skip_while(|workspace| !block.contains(workspace.workspace_id.as_str()))
            .filter(|workspace| !block.contains(workspace.workspace_id.as_str()))
            .all(|workspace| {
                self.workspace_categories
                    .category_of(&workspace.workspace_id)
                    != category
            })
    }

    pub(super) fn category_at(&self, point: (u16, u16)) -> Option<u64> {
        self.hits
            .categories
            .iter()
            .find(|hit| contains(hit.rect, point))
            .map(|hit| hit.category_id)
    }

    pub(super) fn open_category_context_menu(&mut self, id: u64, x: u16, y: u16) {
        self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::Category { id },
            x,
            y,
            highlighted: 0,
        }));
    }

    pub(super) fn activate_category_context_action(
        &mut self,
        id: u64,
        action: ClientContextMenuAction,
        outcome: &mut ClientShellInput,
    ) {
        match action {
            ClientContextMenuAction::Rename => {
                let name = self
                    .workspace_categories
                    .categories
                    .iter()
                    .find(|category| category.id == id)
                    .map(|category| category.name.clone());
                if let Some(name) = name {
                    self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
                        title: "rename category",
                        input: TextEditor::new(&name, false),
                        target: ClientRenameTarget::Category { id },
                    }));
                }
            }
            ClientContextMenuAction::DeleteCategory => {
                self.update_workspace_categories(|categories| categories.delete(id), outcome);
            }
            _ => {}
        }
    }
}
