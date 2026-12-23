# AIDE

Native IDE for Rust/Go/C in Rust. Cargo workspace, binary `aide` (crate `app`). See README.md for features.

## Layout

- `crates/text` rope buffer · `syntax` tree-sitter, `lexical.rs` (line-based highlighting: JSON/TOML/YAML, `sql.rs` dialects, `langs.rs` table of other languages read by `generic.rs`) · `workspace` fs trait, index, settings, `encoding.rs`, `trash.rs` + `trash/` (Recycle Bin, Trash) · `editor` documents/views, `folds.rs`, `expand.rs` (extend/column selection), `wrap.rs` (rows of wrapped lines), `snippet.rs` (tab stops)
- `crates/lang*` language bundles · `process` ProcessHost trait + JSON streams, `pty*.rs` pseudo-terminals · `term` terminal screen emulation (`screen.rs`, `grid.rs`) and key encoding · `runner` build/run/test discovery and parsers
- `crates/lsp`, `dap`, `acp` protocol state machines (no I/O) · `vcs` git parsers, `tree.rs` changes tree, `rows.rs` diff rows, `conflict.rs` merge conflicts, `change.rs` single changes, `stash.rs` · `plugin` wasm host · `tools` tool registry
- `crates/agent` MCP server · `ui` layout/keymap/scene · `gfx` wgpu renderer, `starter.rs` (start-up: splash first, then the window), `splash*.rs`, `canvas.rs`
- `crates/app`: `ide.rs` state, `commands/` tools, `paint/` drawing (`gutter.rs` folding arrows, guides, `icons.rs` pixel icons, `welcome.rs` empty editor area with recent projects), `input.rs`, `run.rs`, `run_custom.rs` (`.aide/run.toml`), `text_field.rs` (caret/selection of every text field), `fields.rs` (which field gets keys and clicks), `unsaved.rs` (ask before losing changes, New File, Save As), `replace.rs` (Replace, marked matches; painted by `paint/highlights.rs`), `replace_files.rs` (Replace in Files), `bookmarks.rs`, `file_encoding.rs` (encoding, auto-save), `history.rs` (back/forward, recent files, closed tabs), `mouse.rs` (scroll bar, zoom, dropped files), `form.rs` (form dialogs) with `run_form.rs`/`run_templates.rs`/`run_options.rs` (Run Configurations dialog, its kinds, suggestions from the project), `run_menu.rs` (toolbar list of configurations by language) and `open_form.rs` (Open dialog), `shortcuts.rs` (user `keymap.toml`), `sql.rs` (SQL dialect choice), `markdown.rs` (Markdown blocks, rendered view state; painted by `paint/markdown.rs`), `lsp.rs`, `assist.rs` (completion, navigation) with `complete.rs` (words of the file, call parentheses) and `imports.rs` (imports of completions, Organize Imports), `occurrences.rs` (uses of the symbol at the caret), `calls.rs` (call hierarchy), `quickfix.rs`, `hints.rs`, `semantic.rs`, `lens.rs`, `toolchain.rs`, `problems.rs`, `coverage.rs`, `agent_review.rs`, `session.rs`, `prefs.rs` (Preferences dialog), `appearance.rs` (theme, code font), `updates.rs` (notice of a newer release), `modal.rs` (popups/dialogs: own OS window when windowed, in-window when headless), `tooltip.rs`, `status.rs` (memory meter), `shell_path.rs` (PATH of the login shell on macOS), `dev.rs` (developer mode `--dev`: timers, `dev.*` tools in `commands/dev.rs`), `refresh.rs` (throttled/deferred server requests), `rest.rs` (pause language servers of an unused instance), `projects.rs` (open project, new instance), `taskbar.rs` (running instances, projects in the taskbar menu; `taskbar_win.rs` Jump List, `taskbar_mac.rs` Dock menu), `quit_mac.rs` (Quit on macOS), `os_dialog.rs` (system file dialogs), `close.rs` (close many tabs), `disk.rs` (files changed outside AIDE: reload/keep bar painted by `paint/disk_bar.rs`; tree-preserving folder reload), `debug/` (`ui.rs` Debug window, `tree.rs`/`watches.rs` variables, `control.rs`, `inline.rs`/`hover.rs` values in the editor, `remedy.rs`/`offer.rs` install offers), `agent.rs` (ACP session), `agents.rs` (known agents, detection), `agent_page.rs` (Agent tab over the editor area), `agent_term.rs` (agent's own program in a terminal), `term_select.rs` (selecting text there), `plugins.rs`, `find.rs`, `find_files.rs` (threaded project search), `syntax.rs` (background parsing of large files), `search_form.rs`, `menu.rs` (context menu), `fileops.rs` (tree file actions), `vcs.rs` (status, marks), `git/` (Git tool window: `actions.rs`, `keys.rs`, `load.rs` background diff/log, `rollback.rs`, `partial.rs` (single changes), `operation.rs` (background git: merge, rebase, stash, amend), `ignore.rs` (.gitignore); painted by `paint/git.rs`, `paint/git_diff.rs`), `term_session.rs` (a program in a terminal, shared by shells and agents; painted by `paint/term.rs`), `shell_tabs.rs` (Terminal window), `terminal.rs` (its Commands tab), `tabs.rs` (split panes), `tab_order.rs` (move, pin), `snippets.rs` (`snippets/builtin.toml`, user files), `compare.rs` (Compare page), `local_history.rs` (versions on disk; call `keep_version` before writing a user's file), `conflicts.rs` (resolving merge conflicts), `keymaps/*.toml`
- `samples/` demo projects, sample plugin, mock ACP agent
- `bin/macos-app.sh` builds `AIDE.app` (used by the release and CI)
- `install.ps1`, `install.sh` install the latest release (asset names come from `.github/workflows/release.yml`)
- `docs/screens/` README screenshots
- `assets/` icon (`make_icon.py` draws `aide.png`, `aide-64.png` window icon, `aide.ico` exe icon linked by `crates/app/build.rs`)

## Conventions

- All state lives in `Ide` on the UI thread; workers report through channels drained in `Ide::tick`.
- New user action = a tool in `crates/app/src/commands/` (`.command(title)` puts it in the palette); bind keys in `keymaps/`.
- Dependencies go behind traits in `Services` (OS facts and spawning instances: `System`); tests use `test_services_with(MemoryFs, MockProcessHost)`.
- Tool arguments use 1-based line/column.
- Format with `cargo fmt` (width 160); keep `cargo clippy --workspace --all-targets` clean.

## Commands

- Test: `cargo test --workspace`
- Run: `cargo run -p aide-app -- samples`
- Headless for agents: `aide samples --headless --mcp-port 47110` (stop with tool `window.quit`)
