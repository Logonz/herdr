# Fork log

Tracks how this fork (`Logonz/herdr`) differs from upstream (`herdrdev/herdr`).
Keep it updated whenever fork work is planned or finished.

Branches: the fork's `master` is upstream `master` plus the fork commits on top, so
`ci` runs on it and the fork release workflow can be started. The `upstream`
remote points at `herdrdev/herdr`. Rebasing replays the fork commits onto
`upstream/master`, which rewrites the fork's `master`, so push it with
`--force-with-lease`.

## Wanted changes

Things we want but have not done yet.

- [ ] Show categories in the machines view too. Any saved SSH machine, even a
  disabled one, switches the sidebar to that view, where categories are hidden
  (kept on disk, but not shown).
- [ ] Reorder categories by dragging them. They stay in creation order for now.
- [ ] Sync categories live between clients. A second client attached to the same
  server only picks up changes on its own next category edit, or on restart.
- [ ] Make the agent panel's "grouped" sort follow the category order. It still
  follows server order.
- [ ] Categories when the server reuses a workspace id. Restore keeps workspace
  ids, but sets the id counter to one past the highest restored id
  (`reserve_workspace_ids`), so ids above that are handed out again. The client
  forgets assignments for spaces missing from a snapshot, which covers spaces
  closed while it is attached. Two cases still inherit an old category:
  - The session cannot be restored. The server numbers from `w1` again, and
    `w1` is live in the first snapshot, so it keeps `w1`'s old category. So does
    any space created before a client attaches.
  - The highest-numbered space closes while no client is attached (CLI or API),
    the server restarts, and a new space takes that id before a client attaches.

  Only server-side membership in the session file would close these. Not planned:
  categories stay client presentation, and this fork does not go upstream.
- [ ] Replace the installed `~/.local/bin/herdr` with a fork build. **Only when
  David explicitly says so.** It is still the upstream binary, so it keeps calling
  home until then. Get the binary from a fork release
  (`gh release download -R Logonz/herdr -p herdr-linux-x86_64`), or build it with a
  plain `cargo build --release`. At swap time,
  delete these if they exist:
  - `~/.config/herdr/release-notes.json`: notes the old binary saved for a newer
    version would keep advertising an update the fork cannot install.
  - `~/.local/state/herdr/agent-detection/remote/` and `status.toml` beside it:
    manifests cached from herdr.dev load if their version is at least the bundled
    one, so they could shadow fork edits to `src/detect/manifests/`. The fork never
    downloads new ones, so one deletion is enough.
- [ ] Remote install still prompts "install the X asset", then fails with the
  `HERDR_REMOTE_BINARY` hint once approved. Nothing is left half done, but the
  prompt should not offer it.
- [ ] Decide whether to delete the update code outright. It is kept for now so
  rebases stay cheap, but the fork carries about 4,000 lines it never runs.

## Changes made

### 2026-11-05: Disable call-home features

Status: committed as `41a67c4f` on `fork/call-home-and-categories`.

`CALL_HOME_ENABLED = false` in `src/update.rs` is the single switch.

| Feature | Contacted | Now |
| --- | --- | --- |
| Background version check, at startup and every 30 minutes | `herdr.dev/latest.json`, `preview.json`, `formulae.brew.sh` | Never runs |
| Background agent-manifest check, same schedule | `herdr.dev/agent-detection/` | Never runs |
| Product announcements and release notes | Delivered through the update manifests | Nothing new arrives |
| `herdr update` | herdr.dev and the release assets | Exits 1 with a message |
| `herdr channel set` | Same, through self-update | Exits 1, config untouched |
| `herdr server update-agent-manifests` | `herdr.dev/agent-detection/` | Exits 1 with a message |
| Remote install when the local binary cannot be used | herdr.dev and the release assets | Fails, points at `HERDR_REMOTE_BINARY` |

`curl_command()` also adds `--proto =file` as a backstop. All of Herdr's HTTP
goes through that helper, so a fetch that misses a gate, or one added by a later
rebase, can still only read local files.

The `[update]` config keys still parse so existing configs stay valid, but they
have no effect.

### 2026-11-05: Categories in the spaces view

Status: committed as `104b3847` on `fork/call-home-and-categories`.

- A "category" button next to "new" creates a named category.
- Drag a space onto a header to put it first in that category, between rows to
  place it, or onto the blank row above a header to end the section above. Dropping
  above the first header makes it uncategorized again.
- Click a header to collapse it. It then shows the space count and the most urgent
  agent status inside. The focused space stays visible, and keyboard navigation
  skips the hidden ones.
- Right-click a header to rename or delete it. Deleting keeps the spaces and closes
  nothing.

Design decisions:

- **Client-side, by design.** Stored in `<state dir>/client-shell/<endpoint>.categories.json`,
  beside the chrome preferences. There is no change to the session file, wire
  protocol, or API. The trade-off: categories are per machine, and the API and CLI
  cannot see them.
- **Server order stays the master list.** A category only partitions it. A drop saves
  the category, then uses the existing move call, skipping it if nothing would change.
- **A drop is all or nothing.** If the category cannot be saved, nothing moves.
- **Category ids are never reused.** The file stores `next_id`. Otherwise a client
  still showing a deleted category could drop a space into a newer category that
  took its id. Files from before `next_id` fall back to one past the highest id.
- **Only drawn with mouse capture on,** because headers can only be used by mouse.

The code is in `src/client/shell/categories.rs`, tests in
`src/client/shell/tests/workspace_categories.rs`.

Upstream docs under `docs/` do not mention categories.

### 2026-11-10: Workflows, local tooling, agent pointer

- `website-deploy` and `label-next-release-issues` now only run on
  `herdrdev/herdr`. They run on pushes to `master` and need upstream's secrets.
  They use the same `if: github.repository == 'herdrdev/herdr'` guard that upstream
  already puts on `pr-gate`, `stale-close`, `preview`, and `release`. The other
  workflows still run and use Actions minutes: `ci` on pushes to `master` and on
  pull requests, and `nix`, `distribution`, and `windows-arm64` only when a push to
  `master` or a pull request touches their paths. Pushing another branch runs
  nothing.
- `justfile` uses `uv run --no-project python` when uv is installed, and `python3`
  otherwise, so CI is unchanged. The system `python3` here is 3.10, and two
  maintenance test modules import `tomllib`, which needs 3.11.
- `AGENTS.md` points agents at this file.

### 2026-12-02: Fork release workflow

`.github/workflows/fork-release.yml` builds the branch picked under "Use workflow
from" in the Actions tab and publishes a GitHub Release tagged
`fork-<date>-<short sha>`. It builds Linux x86_64 (static musl), macOS x86_64 and
aarch64, and the Windows x86_64 zip with its ConPTY runtime. Assets keep upstream's
names, and a `SHA256SUMS` file is attached.

- It only runs when started by hand, and it only builds. Tests come from `ci`,
  which runs on pushes to `master` and on pull requests.
- GitHub offers "Run workflow" only for workflows on the default branch, so this
  file must stay on `master`. The branch picker then runs the copy on the chosen
  branch.
- No custom build channel. `HERDR_BUILD_CHANNEL` stays unset, so `herdr --version`
  shows the upstream version. The channel is passed to `install.ps1` for Windows
  remotes and feeds remote version checks, so a fork-only value could break remote
  installs. The release tag records the commit instead.
- A new file rather than an edit to `build-artifacts-manual.yml` or `release.yml`,
  so rebases never conflict on it. The cost is a copy of `release.yml`'s build job
  that can drift.

### 2026-12-02: Keep the layout when many panes exit at once

Why: on 2026-12-02 at 03:16, something outside herdr killed all 24 pane processes
of the Windows session within about 11 seconds, 15 of them within 60 ms. They exited
with code -1, which herdr classes as an ordinary exit. Herdr removed every pane and
space, and autosave replaced the 9-space layout. Only the 15-minute snapshot throttle
happening to allow a copy saved it.

- Three or more panes exiting on their own, each within 2 seconds of the one before,
  make a burst. The layout captured just before the burst's first exit goes to
  `session-recovery/` beside `session.json`, with a `persist.exit_burst` warning in
  the server log that names the file. The newest 10 copies are kept, with no throttle.
- Once a burst fires, later exits belong to it until 30 seconds pass without one, and
  it writes only one file. Otherwise stragglers (up to 3 s apart in the incident)
  would start a new burst, capture a layout already missing the first cluster, and
  leave the newest file as the worst one.
- Only exits herdr did not cause count. A pane herdr closes leaves the layout before
  its process ends, and handoff exits are skipped. A normal server stop saves and
  leaves the event loop before panes die, so it never counts. One known exception:
  a worktree removal whose shell respawn then fails still reaches the hook, so a
  failed removal of a space with three or more panes can write an extra file.
- Exits that come more than 2 seconds before a burst are not part of it, so the
  saved layout lacks those panes.
- Restore it with `herdr session recover`, below. The log line says so.
- Cost: one in-memory layout capture on the first exit of each 2-second window,
  including ordinary single exits. Each exit already triggers an autosave of the
  same size.
- Code in `src/app/exit_burst.rs`, hooked into `PaneDied` handling in
  `src/app/api.rs`. The writer is `preserve_exit_burst` in `src/persist/writer.rs`.

### 2026-12-02: `herdr session recover`

- `herdr session recover [<name>]` lists the session's saved layouts, newest first:
  `session-recovery/`, `session-snapshots/`, and `session-backups/`. Each line shows
  the UTC time and age, the source, the space and pane counts, and the file. It
  changes nothing. Without a name it uses the session herdr would use there:
  `--session`, then `HERDR_SESSION`, then the default.
- `--restore <number|path>` stops the session if it is running, copies the current
  `session.json` into `session-recovery/` (so the swap can be undone the same way),
  and writes the chosen file as `session.json` byte for byte. Then start herdr as
  usual. Numbers shift whenever a layout is saved, so the list prints paths too.
- Files are checked with the server's own parser (`persist::parse_session_file`):
  older formats are accepted, newer ones refused. A layout that lists as
  restorable also loads.
- Refusals, all before anything changes:
  - stopping a running session from inside herdr (`HERDR_ENV=1`), which would kill
    the command after the stop and before the swap;
  - a session whose socket gives a connection error other than "not running", since
    a live server would overwrite the restored file on exit;
  - a session directory that does not exist, so a typo cannot create a session.
- The kept copy is not pruned by `--restore`. The next burst prunes the directory
  back to 10.
- **No live restore, by decision.** It never adds a layout to a running server. If
  you need an old layout back, restarting the server is fine. Doing it live would
  mean renumbering clashing ids, repeating startup-only setup, and a new API method.
- Help: `herdr session recover --help`. The text lives in `HELP` in
  `src/cli/session_recover.rs` and feeds the clap spec too.
- Code in `src/cli/session_recover.rs`, plus `replace_session_for_recover` in
  `src/persist/writer.rs`, `save_bytes_to_path` (split out of `save_json_to_path`)
  in `src/persist/io.rs`, and `parse_session_file` in `src/persist.rs`. Test:
  `tests/cli/fork_session_recover.rs`.

## Left alone on purpose

- `herdr plugin install` and `plugin update`: the user runs them, and they fetch
  from a repository the user chose.
- SSH remote attach and saved machines: they connect only to hosts the user
  configured, though saved machines reconnect without a command each run.
  **Caveat:** a herdr already installed on a remote host is accepted as is. If it
  is an upstream build, it makes its own update checks from that host.
- Programs running in panes, including agent CLIs. Their network use is their own.
- Opening a clicked link in the browser.
- `distribution/install.sh` and `install.ps1`: only run by hand, and they still
  download upstream builds.
- Docs under `docs/`, which still describe update behaviour and the `[update]`
  keys. The fork does not publish them.
- `Home: https://herdr.dev` in `herdr --version` output: text only.

No telemetry or analytics code exists upstream, and there are no HTTP crates;
curl was the only HTTP path found.

## Testing

Use `just ci` (format, clippy, then `cargo nextest` and the script tests), not plain
`cargo test`. Many tests change process-wide environment or signal state, so in one
shared process different unrelated tests fail at random.

Installed on this machine: `just` and `cargo-nextest` (via `cargo install --locked`),
and Zig 0.16.0 at `~/.local/share/zig/0.16.0`, linked from `~/.local/bin/zig`.

`just ci` passes here, apart from the known failure below. `just check` also runs the
Windows cross lint. That needs the Windows SDK, set up once
with `just setup-windows-cross`, which asks you to accept Microsoft's SDK license.

Known failure, not caused by this fork:
`client_mode::sigwinch_refreshes_host_palette_without_resizing` also fails on a clean
upstream checkout in this WSL environment.

## Rebasing on upstream

- Check the category hooks survived: `grep -rn 'categories\|SidebarRow' src/client/shell --include='*.rs' -l`.
  Any new code that lists spaces for navigation should go through
  `navigation_workspace_entries`, or it will walk server order instead of display order.
- Run `grep -rn CALL_HOME_ENABLED src` and confirm every gate survived.
- Check new upstream network code: `grep -rnE 'curl|https?://' src`. Anything
  that spawns its own process instead of using `curl_command()` skips the backstop.
- Tests fail if a command gate or the curl backstop is lost:
  `tests/cli/fork_call_home.rs`, plus tests in `src/noninteractive_process.rs` and
  `src/remote/attach.rs`.
- Check the exit burst hook still runs before a dying pane is removed:
  `grep -n note_pane_exit_for_recovery src/app/api.rs`. It must stay after the
  early returns for popup, worktree-removal, and respawning panes, and before
  `self.state.handle_app_event(ev)`. Upstream changes to `PaneDied` handling can
  move either side.
- Compare the build job in `.github/workflows/fork-release.yml` with the one in
  `release.yml`: Rust toolchain, Zig version, build tools, libghostty-vt settings,
  and Windows packaging.
- **No test covers the background check gate** in `auto_updates_enabled`
  (`src/app/mod.rs`). Debug builds already disable that path, so tests pass with or
  without it. Check it by hand on a release-profile build: put a logging `curl` shim
  first on `PATH`, run `herdr server` with isolated `XDG_*` dirs and socket paths,
  and confirm the shim logs nothing.
