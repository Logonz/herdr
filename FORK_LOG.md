# Fork log

Tracks how this fork (`Logonz/herdr`) differs from upstream (`herdrdev/herdr`).
Keep it updated whenever fork work is planned or finished.

## Wanted changes

Things we want but have not done yet.

- [ ] Replace the installed `~/.local/bin/herdr` with a fork build. **Only when
  David explicitly says so.** It is still the upstream binary, so it keeps calling
  home until then. Build it with a plain `cargo build --release`. At swap time,
  delete `~/.config/herdr/release-notes.json` if it exists: notes the old binary
  saved for a newer version would keep advertising an update the fork cannot install.
- [ ] Remote install still prompts "install the X asset", then fails with the
  `HERDR_REMOTE_BINARY` hint once approved. Nothing is left half done, but the
  prompt should not offer it.
- [ ] Decide what to do with `~/.local/state/herdr/agent-detection/remote/`.
  Manifests cached from herdr.dev still load if their version is at least the
  bundled one, so they can shadow fork edits to `src/detect/manifests/` unless
  the bundled version is bumped.
- [ ] Decide whether to delete the update code outright. It is kept for now so
  rebases stay cheap, but the fork carries about 4,000 lines it never runs.
- [ ] Decide whether to disable the inherited GitHub workflows (`preview`,
  `release`, `distribution`, `website-deploy`, `stale-close`, and others).

## Changes made

### 2026-11-05: Disable call-home features

Status: in the working tree, not committed.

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

Use `cargo nextest` (what `just test` runs), not plain `cargo test`. Many tests change
process-wide environment or signal state, so in one shared process different unrelated
tests fail at random. Neither `just` nor `cargo-nextest` is installed on this machine yet.

Building needs Zig 0.16.0, which is not installed here either; point `ZIG` at a copy.

Known failure, not caused by this fork:
`client_mode::sigwinch_refreshes_host_palette_without_resizing` also fails on a clean
upstream checkout in this WSL environment.

## Rebasing on upstream

- Run `grep -rn CALL_HOME_ENABLED src` and confirm every gate survived.
- Check new upstream network code: `grep -rnE 'curl|https?://' src`. Anything
  that spawns its own process instead of using `curl_command()` skips the backstop.
- Tests fail if a command gate or the curl backstop is lost:
  `tests/cli/fork_call_home.rs`, plus tests in `src/noninteractive_process.rs` and
  `src/remote/attach.rs`.
- **No test covers the background check gate** in `auto_updates_enabled`
  (`src/app/mod.rs`). Debug builds already disable that path, so tests pass with or
  without it. Check it by hand on a release-profile build: put a logging `curl` shim
  first on `PATH`, run `herdr server` with isolated `XDG_*` dirs and socket paths,
  and confirm the shim logs nothing.
