# Manual terminal checks

These checks require a real interactive terminal and a private tmux socket.
They complement the automated test suite; they are not run by CI.

The repeatable PTY version is `python3 scripts/pty_smoke.py`; it uses a fresh
socket, a 100x30 xterm PTY, deadline based reads, and cleanup on every path.

### Command drawer and desktop interactions

The automated `desktop_flow` smoke check drives the release binary with SGR mouse
reports, terminal focus loss, nested Exposé and Quick Look, and draft cancellation.
Use the following additional checks on a private socket when verifying a terminal
emulator or an SSH client by hand.

- [ ] On Home, type `/`, hover over `/split` and click it. Check that the row
  stays still, the underlying window selection stays put and the target step
  names the correct window. Click the command label to return to the same row.
- [ ] Right-click a window, select `/split`, choose another window and drag
  the divider. Temporarily open `/`, cancel and verify the ratio is unchanged.
- [ ] In `/expose`, drag one tile to another tile's edge. Confirm both previews
  appear before release. Cancel and compare the pane IDs and dimensions.
- [ ] Use Space to browse previews. Mark windows with `m` and Ctrl/Shift-click,
  press `g` to stage them and cancel to return to the same marked windows.

### General terminal checks

1. Build with `cargo build --release` and run `./target/release/jm` from a normal
   shell. Confirm it launches in the Fullscreen studio by default (`1049h`) with
   8 quick commands, up to 6 Live Workspaces, and an embedded Active Workspace
   Preview card on wide terminals (`>= 80x24`). Repeat with `--inline` after
   printing a few lines of shell output to confirm the compact inline region
   preserves native scrollback above it without entering an alternate screen or
   enabling mouse capture.
2. Type `/`, then `/res`; verify filtering, Tab completion, Up/Down navigation,
   Esc, and the empty-session message.
3. Run `/new`, create a temporary session, choose its resume action, and detach
   with the native tmux prefix. Confirm the original shell returns.
4. Start a private tmux server, run a foreground editor or shell command in a
   pane, and open `jm` using the README's `run-shell` / `display-popup` binding.
   It expands `JUSTMUX_CLIENT=#{q:client_name}` and `JUSTMUX_PANE=#{q:pane_id}`
   in the launching client's context. Resume a second session and
   confirm `switch-client` occurs while the original process remains alive.
5. Open the popup again and press Esc or `/quit`; confirm the underlying pane
   is unchanged. Run `/exit` in a pane or in the popup and confirm it detaches
   only your client. Reattach to verify the original pane is still running.
6. Resize a narrow popup and test `/list`, `/rename`, `/kill`, `/window`,
   `/pane`, and `/split`. Confirm `/split` (or the Home `Split` tab) opens
   the interactive 2x2 Visual Split Studio cleanly (see the dedicated checklist
   below), `/list` and `/resume` show live captured terminal previews on wide
   screens, and `/kill` shows the Codex-style Approval Card defaulting to
   Cancel.
7. Test the zero-learning studio UX, modes, `@` targeting, and themes:
   - On an empty Command & @Jump bar, press `↓` to open the `/` command menu,
     `?` to open `/help`, and `1`–`9` to jump straight to a numbered live
     workspace.
   - Press `Shift+Tab` to cycle `Command & @Jump` -> `Live Radar` (browse
     sessions with live terminal output preview) -> `Quick Launch` (Enter
     launches/attaches workspace).
   - Type `@` standalone and after `/kill ` / `/rename ` / `/split ` to verify
     the `@ Targets` popup, Tab completion, and direct execution.
   - Press `Ctrl+P` (or `Ctrl+K` inside `/help`) to return straight to the `/`
     palette; confirm `Ctrl+K` inside an active text input still kills to end
     of line.
   - Test bare commands (`resume`), natural phrases (`new demo`, `split right`,
     `split down`, `kill demo`), and exact session names without `/`.
   - Press `Ctrl+T` to cycle themes, and open `/theme` (or `/theme aurora`) to
     verify live preview, `Esc` revert, and `Enter` apply.
   - Press `Ctrl+b` on the home screen to verify the prefix-retirement message,
     and explore `/codex`, `/claude`, `/antigravity`, `/vibe`, `/boost`, and
     `/compact` tribute views/toasts.
   - Re-run with `NO_COLOR=1 ./target/release/jm` and `jm doctor` to confirm
     clean fallback colors, resolved `Config:` status, `Screen mode:`, and
     `Theme:` output.
8. Test unified TOML config, `/config`, and Fullscreen mouse support:
   - Run `./target/release/jm --print-config > /tmp/jm-test-config.toml`, edit
     `theme = "codex"` or `screen_mode = "inline"`, and launch
     `./target/release/jm --config /tmp/jm-test-config.toml` plus
     `--fullscreen` / `--theme claude` to confirm `CLI > Env > config.toml > defaults`
     precedence.
   - Open `/config`, move across all 8 rows with `↑`/`↓`, toggle settings with
     `←`/`→`/`Enter`, verify restart hint `"Takes effect on next jm launch (press s to save)"`
     when changing `screen_mode`/`mouse`/`inline_height`, and press `s` to save
     to `/tmp/jm-test-config.toml`.
   - Open `/theme`, select a preset, and press `s` to confirm it persists to
     the active config file.
   - In Fullscreen mode (`mouse = true`), verify mouse scroll navigates lists
     and left-clicking a picker/Live Radar row selects and opens it without
     leaving mouse capture enabled after exit or tmux attach.
9. Interrupt with Ctrl+C and SIGTERM and verify raw mode and the cursor are
   restored. In default Fullscreen mode, the original screen and mouse mode
   should return; with `--inline`, the shell prompt should follow the UI.

Do not run these destructive steps against a user's default server. Replace
the tmux socket with a unique `-L` name or a temporary `-S` path and clean it
up after the check.

### 2x2 Visual Split Studio checklist

Pending manual verification on a real terminal and private tmux socket (do not
mark complete until actually exercised):

- [ ] **Launch paths:** Verify `/split` activates the Home `Split` tab
  (`[ ◫ Split ]`) and `Enter`/click on a session or window opens the studio, and
  verify `/split @session:window` opens the studio directly anchored to that
  target.
- [ ] **Layout orchestration (max 2x2):** Focus panes via `1`–`4`, `Tab` /
  `Shift+Tab`, and mouse clicks; split horizontally with `h` (`|`) /
  `[h] Split H` and vertically with `v` (`-`) / `[v] Split V`; confirm a 5th
  split is refused cleanly at the 2x2 limit; transpose directions with `t` /
  `[t] Flip`; remove a pane with `x` / `Del` / `Backspace` / `[x] Remove`;
  and reset to 1x1 with `r` / `[r] Reset`.
- [ ] **Window fill & swap:** Move through candidate windows and `+ New shell`
  with `↑`/`↓` and confirm browsing skips stealing occupied windows from other
  slots; press `Space` or click an occupied window row and confirm the two
  slots swap cleanly.
- [ ] **Live SGR preview scrolling:** Confirm ANSI/SGR output renders inside
  window-backed canvas panes and scrolls cleanly via `PgUp`/`PgDn`,
  `Home`/`End`, `Ctrl+U`/`Ctrl+D`, and mouse wheel over individual canvas panes
  (updating the `↑ +N` badge).
- [ ] **Cancel safety:** Stage splits and window swaps, press `Esc`, and confirm
  `tmux list-windows` / `tmux list-panes` on the private socket are unchanged.
- [ ] **Apply, pane focus, and handoff:** Build a multi-pane layout mixing
  existing windows and `+ New shell`, select a non-`#1` slot, press `Enter` or
  click `[Enter] Apply & Enter`, and confirm tmux runs `join-pane` /
  `split-window`, focuses the pane matching the selected slot, and cleanly
  disables mouse capture / restores terminal state on tmux handoff.

## Automated PTY assertions

Run `cargo build --release`, then
`python3 scripts/pty_smoke.py --cast /tmp/justmux-inline-regression.cast`.
The script uses a fresh named socket and real 100x30 PTYs. It verifies the
original `jm` PID becomes the native tmux client, sends a pane command whose
result is checked via tmux, detaches, and compares complete termios attributes.
It also checks `/new` creates the named native session with the requested cwd,
that the session survives `/quit`, and that Ctrl+C and SIGTERM restore termios
and the cursor. `--inline` checks answer actual cursor-position reports, start below
existing shell output, resize the PTY, and check that the shell returns below
the interface. Inline output must not emit alternate-screen, whole-screen
clear, scrollback-clear, or mouse-capture sequences. Default Fullscreen checks
alternate-screen entry/exit, mouse-capture entry/cleanup, `--config` precedence
with CLI overrides, and restoration after Ctrl+C and SIGTERM.
In both modes a bracketed paste containing a newline waits for Enter. The
handoff test also checks that JustMux disables bracketed paste and restores
terminal input before the native tmux client starts.
The pane `/exit` check links the same window into two sessions and verifies
that neither client detaches while they share the window. Once only one
client is viewing it, `/exit` detaches that client and restores the pane's
terminal modes. Popup checks use two clients and a foreground `sleep`.
Cancellation, switching, and `/exit` preserve the process PID and leave the
second client on its original session. All child waits and command calls have
deadlines, and cleanup runs on failure.

These automated PTY checks do not constitute Ghostty, iTerm2, Terminal.app,
Vim or Codex visual/manual acceptance. The test's small ANSI screen model
validates cursor reports and output placement; visual appearance and actual
SSH/network latency still need an interactive terminal check.

Verified on macOS ARM64 with tmux 3.8: the repeatable PTY assertions above all
passed, including two clients attached to the same source session. The popup
was opened by actual Prefix+j input; cancellation and `/resume` preserved the
source sleep PID and did not switch the other client. A real capture was written
to `/tmp/justmux-inline-regression.cast`, leaving the checked-in demo unchanged.

## npm distribution checks

`node scripts/test-npm-install.mjs --pty` packs the real Rust executable and
installs it into a temporary global prefix using a loopback fixture registry.
It checks both command names, an incomplete install's error message, and a
version update using explicit fixture executables. It then runs the external
attach and two-client popup assertions above through the installed npm launcher.
No packages are published and the user's global npm installation is unchanged.

Verified on 2026-11-17 on macOS ARM64 with Node.js 24.22.2, npm 11.19.1, and
tmux 3.8: these npm checks and all nine direct Rust PTY checks passed. The new
PTY capture is `/tmp/justmux-npm-release-validation.cast`. All four native npm
artifacts were built locally with Rust 1.100.0, macOS SDK 27.2, Zig 0.17.1, and
cargo-zigbuild 0.24.1. Intel macOS and both Linux executables passed architecture
inspection; their runtime behavior has not been verified on those platforms.

The published `0.1.0` packages were also checked against the public npm registry:
all five integrity values matched the local tarballs, and an anonymous fresh
`npm install --global --prefix <temporary-directory> justmux@latest` succeeded.
Both command names resolved through that prefix's `PATH`. External attach/detach
and two-client popup cancellation/switching passed through this public npm install;
the temporary installation was removed afterward. This remains automated PTY
coverage rather than named-terminal visual acceptance.

## npm startup update prompt

The updater runs before the Rust interface and only for interactive global npm
launches. Run its automated tests together with the launcher and release tests,
then exercise the actual npm entry point in offline PTYs:

```sh
node --test npm/justmux/test/*.test.cjs tests/*.test.mjs
python3 scripts/test-npm-update-pty.py
```

Verified on 2026-11-18 on macOS ARM64 with Node.js 24.22.2 and tmux 3.8:
all 58 JavaScript tests and all 57 Rust tests passed, along with Rustfmt,
Clippy with warnings denied, and the native release build. All 16 offline
update-picker PTY scenarios passed. The actual npm entry point used a cached
newer version, a native execution fixture, and an npm recording fixture.
Enter selected Update, arrows and j/k navigated, 1/2/3 selected directly, and
Esc/Ctrl+D selected Skip. Ctrl+C and SIGTERM/SIGHUP/SIGQUIT restored the terminal
before exiting with their expected status. A narrow resize kept navigation
usable, a failed update continued to the native executable, and yes/no letters
did not select anything. Every path preserved complete terminal attributes
and restored the cursor without an alternate screen, whole-screen clear, or
mouse capture. npm received the exact version and existing global prefix with
canonical input and echo restored; the native fixture inherited the original
launcher PID. These fixtures never perform a real npm update or network request.

Unit tests also check that Skip only affects one launch, while Skip this version
survives daily metadata refreshes and a subsequent release prompts again. A
bare Esc regression uses Node's actual key decoder, including its `meta` flag.
The real public-registry check took about 2.6 seconds on this Mac. The default
deadline is therefore three seconds; a regression test permits a valid response
taking longer than one second while retaining the bounded-timeout assertions.

The installation check was rerun with the native binary from a temporary build
directory:

```sh
node scripts/test-npm-install.mjs --binary <temporary-build>/release/jm --pty
```

This also runs the 16 updater scenarios using a copy of the package that npm
actually installed. The native attach/detach and two-client popup checks still
use the real Rust executable, with update discovery disabled for those checks.

For named-terminal acceptance after publishing the updater, install it into a
disposable global npm prefix, then launch that version when a newer release
exists. Verify the initial Update highlight, Up/Down and Enter, Esc to skip, and
Ctrl+C returning to the shell. Select Skip and restart to see the prompt again;
select Skip this version and restart to confirm the dismissal. Confirm Update
upgrades that prefix and asks for a fresh launch. Repeat offline and confirm
startup continues. Named-terminal visual acceptance remains manual; the
automated public-registry upgrade check is recorded below.

## Public npm upgrade acceptance

Verified on 2026-11-18 on macOS ARM64: `justmux@0.1.1`,
`justmux-darwin-arm64@0.1.1`, and `justmux-linux-x64@0.1.1` became publicly
downloadable, with each tarball's integrity matching the local release.

A disposable global npm prefix installed the local preview `0.1.0` tarball
containing the new updater, with its native dependency fetched from public npm.
This preview differs from the original public `0.1.0`, which has no updater.
With an empty update cache, the real installed entry discovered public `0.1.1`
and displayed the three-choice picker in a PTY. Pressing Enter invoked real
`npm install`, successfully upgraded that private prefix, and exited with status
0. Both `jm` and `justmux` subsequently reported `jm 0.1.1`; the native optional
dependency was also exactly `0.1.1`. Complete termios attributes and the cursor
were restored. The user's installation remained unchanged, and the disposable
prefix and caches were removed. The observed picker latency was about 1.9
seconds, followed by about 4.6 seconds for the upgrade.

The actual user installation was separately checked in a PTY: it remained the
local preview `0.1.0`, discovered public `0.1.1`, and showed all three choices.
Ctrl+C restored the terminal and exited with status 130. Its real update cache
now records `0.1.1` without a dismissal, leaving the next interactive launch
ready for the user to test Update, Skip, or Skip this version.

Local generated evidence is retained under `dist/update-test/`:
`public-upgrade-report.json`, `public-upgrade.cast`,
`installed-update-menu-report.json`, and `installed-update-menu.cast`.
These are actual PTY captures, rather than named-terminal visual acceptance.
