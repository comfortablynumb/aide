# AIDE

<img src="assets/aide.png" alt="The AIDE icon" width="96">

A native IDE for **Rust, Go, C and C++**, written in Rust, that also runs some 40 other languages and talks to their language servers. One process, GPU-rendered, keyboard-first, and built to be driven by AI agents: every action a person can take is a tool an agent can call.

```
aide my-project
```

- [A quick tour](#a-quick-tour)
- [Features](#features)
- [Install](#install)
- [Build and run](#build-and-run)
  - [Command line](#command-line)
- [Using the IDE](#using-the-ide)
  - [Highlighting](#highlighting) · [Markdown](#markdown-the-rendered-view) · [Searching](#searching) · [Project tree](#project-tree) · [Editing](#editing) · [Completion](#completion) · [Snippets](#snippets) · [Editor tabs](#editor-tabs) · [Comparing files](#comparing-files) · [Preferences](#preferences) · [Other languages](#other-languages)
  - [Run configurations of your own](#run-configurations-of-your-own) · [Programs that ask for input](#programs-that-ask-for-input) · [Mouse feedback, tooltips and moving dialogs](#mouse-feedback-tooltips-and-moving-dialogs)
  - [Several projects](#several-projects) · [Trusting a folder](#trusting-a-folder) · [Large projects and large files](#large-projects-and-large-files) · [The Debug tool window](#the-debug-tool-window)
- [Agents: the MCP server](#agents-the-mcp-server)
- [Developer mode](#developer-mode)
- [Profiler](#profiler)
- [Problems and coverage](#problems-and-coverage)
  - [Check on save](#check-on-save) · [The list of tests](#the-list-of-tests)
- [Version control](#version-control)
  - [The Git tool window](#the-git-tool-window) · [Checks and pull requests on GitHub](#checks-and-pull-requests-on-github)
- [Terminal](#terminal)
- [The Agent tab](#the-agent-tab)
  - [Asking from where you are](#asking-from-where-you-are) · [Several agents at once](#several-agents-at-once) · [When you are in another program](#when-you-are-in-another-program)
- [Plugins](#plugins)
- [Settings](#settings)
- [Architecture](#architecture)
- [Tool windows](#tool-windows)
- [Toolchain](#toolchain)
- [Project state](#project-state)
- [Continuous integration and releases](#continuous-integration-and-releases)
- [What is not included](#what-is-not-included)
- [License](#license)

## A quick tour

The screens below are AIDE on the `samples` folder of this repository (`aide samples`).

**Edit, run.** The project tree on the left, tabs with the Agent tab first, inferred types and usage counts in the text, a green ▶ beside `main`, and the output of the run in the tool window below. The top bar has the run configuration, Run / Debug / Profile / Build / Stop, search and Preferences.

![The editor with a Rust file, the project tree and the output of a run](docs/screens/editor.png)

**Complete.** Functions and methods with their signatures while you type; Enter adds the parentheses and shows the parameters. See [Completion](#completion).

![The completion list after typing strings.To in a Go file](docs/screens/completion.png)

**Debug.** Breakpoints in the gutter, the paused line marked, values beside the code, frames and a variables tree below. See [The Debug tool window](#the-debug-tool-window).

![The debugger paused at a breakpoint in a Go function, with frames and variables](docs/screens/debug.png)

**Find.** Search Everywhere, Go to File, Find Action and Go to Symbol in one popup. See [Searching](#searching).

![Go to File listing the files that match main](docs/screens/search.png)

**Configure a run with a form.** A tree on the left: your saved configurations, then the kinds a new one can be, grouped by language. Every field has its help under it, says what leaving it empty means, and offers what the project has. See [Run configurations of your own](#run-configurations-of-your-own).

![The Run Configurations dialog: a tree of kinds grouped by language on the left, the form of Cargo run with help under every field, and Applies to at the top right](docs/screens/run-configurations.png)

**Work with an agent.** The Agent tab lists the coding agents installed and hosts the one you choose. See [The Agent tab](#the-agent-tab).

![The Agent tab offering the coding agents found on the machine](docs/screens/agent.png)

More screens: [the list of tests](#the-list-of-tests), [Git changes](#version-control), [the Open dialog](#several-projects), [Preferences](#preferences).

## Features

| Area | What you get |
|---|---|
| Editor | Rope buffer, multiple carets, undo groups, auto-indent, auto-pairs, line and block comments, move/duplicate/join/sort lines, folding, word wrap, snippets, column selection, extend selection, indent guides, a minimap, Surround With, files kept in their encoding, line endings and indentation, find and replace with every match marked, matching brackets, zoom, a context menu, a question before unsaved changes are lost, incremental tree-sitter highlighting for Rust, Go, C and C++, built-in highlighting for some 60 more languages (JSON, YAML, XML, SQL with a choice of dialect, Makefile, Python, shell ...) without a language server, a rendered view of Markdown with images and links, also beside the text, sticky scroll, a list of what was copied, a view of images, split panes, preview tabs, selected text dragged with the mouse, unsaved text kept through a crash |
| Navigation | Search Everywhere (Shift Shift), Go to File, Find Action, Go to Symbol (project-wide, through the language server), File Structure, Go to Line, Go Back / Forward, Go to Last Edit Location, next and previous problem, Recent Files, Find and Replace in file, Find and Replace in files (text or regex), bookmarks, TODO comments, breadcrumbs |
| Code insight | Completion that adds missing imports, Organize Imports, documentation and error messages under the mouse, parameter info, inlay hints (parameter names and inferred types), semantic highlighting (parameters, macros, type names, enum members), usage counts after function declarations, quick fixes (Alt+Enter), go to definition (Ctrl+click), implementation and type definition, find usages, call hierarchy, type hierarchy, the other uses of the symbol under the caret marked, rename with a list of the changes first and one undo for all files, reformat — through the language server: clangd, rust-analyzer, gopls, and those of about 50 other languages when they are installed |
| Validation | Three layers in one Problems window: tree-sitter syntax errors as you type, language server diagnostics, compiler output of the last build |
| Build and run | Zero configuration, and programs run in a terminal, so you can answer what they ask: run configurations are detected from `Cargo.toml`, `go.mod`, `CMakeLists.txt`, `package.json`, `pyproject.toml` and two dozen other project files, or a single file of some 40 languages. CMake projects are built as Debug, Release or one of their presets, on request with checks for memory errors. Gutter ▶ next to `main` and tests. Your own configurations go in `.aide/run.toml` |
| Tests | Run all tests, the one under the caret, or only those that failed; a list of the tests beside the output, with what passed, failed or was skipped, from which a test is opened or run again, for the test tools of some fifteen languages; single tests also of Catch2 and doctest. See [The list of tests](#the-list-of-tests) |
| Coverage | Run Rust, Go and C tests with coverage, or load an lcov report; covered and missed lines are marked in the gutter |
| Version control | Git: a tree of changes with staging checkboxes beside a diff of the selected file (one text or side by side), commit from the window, log of any branch with cherry-pick, revert and new branch, gutter change marks, branch in the status bar, history, annotate, rollback, staging and rolling back single changes, amend, stash, branches, merge, rebase and interactive rebase, merge conflicts resolved in the editor or in three columns, tags; any two files side by side |
| GitHub | Whether the checks (CI) of what you pushed passed, in the status bar and as a list; the log of what failed, with links into your code; pull requests made from a dialog |
| Local history | Earlier versions of every file you or an agent changed, kept without Git |
| Terminal | Your shell in a real terminal, in as many tabs as you like, where paths and web addresses are links; full-screen programs such as vim, htop and lazygit work |
| Debugger | Debug Adapter Protocol client (lldb-dap, gdb, Delve for Go): gutter breakpoints that follow edits, conditional and log breakpoints, hit counts, a stop when a variable changes, stops at panics and exceptions, attaching to a running program, stepping, run to cursor, threads and frames, a variables tree with changed values marked, watches, expression evaluation, set value, values shown in the code, a console where you type to the program, memory, disassembly and registers |
| Profiler | Runs Rust, Go and C programs and shows where the time goes as a flame graph and a list of functions |
| Agents | Built-in MCP server exposing more than 600 tools in 38 toolsets behind 5 meta-tools; an Agent tab the size of the editor that finds the coding agents installed (Claude, Codex, OpenCode, Gemini CLI, ...) and either runs the agent's own program in a terminal, with everything its interface offers, or hosts it through the Agent Client Protocol and shows its file changes as diffs to accept or reject; a list of everything the agent changed, to keep or undo piece by piece; several agents at once, each in a Git worktree; commit messages drafted by the agent, and your changes reviewed by it before you commit; questions about code, errors, failed runs and checks, changes, commits and merge conflicts written down for you, with what the agent needs to know. See [Asking from where you are](#asking-from-where-you-are) |
| Notifications | While you work in another program: an agent is done or needs an answer, the checks of a push have ended, a program in a terminal calls; a click leads there. See [When you are in another program](#when-you-are-in-another-program) |
| Plugins | Sandboxed WebAssembly plugins with a capability manifest |
| Keymaps | A default preset, plus VS Code and Emacs presets; every shortcut can be changed in Preferences |
| Trust | Nothing of a folder you have not seen before runs until you say so: no language server, build script or Git hook |
| Look | Dark and light theme, or the one of the system, and any installed font of one width for the code |

## Install

One command downloads the latest release for your system and installs it. Nothing else is needed: no Rust toolchain, no account.

Windows (PowerShell), into `%LOCALAPPDATA%\Programs\aide`, added to your `PATH` and to the Start menu:

```powershell
irm https://raw.githubusercontent.com/comfortablynumb/aide/main/install.ps1 | iex
```

Linux (x86_64) and macOS (Apple silicon), into `~/.local/bin`. On Linux AIDE is added to the applications menu of the desktop; on macOS the application itself goes to `~/Applications/AIDE.app` and `~/.local/bin/aide` starts it:

```sh
curl -fsSL https://raw.githubusercontent.com/comfortablynumb/aide/main/install.sh | sh
```

The scripts are `install.ps1` and `install.sh` at the top of the repository. The archives they fetch are on the [releases page](https://github.com/comfortablynumb/aide/releases), for installing by hand.

From a checkout, with options:

```
.\install.ps1                         # latest release
.\install.ps1 -Version v0.2.0         # that release
.\install.ps1 -Archive aide.zip        # a release you downloaded yourself
.\install.ps1 -Dir C:\tools\aide -NoPath -NoMenu   # another folder, PATH and Start menu left alone

./install.sh
AIDE_VERSION=v0.2.0 AIDE_DIR=/usr/local/bin ./install.sh
AIDE_ARCHIVE=aide.tar.gz AIDE_NO_MENU=1 ./install.sh   # a downloaded release, menu left alone
```

Running the command again replaces the installed program with the latest release. AIDE can stay open meanwhile: its windows go on with the old version until you close them, and the next one you start is the new one.

A program you built or unpacked yourself adds itself to the menu with `aide --add-to-menu`. That writes `AIDE.lnk` into the Start menu folder of your account (`%APPDATA%\Microsoft\Windows\Start Menu\Programs`), or `applications/aide.desktop` and an icon into `~/.local/share`. To uninstall, delete these, the program, and the user folder (see Settings).

### Newer versions

When a newer AIDE was released, the status bar says so (`AIDE 0.9.0 is available`). Click it to open the page of the release, copy the install command, or skip that version.

- AIDE looks once a day while a window is open, by asking GitHub for the address of the latest release with `curl`. Nothing about you or your project is sent, and nothing is downloaded or installed.
- **Check for Updates** in Find Action (tool `help.check_updates`) looks at once, says what it found, and offers a skipped version again.
- Preferences ▸ Updates turns the daily look off, as does this in the user `settings.toml`:

```toml
[updates]
check = false
```

## Build and run

Requires a Rust toolchain (stable) and a GPU with Vulkan, DirectX 12 or Metal.

```
cargo build --release
target/release/aide path/to/project
```

Run the tests with `cargo test --workspace`.

Optional external tools, found on `PATH` when present:

| Tool | Used for |
|---|---|
| `clangd`, `rust-analyzer`, `gopls` | Code insight for C and C++, Rust, Go |
| `lldb-dap` (LLVM) or `gdb` 14+; `dlv` for Go | Debugging |
| `git` | Version control |
| [`gh`](https://cli.github.com), GitHub's own program | [Checks and pull requests](#checks-and-pull-requests-on-github) |
| `cargo`, `go`, `cmake`, `clang` | Building and running your projects |
| The programs and language servers of [other languages](#other-languages) | Running their files and projects; code insight |

Without a language server AIDE still highlights, reports syntax errors, builds, runs and tests.

Developed and tested on Windows 11 with clangd 21, rust-analyzer 1.99, gopls 0.25, lldb-dap of LLVM 21 with Python 3.10 (Rust and C), gdb 17 (on a gcc-built program), Delve 1.27 and git; macOS and Linux builds are untested. Notes per server: rust-analyzer reports syntax errors as you type and type errors after a save (it runs `cargo check`); gopls sends no inlay hints unless configured to; clangd needs to know how the files are compiled, which AIDE finds out from CMake or make (see "Building C and C++").

### Command line

```
aide [PATH]... [OPTIONS]

PATH                  A folder opens as the project; a file opens in an editor
                      tab, wherever it is (relative to the current folder)
--open <FILE>         Open a file in an editor tab (repeatable); a relative
                      FILE is looked up in the project folder
--screenshot <PNG>    Render one frame without a window, save it and exit
--size <W>x<H>        Window size in logical pixels (default 1280x800)
--headless            Run without a window; serve agents until `window.quit`
--trust               Run what the project brings along (language servers,
                      Git, builds) without asking, for this time (see Trusting a folder)
--no-mcp              Do not start the MCP server
--mcp-port <PORT>     Port for the MCP server on 127.0.0.1 (default: any free)
--mcp-level <LEVEL>   Highest tool level agents may use: read, edit, execute (default), system
--add-to-menu         Add AIDE to the Start menu (Windows) or the applications menu
                      (Linux) and exit; the installers do this
--dev                 Developer mode, for working on AIDE itself: timers and the `dev.*` tools

aide mcp              Bridge MCP over stdin/stdout to the running instance
```

Examples:

```
aide samples --open rust-demo/src/main.rs
aide notes.txt                      # one file, no project
aide samples ../todo.md C:/logs/app.log   # a project plus files from elsewhere
aide samples --screenshot shot.png --size 1600x1000
aide samples --headless --trust --mcp-port 47110
aide samples --dev --mcp-port 47110        # measure AIDE itself, see Developer mode
```

On Windows `aide.exe` is a window program, so no console opens beside it. It still prints to the terminal it was started from, but the shell does not wait for it: the prompt may come back before the text of `--help`. `aide --help | more` waits, and so do pipes and scripts that read its output.

The `samples/` folder holds a small Rust, Go and C project, a sample plugin and a scripted agent to try everything on.

## Using the IDE

Shortcuts below are the default preset. Every command is also in Find Action (Ctrl+Shift+A), which shows its shortcut.

On a Mac press **Cmd** where a shortcut says Ctrl (Cmd+C, Cmd+V, Cmd+A, Cmd+S, Cmd+Z ...); Control works too, which matters for the shortcuts macOS keeps for itself, such as Cmd+Q. Option is Alt for shortcuts and otherwise types the third character of a key (`@`, `[`, `{` on many layouts). The shortcuts are shown with `Cmd+` and `Option+` there; `keymap.toml` and the tools for agents spell them `ctrl` and `alt` on every system, so a keymap file works everywhere.

| Task | Shortcut |
|---|---|
| Search Everywhere / Go to File / Find Action | Shift Shift / Ctrl+Shift+N / Ctrl+Shift+A |
| Find / Find Next / Replace / Go to Line | Ctrl+F / F3 / Ctrl+R / Ctrl+G |
| Find in Files / Replace in Files | Ctrl+Shift+F / Ctrl+Shift+R |
| Toggle Bookmark / Show Bookmarks | F11 / Shift+F11 |
| Go Back / Go Forward / Recent Files / Reopen Closed Tab | Ctrl+Alt+Left / Ctrl+Alt+Right / Ctrl+E / Ctrl+Shift+T |
| New File / Save / Save As | Ctrl+N / Ctrl+S / Ctrl+Shift+S |
| Cut / Copy / Paste / Select All / Undo / Redo | Ctrl+X / Ctrl+C / Ctrl+V / Ctrl+A / Ctrl+Z / Ctrl+Shift+Z |
| Completion / Quick Documentation | Ctrl+Space / Ctrl+Q |
| Quick fixes (Show Context Actions) / Parameter Info | Alt+Enter / Ctrl+P |
| Go to Symbol | Ctrl+Alt+Shift+N |
| Go to Definition / Find Usages / File Structure | Ctrl+B or Ctrl+Click / Alt+F7 / Ctrl+F12 |
| Switch Between Header and Source (C) | Alt+O |
| Go to Next / Previous Problem | F2 / Shift+F2 (F8 / Shift+F8 in the VS Code preset) |
| Go to Last Edit Location | Ctrl+Shift+Backspace (Ctrl+K Ctrl+Q in the VS Code preset) |
| Go to Implementation / Type Definition / Show Callers | Ctrl+Alt+B / Ctrl+Shift+B / Ctrl+Alt+H |
| Rename (Shift+Enter in its prompt lists the changes first) / Reformat | Shift+F6 / Ctrl+Alt+L |
| Organize Imports | Alt+Shift+O |
| Run / Run Current File / Choose Configuration / Build / Stop | Shift+F10 / Ctrl+Shift+F10 / Alt+Shift+F10 / Ctrl+F9 / Ctrl+F2 |
| Run Failed Tests | Alt+Shift+F9 |
| Debug / Resume / Step Over / Into / Out / Toggle Breakpoint | Shift+F9 / F9 / F8 / F7 / Shift+F8 / Ctrl+F8 or click the line number |
| Duplicate line / Delete line / Comment / Move line | Ctrl+D / Ctrl+Y / Ctrl+/ / Alt+Shift+Up, Down |
| Block comment / Join lines / New line below / Matching bracket | Ctrl+Shift+/ / Ctrl+Shift+J / Shift+Enter / Ctrl+Shift+M |
| Extend / Shrink Selection / Column selection | Ctrl+W / Ctrl+Shift+W / drag with Alt |
| Toggle Word Wrap | Alt+Z |
| Insert Snippet / next, previous place to fill in | Ctrl+J, or type its name and Tab / Tab, Shift+Tab |
| Surround With | Ctrl+Alt+T |
| Fold or unfold a block / Fold All / Unfold All | Ctrl+. or the arrow in the gutter / Ctrl+Shift+, / Ctrl+Shift+. |
| Code larger / smaller / as in the settings | Ctrl+= or Ctrl+wheel / Ctrl+- / Ctrl+0 |
| Next occurrence / All occurrences / Caret above, below | Alt+J / Ctrl+Alt+Shift+J / Ctrl+Alt+Up, Down |
| Split Right / Unsplit / Go to Other Split | Ctrl+\\ / Ctrl+Shift+\\ / F6 |
| Commit | Ctrl+K |
| Next / previous change since the last commit / Roll it back | Ctrl+Alt+Shift+Down / Ctrl+Alt+Shift+Up / Ctrl+Alt+Z |
| Markdown: rendered view / back to the text | Ctrl+Shift+V or the Preview button / Escape |
| Project tree: New File / Rename / Delete / Copy / Paste / Copy Path / Find in Folder / Context menu | Ctrl+N / F2 / Delete / Ctrl+C / Ctrl+V / Ctrl+Shift+C / Ctrl+Shift+F / Shift+F10 or right-click |
| Move Tab Left / Right | Ctrl+Shift+Page Up / Page Down, or drag the tab |
| Editor tab: context menu (Close, Close Other Tabs, Close All Tabs, ...) | right-click the tab |
| Preferences | Ctrl+Alt+S, or the gear button at the right of the top bar |
| Open Project (system folder dialog) / Open Recent Project / Open File (system file dialog) | Ctrl+Alt+O / Ctrl+Alt+Shift+O / Ctrl+O |
| Tool windows: Project, Usages, Run, Debug, Problems, Git, Terminal | Alt+1, Alt+3, Alt+4, Alt+5, Alt+6, Alt+0, Alt+F12 |
| Agent tab | Alt+9 |
| Ask Agent (about the code, problem, run or paused program that has the keyboard) | Alt+A |

### Highlighting

Rust, Go, C and C++ are highlighted from a syntax tree (tree-sitter), with or without a language server. C++ is `.cpp`, `.cc`, `.cxx`, `.hpp`, `.hh`, `.hxx` and the like; a `.h` file counts as C++ in a project with more C++ than C source files. Every other language below is highlighted line by line from its characters alone — no grammar, no language server, nothing to install:

| Kind | Languages (by extension or file name) |
|---|---|
| Data | JSON (`.json`, `.jsonc`, `.json5`), TOML (`.toml`, `Cargo.lock`), YAML (`.yaml`, `.yml`), INI and friends (`.ini`, `.cfg`, `.conf`, `.properties`, `.env`, `.editorconfig`, `.gitconfig`), ignore files (`.gitignore`, `.dockerignore`) |
| Markup and style | XML (`.xml`, `.svg`, `.xsd`, `.plist`, `.csproj`, `.pom` ...), HTML (`.html`, `.ejs`, `.jsp` ...), Vue, Svelte, CSS (`.css`, `.scss`, `.sass`, `.less`) |
| Build and scripts | Makefile (`Makefile`, `.mk`), Dockerfile (`Dockerfile`, `Dockerfile.dev`), CMake (`CMakeLists.txt`, `.cmake`), shell (`.sh`, `.bash`, `.zsh`, `.fish`), PowerShell (`.ps1`), batch (`.bat`, `.cmd`), Terraform / HCL (`.tf`, `.hcl`), Groovy / Gradle, patches (`.diff`, `.patch`) |
| Programming | Python, JavaScript, TypeScript, Java, Kotlin, Scala, Clojure, C#, F#, Visual Basic, Objective-C, Ruby, PHP, Perl, Lua, Swift, Zig, Dart, D, Nim, Crystal, Haskell, OCaml, Elm, Elixir, Erlang, Gleam, R, Julia, Lisp, Scheme and Racket, Fortran, Pascal, Solidity, GDScript, Nix, Tcl, AWK, Verilog, VHDL, shaders (GLSL, HLSL, WGSL), Protocol Buffers, GraphQL |
| SQL | `.sql`, `.ddl`, `.dml`, and per dialect `.pgsql`, `.psql`, `.mysql`, `.sqlite`, `.tsql` |

These colour comments (also over several lines), strings, numbers, the keywords, types and constants of the language, function calls, and what the kind of file has besides: tags, attributes and entities in XML/HTML; sections and keys in INI; selectors and properties in CSS; targets, variables and directives in a Makefile; added and removed lines in a patch. They are approximations: a string that runs over several lines (a Python docstring, a template literal) is coloured only on its first line. A new language is one entry in the tables of `crates/syntax/src/langs.rs` and `more_langs.rs` (extensions, comment marks, quotes, word lists). Files of other kinds show as plain text.

#### SQL dialects

![An SQL file coloured as PostgreSQL, with the list of dialects open from the status bar](docs/screens/sql.png)

SQL is coloured as one of five dialects: Standard SQL, PostgreSQL, MySQL / MariaDB, SQLite and SQL Server. The dialect adds its own keywords and types (`RETURNING`, `JSONB`, `AUTO_INCREMENT`, `NVARCHAR` ...) and its own rules: `#` comments and `"` strings in MySQL, `[names]` in SQL Server, `$1` and `$tag$` in PostgreSQL.

- Click the language at the right of the status bar (`sql (PostgreSQL)`) or run **SQL: Select Dialect...** from Find Action, and pick one. Open SQL files are recoloured at once.
- The choice is kept in the user settings as `[sql] dialect = "postgresql"` (`standard`, `postgresql`, `mysql`, `sqlite`, `sqlserver`); the same section in a project's `.aide/settings.toml` wins for that project.
- A file whose extension names a dialect (`.pgsql`, `.mysql`, `.sqlite`, `.tsql`) keeps that one.
- Agents: `sql.set_dialect {"dialect": "mysql"}`, `sql.select_dialect`.

### Markdown: the rendered view

![A Markdown file shown rendered: headings, a list with task boxes, a quote, a code block and a table](docs/screens/markdown.png)

A Markdown file (`.md`, `.markdown`) has a **Preview** button at the top right of its editor. It, Ctrl+Shift+V, or **Markdown: Toggle Rendered View** in Find Action switch the tab between the text and its rendered view; the **Source** button or Escape returns to the text.

- Rendered: headings, bold, italics, inline code, links, bulleted and numbered lists with nesting and task boxes, quotes, fenced code blocks, rules and tables, wrapped to the width of the editor.
- The view is read only and follows the file: edit the text, switch back, and it shows the change. Scroll with the wheel, the arrow keys, Page Up / Page Down, Space, Home and End.
- Each open file remembers whether it is rendered and how far it is scrolled.
- **Links** can be clicked: one to a heading scrolls there, one to a file opens it (`notes.md#setup`, `src/main.rs`), and a web address opens in your browser.
- **Images** of the project are drawn (PNG, JPEG, GIF and WebP), also from `<img src="logo.png" width="96">`. Images on the web are not loaded: AIDE shows their description. Other HTML is shown as text.
- **Select and copy**: drag over the rendered text, double-click a word or triple-click a paragraph (Shift+click extends), Ctrl+A for all of it, then Ctrl+C or the menu of a right click. It is copied as it reads: a wrapped paragraph is one line, table cells are divided by tabs, and there are no Markdown marks. A link opens with a click and can be selected by dragging. The rendered view cannot be edited, so pasting works in the text only. Agents: `markdown.select_all`, `markdown.copy`.
- **Side by side**: **Markdown: Toggle Side by Side** (Alt+Shift+V; Ctrl+K V in the VS Code preset) shows the text on the left and the rendered view, which follows what you type and where you scroll, on the right.
- Agents: `markdown.toggle_preview` returns `{"rendered": true}`, `markdown.toggle_side_by_side`, `markdown.open_link {"target": "#install"}`.

![The text of a Markdown file on the left and its rendered view with an image and links on the right](docs/screens/markdown-side.png)

```
{ "name": "aide", "size": 3, "ok": true }      key  string  number  constant
[workspace.package]                             table
version = "0.2.1"   # release                   key  string  comment
```

The icons of the buttons are drawn by AIDE itself, so they look the same on every system whatever fonts it has.

### Editing

- **Clipboard.** Cut, Copy and Paste work in the editor, in every text field, on the rows of the tool windows and in the agent's terminal. In the editor, Cut and Copy take the whole line when nothing is selected.
- **Paste from History** (Alt+V; Alt+Y in the Emacs preset) lists the last 30 things copied in AIDE; type to search them, Enter pastes. They are kept in memory only, up to 1 MB, and are gone when AIDE closes. **Clear Clipboard History** in Find Action clears them at once.
- **Text fields** (search, forms, commit message, agent message, terminal command line, ...) have a caret and a selection: arrows, Home/End, Ctrl+arrows by word, Shift to select, Ctrl+A, and click, double-click or drag with the mouse. In the message to an agent Shift+Enter starts a new line.
- **Tool windows.** Click a row and Shift+click another, drag, or press Shift+Up/Down to select rows; Ctrl+A selects all, Ctrl+C copies. Without a selection Ctrl+C copies everything. In the Git window it copies the diff shown, with `+` and `-`; commits, logs and output there are rows like any others.
- **Agent's terminal.** Drag to select, double-click for a word, triple-click for a line. Ctrl+C copies while something is selected and goes to the program otherwise.
- **Dragging.** Press on the selected text and drag it to another place of the file; with Ctrl held it is copied. A line shows where it will go, Escape lets go, and one Undo takes it back.
- **After a crash.** Unsaved text, also of files without a name, is written to `unsaved/` in AIDE's data folder a second after you stop typing (at most every ten seconds while you go on). If AIDE or the computer goes down, the next start opens those files again with the changes, still unsaved. Closing AIDE normally removes the copies; files over 4 MB are left out.
- **Lines and case.** Join Lines, Sort Lines, To Upper Case and To Lower Case are in Find Action.
- **Extend Selection** (Ctrl+W) selects more with every press: the word, the text in the brackets, the brackets, the expression, the line, the block, the file. **Shrink Selection** (Ctrl+Shift+W) goes back.
- **Columns.** Drag with Alt held to select a rectangle: every line gets a caret, so typing changes all of them. Alt+Shift+click adds a single caret.
- **Folding.** A line followed by deeper indented ones has an arrow in the gutter; a click (or Ctrl+.) hides them behind `...`. It goes by indentation, so it works in every language. Going to a hidden place (a search, an error, a definition) opens its block.
- **Word wrap** (Alt+Z, for the file in view; Preferences ▸ Editor ▸ General for all) shows a long line on several rows, broken between words and indented like the line. Up, Down and the page keys move by rows, Home and End go to the ends of the line. The text in the file stays as it is. Parameter hints are left out of lines that wrap.
- **Sticky scroll.** The lines that begin the blocks you are in (a type, a function, a loop) stay at the top while their text scrolls; click one to go there.
- **Breadcrumbs** over the text show the folders, the file and the function around the caret. Click one, or press Alt+Home, to choose a neighbour. Both can be turned off in Preferences ▸ Editor ▸ General.
- **Indent guides** are on, and dots and arrows for spaces and tabs off, until changed in Preferences ▸ Editor ▸ General.
- **Encodings.** A file is saved the way it was stored: UTF-8 with or without a byte order mark, UTF-16 (LE, BE), and anything that is not valid UTF-8 as Windows-1252. The status bar shows which; click it to choose another. A character that Windows-1252 lacks turns the file into UTF-8 when saving, and the status bar says so. Agents: `file.set_encoding {"encoding": "UTF-8"}`.
- **Line endings.** A file keeps the ones it has. The status bar shows `LF` or `CRLF`; click it to save the file with the other. Agents: `file.set_line_ending {"ending": "CRLF"}`.
- **Indentation.** A file is indented the way its text is, tabs or 2, 3, 4 or 8 spaces, whatever the settings say; only an indentation given in `.editorconfig` or the project's own settings goes first, and `detect_indentation = false` switches this off. The status bar shows it, for example `2 spaces`; click it to choose another for this file, or to convert the whole file to spaces or tabs (also **Convert Indentation to Spaces** / **to Tabs** in Find Action). Converting changes only the white space before the text and is one step to undo.
- **Bookmarks.** F11 marks the line of the caret (its number is highlighted) and Shift+F11 lists the marks; Next and Previous Bookmark are in Find Action. They move with the text and are kept with the project.
- **Marks.** The bracket that belongs to the one at the caret is marked, and so are the other places of the selected text and every match of the last search (Escape clears those).
- **Mouse.** Right-click the text for a menu with the common commands. The scroll bar can be dragged, Shift+wheel scrolls sideways, Ctrl+wheel zooms, and the view scrolls while you select past its edge. Drop a file on the window to open it, or a folder to open it as a project.
- **Reformatting.** **Reformat Code** formats the selected lines when text is selected, else the whole file. **Reformat Changed Lines** (Find Action) formats only the lines that differ from the last commit, so that a commit holds no other changes. The language server does the formatting. While rust-analyzer still loads the project it does not know your last edits, so AIDE asks you to try again in a moment instead of applying an answer that does not fit. Agents: `editor.reformat_selection`, `editor.reformat_changed`.
- **Accents and input methods.** Dead keys and input methods show what is being composed at the caret.
- **Saving by itself.** With Preferences ▸ Editor ▸ Saving ▸ *Save when leaving the window*, changed files are saved when you switch to another program; not those that were also changed on disk, nor those without a name.
- **Unsaved changes.** Closing a tab or the window asks first: Enter saves, Delete closes without saving, Escape goes back. **New File** (Ctrl+N) opens an empty tab without a name; saving it asks where to put it.

### Searching

Find (Ctrl+F) and Find in Files (Ctrl+Shift+F) share three options, shown as buttons under the text and kept between searches:

| Option | Button | Key | Effect |
|---|---|---|---|
| Match case | `Aa` | Alt+C | Off: case is ignored unless the text has an upper-case letter |
| Whole words | `W` | Alt+W | `tot` no longer matches `total` |
| Regular expression | `.*` | Alt+X | The text is a regex, e.g. `fn \w+_of` |

**Replace** (Ctrl+R; Ctrl+H in the VS Code preset) has a second field for the new text; Tab moves between the two. Enter replaces the match that is selected and goes to the next, Ctrl+Enter or **Replace All** replaces every match as one edit, so one Ctrl+Z brings them all back. The prompts show how many matches there are. In a regular expression `$1` is the first group:

```text
Find     (\w+)\.unwrap\(\)      (with .* on)
Replace  $1?
```

Find in Files adds a **file mask** (press Tab, or click the field) and a scope. The mask is a comma- or space-separated list matched against the path inside the project:

| Mask | Searches |
|---|---|
| `rs` or `*.rs` | Rust files |
| `rs, toml` | Rust and TOML files |
| `src/*` | everything below `src` |
| `*.go !*_test.go` | Go files except tests |
| `!target/*` | everything outside `target` |

The scope is the whole project, or one folder when the search was opened from the Project tree (**Find in Folder...** in its context menu, or Ctrl+Shift+F while the tree has the keyboard); the prompt shows it on the right. Matches are listed in the Usages tool window.

**Replace in Files** (Ctrl+Shift+R; Ctrl+Shift+H in the VS Code preset) adds a field for the new text. Enter lists the matches in the Usages tool window, then a dialog says how many there are in how many files and asks. Files open in a tab are edited there and left unsaved; the others are written to disk, in the encoding and with the line endings they had. **One Undo takes all of it back**, in the files on disk too ([Changes of several files](#changes-of-several-files)). With more than 20,000 matches it only reaches the open files, and [Local History](#local-history) has what the others were; with more than 100,000 nothing is replaced.

**Show TODO Comments** (Find Action) lists every `TODO`, `FIXME`, `HACK` and `XXX` of the project.

Agents replace with `search.replace_in_files {"text": "old_name", "replacement": "new_name", "whole_word": true, "glob": "rs"}`, which does not ask, and use the same search: `search.find_in_files {"text": "fn \\w+_of", "regex": true, "whole_word": false, "glob": "rs !target/*", "folder": "rust-demo"}`.

### Around a symbol

These ask the language server (rust-analyzer, gopls, clangd):

- **The other uses in the file** are marked when the caret rests on a name.
- **Go to Implementation** (Ctrl+Alt+B) goes from a trait, an interface or one of its methods to what implements it, **Go to Type Definition** (Ctrl+Shift+B) from a variable to its type. Several places are listed in the Usages window.
- **Show Callers** (Ctrl+Alt+H) and **Show Callees** show who calls a function, or what it calls, as a tree in the Usages window. Right or the arrow opens a level, Left closes it, Enter goes to the place:

```
v twice   src/main.rs:13
  > area  src/main.rs:9
  > main  src/main.rs:19
```

- **Type Hierarchy** (Ctrl+H, or Subtypes and Supertypes in Find Action) shows, as the same kind of tree, what implements a trait or interface or derives from a type, and what a type builds on.

Agents: `nav.implementations`, `nav.type_definition`, `nav.callers`, `nav.callees`, `nav.subtypes` and `nav.supertypes`, each with `{"path": "src/main.rs", "line": 13, "column": 5}`.

#### Renaming

**Rename** (Shift+F6) asks for the new name of the symbol at the caret:

- **Enter** renames it in every file that uses it. Files open in a tab are changed there, the others on disk, so a name used in 41 files does not leave 41 tabs. What changed is saved, except in tabs that had unsaved changes before.
- **Shift+Enter** lists the lines first, in the Usages window, with the old name in red and the new one in green:

```
[x] src/main.rs  (2 lines)
       9  fn area→size() -> i32 {
      19  println!("{}", area→size());
[ ] src/old.rs  (1 line)
       4  area→size();
```

Enter or a click goes to a line; Space or the box leaves a file out; **Rename in 1 File** (or Ctrl+Enter) makes the change and **Cancel** gives it up. When a file changed since the list was made, nothing is written and the status bar names it.

A Rust module is renamed together with its file, and what names both follows. That cannot be listed first: AIDE says so, and Enter renames it.

#### Changes of several files

A rename, a quick fix in more than one file (such as "Extract module to file", which also creates one) and Replace in Files count as one change:

- **Undo** (Ctrl+Z) takes it back in all files at once, also in those that were never open, and **Redo** makes it again. This happens in a file of the change when the change is the last thing done there; if you typed something after it, Undo takes that back first.
- **Undo or Redo the Last Change in Several Files** (Find Action) does the same from anywhere.
- Files that were changed in the meantime stay as they are, and the status bar names the first of them.
- All or nothing: when one of the files cannot be changed, none is. What each file was before is in [Local History](#local-history).

Agents: `refactor.rename {"path": "src/main.rs", "line": 9, "column": 4, "new_name": "size"}` returns the changed files; with `"preview": true` it only returns the lines before and after, and `refactor.apply_preview` or `refactor.cancel_preview` follows. `refactor.undo` takes the last change of several files back, and makes it again when called once more.

**Ctrl+click** (Cmd on macOS): while the key is held, the name under the mouse is underlined and the pointer becomes a hand; a click goes to where it is defined. On an `#include` it opens the file. In C, a name whose declaration is all the language server knows leads on to the body in the source file.

**Resting the mouse** on a name for half a second shows its documentation and type; on an underlined place, the message of the error or warning, too. It goes away with the mouse, a key or a scroll. While a program is stopped in the debugger, values are shown instead.

**Go to Last Edit Location** goes to where you changed the text last, whatever you looked at since; again, and it goes to the change before that. Changes a few lines apart count as one place.

### C headers and source files

AIDE does this itself, so it also works before clangd is ready and without it. Edits can be undone and are not saved until you save.

- **Switch Between Header and Source** (Alt+O, or **Header or Source** in the editor's menu) goes from `stats.h` to `stats.c` and back, to the same function when the caret is on one. The two may be in different folders (`include/` and `src/`); of several files with the name, the one with the same functions is taken.
- **Create Definition** (Alt+Enter on a declaration) writes the body into the source file, behind the function that comes before it in the header, and puts the caret into it. Parameters without a name get one.
- **Create Declaration** (Alt+Enter on a function) declares it in the header, inside the include guard. A `static` function is declared further up in its own file.
- **New C Header and Source...** (menu of the Project tree in a project with C files, or Find Action) asks for a name and creates both files, the header with its guard.

For example, with this in `stats.h`:

```c
int spread(const double *, size_t);
```

Create Definition adds this to `stats.c`:

```c
int spread(const double *arg1, size_t arg2) {
    return 0;
}
```

The header and its source file need the same name. Switching works for C++ as well; definitions and declarations are written for C only. Agents have the tools `c.switch_header_source`, `c.create_definition`, `c.create_declaration` and `c.new_pair`.

### Building C and C++

**What clangd needs to know.** clangd understands a file only with the options it is compiled with: include folders, defines, the language version. When you open a C or C++ file, AIDE looks for them and shows clangd where they are:

1. A `compile_commands.json`, `compile_flags.txt` or `.clangd` of your own always comes first, in a folder above the file or in `build/`.
2. For a CMake project, AIDE runs `cmake` in the background, in a build tree of its own (`build/aide`). This also works with Visual Studio and Xcode, for which CMake writes no `compile_commands.json`: AIDE writes it from what CMake tells.
3. For a Makefile, AIDE asks `make` what it would do (`make --dry-run --always-make`) and reads the compiler's commands from that. Nothing is compiled, although make runs what the Makefile has in `$(shell ...)` and lines marked with `+`. The result is kept in `.aide/flags`.
4. Else the build trees `cmake-build-debug`, `cmake-build-release`, `out` and `builddir` are looked into.

It is done once per project, and again when you save a `CMakeLists.txt`, a preset file or a Makefile. **Read C and C++ Build Flags** in Find Action does it at once. To switch it off: Preferences ▸ Editor ▸ Code Insight, or `build_flags = false`.

**Build type.** The list of run configurations has a row **Build type: Debug...** for CMake projects. It offers Debug, Release, RelWithDebInfo, MinSizeRel and the configure presets of `CMakePresets.json` and `CMakeUserPresets.json`. The choice is remembered for the project, and any other than Debug is shown beside the name of the configuration, for example `app · Release`. Each has a build tree of its own, so going back and forth does not build everything again:

| Choice | Build tree |
| --- | --- |
| Debug | `build/aide` |
| Release | `build/aide-release` |
| Preset `fast` | `build/aide-preset-fast` |
| Debug with checks for memory errors | `build/aide-checked` |

**Single tests.** Each test of GoogleTest (`TEST`, `TEST_F`, `TEST_P`, `TYPED_TEST`), Catch2 and doctest (`TEST_CASE`, `SCENARIO` and their variants) has a green ▶ beside it. A click builds only the program with that test and runs only the test. This needs a CMake project. The place where a test failed is a link in the Run window and is listed in Problems.

**Memory errors.** **Check for Memory Errors (Sanitizers)**, at the end of the same list and in Find Action, builds programs so that they check themselves while they run. A read past the end of an array, the use of freed memory and the like then end the program with a report instead of going unnoticed:

```
==8884==ERROR: AddressSanitizer: heap-buffer-overflow on address 0x11f96f8a0160
WRITE of size 4 at 0x11f96f8a0160 thread T0
    #0 0x7ff6c70e110a in main src/main.cpp:8        <- a link
```

The first line of your own code in the report is marked in the editor and listed in Problems. The checks are the address sanitizer and, on Linux and macOS, also the one for undefined behaviour (`path:line: runtime error: signed integer overflow`). They work with clang, gcc and Microsoft's compiler, for CMake projects and for single files; for Makefiles add `-fsanitize=address` to the flags yourself. Checked programs run about half as fast. AIDE sets `ASAN_OPTIONS` and `UBSAN_OPTIONS` only if you have not.

Agents: `run.build_state`, `run.set_build_type {"build_type": "Release", "sanitizers": true}`, `c.read_build_flags`, `test.run {"name": "Sum.adds", "path": ".../sums.cpp"}`.

### Project tree

Folders show a folder icon (open when expanded) and an arrow; files show a page icon, tinted for the languages AIDE knows best.

Right-click a file or folder (or press Shift+F10) for its menu: New File, New Folder, Find in Folder, Copy, Paste, Copy Path, Copy Relative Path, Compare With, Local History, Rename, Delete, Open in Terminal, Show in Explorer (Reveal in Finder on macOS, Show in File Manager on Linux) and Reload from Disk. Arrow keys and Enter work in the menu; Escape or a click elsewhere closes it.

The tree follows the disk by itself: files and folders that another program adds, renames or deletes (a script, a `git pull` in a terminal, the file manager) appear and go within about two seconds, and at once when you come back to the AIDE window. Open folders and the selection stay. Files left out by `.gitignore` stay out, and a changed `.gitignore` is applied. When files came or went, and when you come back to the window, the Git status is refreshed too. This runs in the background and only asks each folder when it last changed; the more folders a project has, the longer the pause between two looks, so that it takes a fiftieth of one processor core at most, and less while another program is in front.

**Reload from Disk** (also **Reload All from Disk** in Find Action, tool `workspace.reload`) reads the whole project folder again right away, should you not want to wait. The tree stays as it is; only a folder that no longer exists is forgotten. Open tabs stay too, and the ones whose file changed ask what to do (see [Files changed outside AIDE](#files-changed-outside-aide)).

- New File takes a name that may include folders (`util/text.rs`) and opens the file.
- **Copy and Paste** (Ctrl+C, Ctrl+V; Cmd on macOS) use the system's clipboard for files. What you copy in the tree can be pasted in Explorer, Finder or another AIDE window, and files and folders copied there, one or many, can be pasted into the tree. They go into the selected folder. A dialog asks for the name of the copy first, or for one name per file when there are several (up to eight; the others keep their names, with `copy` added where one is taken). Where the own name is taken a free one is suggested (`notes copy.md`), and a name that is in use is marked in red and not accepted, so nothing is ever overwritten. Enter pastes, Escape cancels. Large folders are copied in the background. Pasted into a text, copied files become their paths.
- A click on a file opens it in a tab of its own, or shows the tab it already has, and leaves the keyboard in the tree, so Ctrl+C right after it copies the file; Escape or a click in the text goes to the editor. A double click or Enter opens the file with the caret in it.
- **Drag** a file or folder onto another folder to move it; AIDE asks first.
- Rename and move take open editors along, and what names the file:
  - **C and C++**: the `#include` lines that led to it are corrected in every file of the project, and so are the includes inside a file that moved. `#include "stats.h"` becomes `#include "numbers.h"`; after moving `stats.h` into `math/`, `#include "math/stats.h"`.
  - **Rust**: renaming `shapes.rs` to `forms.rs` changes `mod shapes;` and every path that uses it when rust-analyzer is ready, and only the `mod` line without it. The folder `shapes/` is renamed as well. Moving a module to another folder changes nothing else.
  - Files that are open are changed in their tab, where Undo works; the others on disk, with the version before in Local History.
- The tabs of a file close when it is deleted.
- **Delete** asks first (Enter deletes, Escape keeps) and moves the file or folder to the Recycle Bin of Windows or the Trash of macOS and Linux, where it can be restored from.
- **Delete Permanently** (Shift+Delete in the tree) asks too, and deletes from disk for good. It is the way on drives without a Recycle Bin, such as network drives and most USB sticks: there Delete leaves the file and says so. On Linux the Trash is the one of your home folder, so files on another drive need it too.
- The same actions are tools for agents: `project.new_file`, `project.new_folder`, `project.rename`, `project.delete`, `project.delete_permanently`, `project.copy`, `project.paste`, `project.copy_path`, `project.copy_relative_path`, `project.find_in_folder`, `project.move`, `project.show_in_folder`, `project.open_in_terminal`, `project.context_menu`. `files.delete {"path": "old.txt"}` also uses the trash, unless it is given `"permanently": true`.

Buttons, tabs, tree rows and menu rows are highlighted while the mouse is over them.

### Completion

Functions, methods, types, fields, variables and keywords are offered while you type; the list comes from the language server of the file (rust-analyzer, gopls, clangd, or [that of another language](#other-languages)) and shows each entry with its signature or type.

- It opens by itself when a word starts and after a character the server completes on (`.`, `:` ...); **Ctrl+Space** opens it anywhere.
- Typing on narrows it: names that start with the typed letters first, then names that contain them, then names with the letters in order from their first letter (`tup` finds `ToUpper`).
- Up/Down and Page Up/Down choose, **Enter** or **Tab** takes the entry, **Escape** closes the list.
- Taking a function or method adds its parentheses and shows what it expects (parameter info, also on Ctrl+P); when it takes nothing the caret goes behind `()`. In an import or `use` line only the name is inserted.
- What a server sends as a template (`for (const ${1:item} of ${2:items})`) is filled in like a [snippet](#snippets): Tab goes from place to place.
- **Imports.** Names that are not imported yet are offered too, and taking one adds its import (`use`, `import` or `#include`) in the same step, so one Undo takes both back.
- Without a language server for a code file (not installed, still starting, or a language AIDE has none for) the words of the file are offered instead, nearest first, once two letters are typed; in other files Ctrl+Space lists them.

```
strings.ToU        list: ToUpper  func(s string) string
Enter              strings.ToUpper(|)     tip: ToUpper(s string) string
                   and at the top:        import "strings"
```

**Organize Imports** (Alt+Shift+O, or the context menu of the editor) puts the imports of the file in order:

| Language | What it does |
|---|---|
| Go | Removes unused imports, adds missing ones and sorts them |
| Rust | Removes unused imports; Reformat sorts them |
| C / C++ | Nothing: clangd does not offer it |

### Snippets

A snippet is a piece of code with places to fill in. Type its name, take it from the completion list with Tab, and go through the places with **Tab** and **Shift+Tab**; places that repeat are filled in together. **Escape**, or moving away, ends it.

```
for  Tab           for [item] in items {      Tab goes to items, then into the block
                       
                   }
```

AIDE comes with snippets for Rust, Go, C, C++, Python, JavaScript, TypeScript, Java, C#, shell, SQL, HTML, Markdown and Dockerfile. **Insert Snippet...** (Ctrl+J; Ctrl+K Ctrl+N in the VS Code preset, Ctrl+X I in Emacs) lists those for the file.

**Edit Snippets** in Find Action opens your own, `snippets.toml` in the user folder; a project can have more in `.aide/snippets.toml`. Saving either file applies it:

```toml
["rust".todo]
description = "a note for later"
body = '''
// TODO(${1:name}): $0'''

["javascript, typescript".log]     # several languages; [any.name] is for every file
body = "console.log('$TM_FILENAME', ${1:value});$0"

["rust".loop]                      # an empty body takes one of AIDE's away
body = ""
```

| Written | Means |
|---|---|
| `$1`, `$2` | Places, in the order of Tab |
| `${1:text}` | A place with a text to start from |
| `${1\|one,two\|}` | A place that starts with the first of the choices |
| `$0` | Where the caret ends |
| `$TM_FILENAME`, `$TM_FILENAME_BASE`, `$TM_DIRECTORY`, `$TM_LINE_NUMBER`, `$TM_SELECTED_TEXT`, `$CLIPBOARD` | What they say |
| A tab character | One step of indentation, as the file has it |

### Surround With

**Surround With...** (Ctrl+Alt+T, also in the menu of the right mouse button) puts an `if`, a loop, a `try` or the like around the selected lines, or around the line of the caret, and indents them. Choose from the list, then fill in the places with Tab:

```
let area = w * h;            if [condition] {
println!("{area}");    ->        let area = w * h;
                                 println!("{area}");
                             }
```

There are choices for Rust, Go, C, C++, Java, C#, JavaScript, TypeScript, Python, shell, HTML, XML and Markdown. A snippet of your own that has `$TM_SELECTED_TEXT` is in the list too:

```toml
["rust".timed]
description = "measure the time"
body = '''
let start = std::time::Instant::now();
$TM_SELECTED_TEXT
println!("{:?}", start.elapsed());$0'''
```

### Minimap

The strip beside the scroll bar shows the file in small, with the part in view marked. Click or drag there to scroll. **Toggle Minimap** in Find Action, or Preferences ▸ Editor ▸ General, hides it. It is not shown in split editors and narrow windows, where the code needs the room.

### Images

PNG, JPEG, GIF, WebP, BMP and ICO files open as an image, with their size in pixels over it. SVG files open as text.

| Key or button | Effect |
|---|---|
| **Fit**, `0` | The whole image in the tab (small ones are not enlarged) |
| **1:1**, `1` | Actual size |
| `+`, `-`, Ctrl+wheel | Larger, smaller |
| Arrows, wheel | Move over it |

An animated GIF shows its first picture. Images of more than 4 million pixels are kept smaller in memory. An image that changes on disk is read again.

### Editor tabs

**Preview tabs.** Every file clicked in the Project tree opens in its own tab. With `preview_tabs = true` (Preferences → Editor → General) a file clicked once opens in a tab with a dimmed title instead, and the next one clicked takes its place, so that looking around does not leave a row of tabs. It stays once you edit it, double-click the file or its tab, or pin it.

**Drag a tab** along the row to move it, or use Move Tab Left and Move Tab Right. **Pin or Unpin Tab**, in the menu of the tab, puts it before the others and shows a pin in place of its close button (click it to unpin). Pinned tabs stay open when several tabs are closed at once; the order and the pins are kept with the project.

When the tabs do not fit, the row moves so that the active one is in view. The middle mouse button closes a tab, Ctrl+Shift+T opens the one closed last again, and Ctrl+E lists the files used last.

Right-click a tab for its menu: Close, Close Other Tabs, Close All Tabs, Close Tabs to the Left, Close Tabs to the Right, Close Unmodified Tabs, Pin or Unpin Tab, Copy Path, Save, Compare With..., Compare With Saved, Split Right, Select in Project Tree and Show in Explorer. The commands that close several tabs never close a pinned one or one with unsaved changes; the status bar says how many were kept, e.g. `Closed 3 tabs; kept 1 tab with unsaved changes`. They are also in Find Action and available to agents as `file.close_others`, `file.close_all`, `file.close_left`, `file.close_right`, `file.close_unmodified`, `file.copy_path` and `file.show_in_folder`.

### Comparing files

![Two versions of a file side by side, with the words that differ marked](docs/screens/compare.png)

**Compare With...**, in the menu of a tab or of a file in the Project tree, asks for another file and shows the two side by side, with a tab of its own. The part of a line that differs is marked.

| Command | Compares the active file with |
|---|---|
| Compare With... | A file of the project or an open one; *Another File...* takes one from any folder |
| Compare With Saved | What is on disk, to see what you changed (Ctrl+K D in the VS Code preset) |
| Compare With Clipboard | The text you copied |

**Next** and **Previous** (`n`, `p`) go through the changes, **Changes Only** hides what is the same, **Swap** changes the sides. The arrows and the page keys scroll, a double click opens the file at that line, Escape goes back to the files. Unsaved text counts, and the page follows it. Files over 2 MB and binary files are not compared. Agents: `compare.files {"left": "a.txt", "right": "b.txt"}`, then `compare.result`.

### Local history

Before a file gets another text, AIDE keeps the one it had, with or without Git: when you save, when an agent or another program writes over an open file, when Git rolls something back, and on Replace in Files.

**Local History...**, in the menu of a tab or of a file in the Project tree, lists the versions with their age and what changed the file then. The chosen one is shown beside the file as it is now; **Restore** brings it back as an edit that Ctrl+Z undoes and that is only written when you save.

Versions are files in `local-history` in the user folder of AIDE, never held in memory. Up to 50 per file are kept for 30 days, 200 MB in all; saves within 30 seconds of the last version add none, and files over 1 MB and binary files are left out. A file that no tab shows is only covered when AIDE itself writes it.

```toml
[local_history]
enabled = true    # false keeps no versions; also per project
days = 30         # user settings only
```

```json
{ "tool": "history.list", "arguments": { "path": "src/main.rs" } }
[{ "stored": ".../local-history/main.rs-5d261ccfc06c9488/1797993748141-agent", "until_ms": 1797993748141, "reason": "agent" }]
{ "tool": "history.restore", "arguments": { "path": "src/main.rs", "stored": ".../1797993748141-agent" } }
```

### Files changed outside AIDE

![A bar under the tabs says main.rs was changed outside AIDE and offers Reload from disk and Keep my version](docs/screens/changed-on-disk.png)

When a file that is open in a tab is written by another program (another editor, a script, `git` in a terminal), the tab shows a yellow bar under the tab row:

```
main.rs was changed outside AIDE. You have unsaved changes in it.   Reload from disk   Keep my version
```

- **Reload from disk** gives the tab the text of the file. It is one edit, so Ctrl+Z brings your text back.
- **Keep my version** leaves the tab as it is and marks it unsaved; saving writes your text over the file. The same change is not asked about again.

Nothing is replaced until you answer, and the second sentence only appears when the tab has unsaved changes. The files of the open tabs are looked at every two seconds while AIDE is in use, when its window gets the focus back, and on Reload from Disk; a file written again with the same text, and AIDE's own saves, are not reported. Both answers are in Find Action (**Reload File from Disk**, **Keep My Version of the File**) and are tools, with `editor.disk_state` to ask:

```json
{ "tool": "editor.disk_state", "arguments": {} }
{ "path": "D:/work/app/src/main.rs", "changed_on_disk": true, "notice": "main.rs was changed outside AIDE." }
{ "tool": "editor.reload_from_disk", "arguments": {} }
```

The language servers hear about it too: when a generator, a formatter or `git pull` writes, adds or deletes source files that are not open, errors, completion and **go to** follow without a restart.

Two cases reload unmodified tabs without asking, because AIDE started the change itself: a Git checkout or rollback from the IDE, and an agent working in the [terminal of the Agent tab](#the-agents-own-program-in-a-terminal).

### Preferences

![The Preferences dialog: categories on the left, the General page of the editor on the right](docs/screens/preferences.png)

The gear button in the top bar (or Ctrl+Alt+S, or **Preferences...** in Find Action) opens a dialog with two columns: a tree of categories on the left, and the settings of the chosen category on the right. Choosing a parent (Editor, Tools) shows the sections of all its children. A change applies to the open editors at once and is saved to the user `settings.toml`; a project's `.aide/settings.toml` and `.editorconfig` still take precedence. The version of AIDE is in the lower right corner.

| Category | Settings | Values |
|---|---|---|
| Keymap | Keymap | default, vscode, emacs |
| Editor ▸ General | Font size; Line numbers, Word wrap, Minimap, Sticky scroll, Breadcrumbs, Indent guides, Show white space | 8 to 40; On / Off |
| Editor ▸ Code Insight | Inlay hints, Semantic highlighting, Usage counts | On / Off |
| Editor ▸ Saving | Format on save, Trim trailing spaces; End files with a newline, Save when leaving the window, Check on save | Language default / On / Off; On / Off |
| Tools ▸ Agent | Review agent edits | On / Off |
| Tools ▸ Debugger | Stop at panics and exceptions | Uncaught / All / Off |
| Tools ▸ Git | Side by side, Watch CI after a push | On / Off |
| Appearance | Theme; Code font | Dark / Light / System; Default or an installed font |
| Notifications | Notify in other programs | On / Off |
| Updates | Check for updates | On / Off |

**Theme and font.** The light theme covers everything, the terminals and the title bar included; **System** follows the light or dark setting of Windows and macOS as it changes; Linux does not tell it, so there it is dark. **Switch Theme: Dark, Light, System** is in Find Action. The code font can be any installed font whose characters are all of one width. The fonts are looked for when Preferences opens, and only the chosen one is loaded. Agents use `settings.set_theme {"name": "light"}` (or `dark`, `system`), `settings.fonts` and `settings.set_font {"family": "Consolas"}`.

![The light theme: a Go file above the Git window with its diff](docs/screens/light.png)

**Shortcuts.** The Keymap category lists every command with its shortcut. Type to filter by name or shortcut, choose a row with Up/Down and press Enter (or click the row), then press the new shortcut:

- It needs Ctrl, Alt or a function key (so that typing stays possible). Escape cancels, Backspace leaves the command without a shortcut, Delete restores the preset's.
- If another command used those keys in the same place, it loses them; the status bar says which (`Build Project: Ctrl+D (taken from Duplicate Line or Selection)`).
- Changed shortcuts are shown in the accent colour, are saved to `keymap.toml` beside the user `settings.toml`, and apply on top of whichever preset is chosen:

```toml
[shortcuts]
"run.build" = "ctrl+alt+b"
"editor.duplicate_line" = "ctrl+k ctrl+d"   # two strokes: edit the file or use the tool
"file.close" = ""                            # no shortcut
```

Agents use `settings.set_shortcut {"command": "run.build", "keys": "ctrl+alt+b"}` (without `keys`: back to the preset) and `settings.shortcuts {"filter": "build"}`.

Click a category, then a setting or its arrows to change it. With the keyboard: Up/Down move in the column that has the keyboard, Tab switches column (Right or Enter also enters the settings), Left/Right or Space change the setting, Escape closes. Everything else stays in the settings files (see Settings).

### Other languages

Rust, Go, C and C++ are built in. For everything else AIDE uses what is installed on your computer: open a file, and its language server starts if there is one; press Ctrl+Shift+F10, and the file runs.

```
app.py opened        basedpyright-langserver starts (from .venv, node_modules or the computer)
Ctrl+click on total  goes to shop.py, line 2
Ctrl+Shift+F10       > python app.py
                     Name? Ana
```

**Language servers.** Completion, go to definition, usages, rename, documentation, errors, quick fixes and Reformat then work as they do in Rust or Go. The first one of these that is found is used, those of the project itself (`node_modules/.bin`, a virtual environment) before those of the computer:

| Language | Servers |
|---|---|
| Python | `basedpyright`, `pyright`, `ty`, `pyrefly`, `pylsp`, `jedi-language-server`; they see the packages of the project's virtual environment (`.venv`, `venv`, `env`) |
| JavaScript, TypeScript | `typescript-language-server`, `vtsls` |
| HTML, CSS, JSON | `vscode-langservers-extracted` |
| Java, Kotlin, Scala, Groovy, Clojure | `jdtls`; `kotlin-lsp`, `kotlin-language-server`; `metals`; `groovy-language-server`; `clojure-lsp` |
| C#, F# | `csharp-ls`, `OmniSharp`; `fsautocomplete` |
| Ruby, PHP, Perl, Lua | `ruby-lsp`, `solargraph`; `intelephense`, `phpactor`; `perlnavigator`; `lua-language-server` |
| Swift, Zig, Dart, D, Nim, Crystal | `sourcekit-lsp`, `zls`, `dart`, `serve-d`, `nimlangserver`, `crystalline` |
| Haskell, OCaml, Elixir, Erlang, Gleam, Elm | `haskell-language-server`, `ocamllsp`, `elixir-ls`, `elp`, `erlang_ls`, `gleam`, `elm-language-server` |
| Shell, YAML, TOML, XML, Dockerfile, SQL | `bash-language-server`, `yaml-language-server`, `taplo`, `lemminx`, `docker-langserver`, `sqls` |
| Terraform, CMake, Nix, Protocol Buffers, GraphQL | `terraform-ls`, `neocmakelsp`, `cmake-language-server`, `nil`, `nixd`, `buf`, `graphql-lsp` |
| Svelte, Solidity, Fortran, Verilog, VHDL, Tcl, AWK | `svelteserver`, `nomicfoundation-solidity-language-server`, `fortls`, `verible-verilog-ls`, `svls`, `vhdl_ls`, `tclsp`, `awk-language-server` |

- **None installed?** The first time you ask for something only a server knows, AIDE lists those it can install with a package manager you have (`npm install -g pyright`), and runs the one you choose in the Terminal window. **Install a Language Server...** in Find Action shows the list again. Once installed it starts by itself.
- **Memory.** A server runs only while you work with its language: five minutes after the last of its files was closed it stops.
- **Another server**, other options, or a language AIDE does not know go into `settings.toml`, the user's or a project's. They apply when the file is saved:

```toml
[servers.python]
command = ["pylsp"]                 # an empty list: no server for Python

[servers.python.settings.pylsp]     # what the server gets when it asks for its settings
plugins = { ruff = { enabled = true } }

[servers.odin]                      # a language of your own
command = ["ols"]
extensions = ["odin"]

[servers.r]
command = ["R", "--no-echo", "-e", "languageserver::run()"]
```

**Run.** One file runs with the program for its language, or with the one its first line names (`#!/usr/bin/env node`): Python, JavaScript, TypeScript, Ruby, PHP, Perl, Lua, shell, PowerShell, batch, Java, Kotlin scripts, Groovy, Scala, Clojure, C#, F# scripts, Swift, Zig, Dart, R, Julia, Elixir, Haskell, OCaml, Nim, Crystal, D, Racket, Lisp, Scheme, Tcl and AWK. Another command is set by file extension:

```toml
[run.commands]
py = "uv run {file}"
odin = "odin run {file} -file"
```

Projects offer what their files say, each group under its language in the list of configurations, if the tool is installed:

| File | What you can run |
|---|---|
| `package.json`, `deno.json`, `composer.json` | Each script, with npm, pnpm, Yarn or Bun as the project uses it; `php artisan serve`, PHPUnit |
| `pyproject.toml`, `setup.py`, `manage.py`, `requirements.txt`, `pytest.ini` | `main.py`, `app.py` or `run.py`, the package, its installed commands, Django's server, pytest or unittest |
| `*.sln`, `*.csproj`, `*.fsproj`, `*.vbproj` | `dotnet run`, `build` and `test` |
| `pom.xml`, `build.gradle` | Build, test and run with Maven or Gradle, or the wrapper in the project; Spring Boot |
| `build.sbt`, `project.clj`, `build.zig`, `Package.swift`, `pubspec.yaml`, `mix.exs`, `rebar.config`, `gleam.toml`, `stack.yaml`, `*.cabal`, `dune-project`, `shard.yml`, `*.nimble`, `dub.json`, `Rakefile`, `meson.build` | Run, build and test with the tool of the language |

The list follows these files when they change. In the output, the places that Python, Node.js, the Java world, .NET, PHP, Perl and Ruby name in their errors are links: hold Ctrl and click `File "app.py", line 3`.

Agents use the same: `run.current_file {}`, `run.start {"config": "npm run dev", "wait": false}`, `lsp.offer_server {}`, `toolchain.install {"tool": "pylsp"}`.

### Run configurations of your own

Click the selector in the top bar: a short list drops down, grouped under titles, the configuration in use ticked:

```
Saved
  Serve                              your own configurations, all of them
Rust
✓ rust-demo                          up to four detected ones per language:
  cargo test                         two that run a program, one that tests,
  cargo build                        one that builds
  5 more Rust configurations...      lists every one of the language
Go
  go run .
Edit Configurations...
```

The configuration in use is always listed. Choosing one makes it the one Run, Debug and Build use; nothing is started. After a line, **Edit Configurations...** opens the dialog (also **Edit Run Configurations...** in Find Action). Alt+Shift+F10 opens a searchable chooser instead, where Enter runs the configuration.

The dialog has a tree on the left. Its first group, **Saved**, holds your configurations, each with what it applies to (**all projects**, **this project**, or **all projects · replaced here** when this project has its own of that name). Then comes a group per language with the kinds a new configuration can be; click a group (or its arrow) to open or close it:

| Group | Kind | The form asks for | It makes |
|---|---|---|---|
| Rust | Cargo run | package, binary, features, release build, program arguments | `cargo run ...`; with a package or binary named: `cargo build ...` first, then `target/debug/<name>`, which Debug starts too |
| Rust | Cargo test | package, tests named, features | `cargo test -p api parses` |
| Rust | Cargo command | what follows `cargo` | `cargo clippy --all-targets` (shows compiler problems) |
| Go | Go run | package, build tags, program arguments | `go run ./cmd/server --port 8080` |
| Go | Go test | packages, tests matching, verbose, build tags | `go test -v -run TestParse ./...` |
| Go | Go build | packages, output, build tags | `go build -o bin/api ./cmd/api` |
| C / C++ | CMake target | build folder, target, program to run, arguments | `cmake --build build --target app`, then the program if one is named |
| C / C++ | Make target | target, make options, program to run, arguments | `make -j8 all`, then the program if one is named |
| Other | Command | command, kind, build first, program to debug | whatever you type |

- It opens on the configuration in use when that is a saved one. The groups of the languages found in the project (a `Cargo.toml`, `go.mod`, `CMakeLists.txt` or `Makefile` anywhere in it) come first, open and marked "in this project"; those of the other languages follow, closed. **Other** is always open.
- Every field has a line of help under it, and an empty text field says in grey what empty means (Working folder: "the project folder"; Packages of Go test: "./... (every package)"; Name: "the command it runs").
- A new form starts filled in with what the project has, so that it can be saved as it is: the first Cargo package, the first Go main package together with the folder of its module, the CMake build folder that exists, `check` for a Cargo command.
- Every form also has **Name**, **Working folder** (relative to the project), **Environment** (`RUST_LOG=debug; PORT=8080`).
- **Applies to**, at the top right of the form, says where the configuration is kept: **all projects** (the default; `run.toml` in AIDE's user folder, shown in every project) or **this project** (`.aide/run.toml`). A project's configuration is used instead of one of the same name kept for all projects, so a project can override it. Changing the choice on a saved configuration moves it. Folders of a configuration for all projects are relative to the project that is open.
- Fields marked ▾ list what the project has. Click the field or press Down, type to narrow the list, Enter or a click takes the entry; anything else can still be typed.

| Field | Lists |
|---|---|
| Package (Cargo) | the packages of every `Cargo.toml`, with their folder |
| Binary | packages that have a `src/main.rs`, and `[[bin]]` names |
| Features | the `[features]` of the manifests |
| Cargo arguments | the usual ones: `check`, `build --release`, `clippy --all-targets`, `fmt`, `doc --open`, ... |
| Package (Go run, Go build) | folders with a `main.go`, named from their module: `./cmd/server` |
| Packages (Go test) | `./...` of every module and the folders that have tests |
| Target (CMake) | `add_executable` / `add_library` names |
| Build folder (CMake) | `build`, `cmake-build-debug`, `cmake-build-release`, `out` where they exist |
| Target (Make) | the targets of the Makefiles |
| Working folder | the folders that hold a project of the form's language |

  Taking a package or target also fills in the working folder it must run in (a Cargo workspace's root, the Go module, the folder of the Makefile).
- The line under the form shows the command as you fill it in (`Runs: cargo build -p api  →  target/debug/api --port 8080`), or what is wrong in red. **Save** adds the configuration and selects it, **Save and Run** also starts it, **Delete** removes a saved one, **Edit run.toml** opens the file of the chosen "Applies to".
- Keyboard: Up/Down or Tab move between the fields, Alt+Up/Down between the kinds, Left/Right or Space change a choice or switch, Ctrl+V pastes, Enter saves, Escape closes (first the list of a field, when it is open).

A project's configurations live in its `.aide/run.toml` (those for all projects in `run.toml` of the user folder, in the same format):

```toml
[[configuration]]
name = "Serve"                      # shown in the chooser
command = "cargo run -- --port 8080" # program and arguments; quote arguments with spaces
kind = "run"                        # run (default), build or test
cwd = "services/api"                # relative to the project (default: the project folder)
env = { RUST_LOG = "debug" }        # extra environment variables
build = "cargo build"               # runs first; the command starts only if it succeeds
program = "target/debug/api"        # the executable Debug starts, with the command's arguments
```

- **Add Run Configuration...** (Find Action, or the last row of the chooser) asks for a command line, saves it under that name and selects it.
- **Open Run Configurations File** opens the file, creating it with the explanation above; saving it reloads the chooser. A mistake in the file is reported in the status bar and the detected configurations stay.
- A program given as a relative path (`./api`, `target/debug/app`) is started from the configuration's working folder.
- Only `name` and `command` are required. Debug needs `program`; `kind = "build"` configurations show their compiler problems, `test` ones their results, like the detected ones.
- Agents use `run.add_configuration {"name": "Lint", "command": "cargo clippy", "kind": "build"}`, then `run.start {"config": "Lint"}`; `run.update_configuration {"name": "Lint", "configuration": {...}}` and `run.remove_configuration {"name": "Lint"}` change saved ones (add `"scope": "all"` for those kept for all projects, which `run.add_shared_configuration` adds). To drive the dialog itself: `run.edit_configurations {}` (or `{"name": "Lint"}`), `form.state`, `form.choose {"label": "Go test"}`, `form.set {"field": "package", "value": "./internal/..."}`, `form.press {"label": "Save"}`.

### Programs that ask for input

A program started with Run or Debug gets a real terminal, drawn in the Run window or in the **Console** of the Debug window:

```
> ./app
Hello
Number: 21█
Twice: 42
Process finished
```

- **Typing.** Click the window and type where the program waits. Backspace, the arrow keys, Ctrl+V and **Paste** in its menu work as in a terminal. The cursor is a frame while the keyboard is somewhere else.
- **Ctrl+C** ends the program (with rows selected it copies them), Ctrl+Z then Enter on Windows or Ctrl+D elsewhere ends the input. The function keys, Escape and the other shortcuts stay with AIDE, so you can step and type in turns.
- **Colours** are shown, a line that is rewritten (a progress bar) stays one line, and a program that takes the whole screen (a menu, `vim`) is drawn over the window and gets every key.
- **The output stays output.** Rows are still links to files, can be selected and copied, and go to **Ask Agent**. Builds and tests are read line by line as before.
- **Programs that write a great deal** are slowed down by a terminal, most of all on Windows, where the system's console takes some 7 seconds for 300,000 unbuffered lines. Plain pipes are faster, but then nothing can be typed. This is about Run; the debugger always uses the terminal when it can:

```toml
[run]
terminal = false
```

Debugging with lldb works the same way on Windows, where AIDE starts the program and lldb attaches before its first line runs; on Linux and macOS lldb starts it in AIDE's terminal, or without one if it cannot. Delve shares its terminal with the Go program. gdb gives its programs no terminal here. Agents answer with `run.send_input {"text": "21\n"}` and `debug.send_input {"text": "21\n"}`.

### Mouse feedback, tooltips and moving dialogs

- A control lightens under the mouse and darkens while the button is held on it.
- Resting the mouse on a control for half a second shows a tooltip: toolbar buttons show the command's name, shortcut and description (e.g. `Close Tab (Ctrl+F4)` and what it does), tabs and tree rows their full path, tool window buttons, search options (`Match case (Alt+C)`) and Preferences rows what they are for. A click or a key press hides it.
- The Preferences, Run Configurations and Open dialogs and every popup (Search Everywhere, Find in Files, Go to Line, ...) open in a window of their own with the system's title bar: move it anywhere, also outside the AIDE window or onto another screen. It belongs to the AIDE window (no taskbar button, stays above it), Escape or its close button closes it, and a click in the main window closes it too. Without a window on screen (`--headless`, `--screenshot`) and in `ui.screenshot`, they are drawn inside the IDE window, where the UI tools click and drag them (`ui.drag` on the title row moves them).
- The right end of the status bar shows the memory AIDE uses right now (e.g. `184 MB`), refreshed every two seconds. It is the working set on Windows and the resident set on Linux and macOS.

### Several projects

![The Open dialog: open a project, open a file, or type a path](docs/screens/open.png)

Every project has its own AIDE window, and every window is its own process:

- **Recent projects**: started without a folder (`aide`), the window offers **Open Project…**, **Open File…** and the projects opened lately; a click opens one in this window. While a project is open and no file is, the same list sits under the shortcut hints, and a click opens the project in a new window. The Open dialog and **Open Recent Project...** (Ctrl+Alt+Shift+O) list them too.

![AIDE started without a folder: Open Project, Open File and the recent projects](docs/screens/welcome.png)

- The **folder button beside the project name** in the top bar (or **Open...** in Find Action) opens the Open dialog: **Open Project…** and **Open File…** show the system's dialogs, **Path** takes a typed or pasted path (a folder opens as a project, a file in a tab; a relative path starts at the project folder; Enter opens it), and **Recent projects** lists the latest eight to click. Agents open it with `project.open_menu` and drive it with the `form.*` tools.

- **Open Project...** (Ctrl+Alt+O, or Find Action) shows the operating system's own folder dialog: Explorer's on Windows, Finder's on macOS, and the desktop's on Linux (through `zenity` or `kdialog`; without either, the popup below opens instead).
- **Open Recent Project...** (Ctrl+Alt+Shift+O) lists recent projects in a popup; type a path to list the folders that match it (`D:/work/a` offers `D:/work/api`, `D:/work/app`). Tab continues inside the selected folder, Enter opens it.
- A window that has no project yet opens the folder itself; otherwise a new window starts for it. Running `aide <folder>` again does the same from a shell.
- **Pinning on macOS**: AIDE is installed as an application, `AIDE.app`. Start it from `~/Applications`, Spotlight or with `aide`, then choose **Options › Keep in Dock** on its icon: the icon stays whichever window you close. (A release before 0.4.2 installed a bare program, whose icon left the Dock with its window: run the install command again.) Started from the Dock, AIDE takes the `PATH` your shell sets up, so `cargo`, `go` and the language servers are found. The Dock menu also has **New Window**.
- **Projects on the taskbar and the Dock**: right-click the AIDE button of the Windows taskbar (also when it is pinned and nothing runs) or the AIDE icon in the macOS Dock. **Open projects** lists the project of every running window; a click brings that window to the front. **Recent projects** lists up to ten others; a click opens one. Each entry shows the folder name and, as a tooltip, its path. Linux desktops have no such list.
- **A click on the icon in the macOS Dock** shows the project you worked with last, not the one that was opened first. A window counts as worked with once you press a key, click or scroll in it, or have it in front for two seconds. On Windows a click on the button shows the previews of all open projects to pick from.
- A project is open in one window only: starting `aide <folder>` for a project that already has a window brings that window to the front instead (`aide D:/work/api` twice gives one window). The running windows are kept in `instances.json` of the user folder; headless instances are not listed and never handed over to.
- The window title is `<folder> – AIDE`. On Windows all AIDE windows share one taskbar button (one application id), so the taskbar lists every open project to pick from; Linux desktops group them by program. On macOS each window is a separate process and gets its own Dock icon — AIDE does not yet run as one multi-window application there.
- **Open File...** (Ctrl+O) shows the system's file dialog and opens the chosen file, from any folder, in a tab of the current window; the project stays as it is. Files outside the project can also be given on the command line (see Command line).
- Agents use `project.open {"path": "D:/work/api"}`, `project.recent` and `editor.open` with an absolute path; `project.open_dialog` and `file.open_dialog` show the system dialogs to the person at the screen. Recent projects are kept in `recent.json` in the user folder.

**Many projects open at once.** What a project costs while it sits in the background is mostly its language server (gigabytes for a large project), not AIDE (tens of megabytes), so an instance nobody uses gives its servers back:

- After 30 minutes without a key press, click, wheel turn or tool call, the instance stops its language servers; the status bar says so. A program that runs, a debug session or a working agent count as use. Problems already listed stay.
- The next key press, click or tool call starts the servers again for the open files. `lsp.status` reports `"paused": true` meanwhile.
- The time is a setting, per user or per project; `0` keeps the servers running:

```toml
[language_servers]
idle_minutes = 10
```

Measured with the Rust compiler and Go's standard library open at the same time, 40 tabs each (Windows 11, no window):

| | AIDE itself | Its language server |
| --- | --- | --- |
| Rust compiler, in use | 40 MB | rust-analyzer 3.6 GB |
| Rust compiler, servers paused, tabs out of sight | 33 MB | none |
| Go standard library, in use | 23 MB | gopls 2-3 GB |
| Go standard library, tabs out of sight | 18 MB | gopls 2-3 GB until paused |

Unused, each instance takes no processor time.

Six projects open at once, each in its own instance, 40 tabs each, all six opening files and searching at the same time (Windows 11, 24 cores, no window):

| Project | Files | AIDE idle | AIDE with 40 tabs | Opening a file | Longest step of the UI thread |
| --- | --- | --- | --- | --- | --- |
| Linux kernel (C) | 103,726 | 34 MB | 66 MB | 14 ms | 6.4 ms |
| Rust compiler | 70,487 | 30 MB | 45 MB | 14 ms | 0.8 ms |
| Kubernetes (Go) | 38,308 | 26 MB | 45 MB | 12 ms | 0.7 ms |
| Moby (Go) | 16,370 | 25 MB | 38 MB | 13 ms | 0.3 ms |
| Go standard library | 12,256 | 19 MB | 33 MB | 14 ms | 0.4 ms |
| PostgreSQL (C) | 8,490 | 20 MB | 49 MB | 14 ms | 3.2 ms |

A search of every file for a word that is nowhere takes 0.2 s (PostgreSQL) to 1.9 s (Linux kernel) once the system has the files in its cache, and several times that the first time or while the other instances search too. What keeps the window responsive there:

- The list of files a search covers is drawn up by the search's own thread; starting one in the Linux kernel held the window for 135 ms before and takes under 3 ms now.
- Usage counts are asked for the functions in view (and 30 lines around), not for the whole file: a file of thousands of lines costs its server what is looked at, and the rest is counted as it is scrolled to.
- The paths of the project take exactly the memory they need (13 MB for the Linux kernel; twice that before).

### Starting

A small window with the name of AIDE and what is being loaded shows at once, while the program opens the graphics driver and reads the project; the IDE's own window takes its place when its first picture is ready. This holds for a project opened from the taskbar or in a new window too. On a desktop PC with Windows 11 the small window shows after about 0.06 s and the IDE after 0.3 to 0.5 s (longer the first time after the computer starts).

### Trusting a folder

A project can bring programs along that run without being asked for. To complete names, rust-analyzer runs the build scripts of a Rust project; Git runs what the configuration of a repository names; `.aide/plugins` holds code. So AIDE asks the first time a folder is opened:

```
Do You Trust This Folder?
D:/downloads/some-project
[ ] Trust its parent folder     Also everything else in D:/downloads, now and later
                                                          [Not Now] [Trust Folder]
```

- **Not Now** starts nothing from the folder: no language server, Git, build, linter on save, terminal, agent or plugin of the project. Reading, searching and editing work as always, with colours and syntax errors, which AIDE finds itself. A yellow bar over the editor says so, and its **Trust Folder...** button asks again.
- Running something (Run, Debug, a terminal, an agent, a Git command) in such a folder asks as well; after **Trust Folder** it goes on with what you wanted.
- **Stop Trusting This Folder** in Find Action takes it back: the language servers end and nothing more is started.
- A file opened without a folder asks for the folder it is in, when a language server would be started for it.
- Projects you opened before AIDE asked this are trusted, and so are folders without files and the worktrees AIDE makes for agents of a trusted project. The list is `trusted.json` in the user folder (see Settings).
- Agents cannot trust a folder for you, also not by pressing the button through the UI tools, unless AIDE was started with `--mcp-level system` (tool `project.trust {"path": "D:/work/api"}`). `workspace.info` tells them whether the folder is trusted.
- Without a window there is nobody to ask: start with `aide <folder> --headless --trust`, which trusts for that run only.

### Large projects and large files

- The Project tree keeps each folder's children sorted in the file index and reuses its rows between frames, so expanding a folder costs the size of that folder, not of the project. Creating, renaming, deleting or pasting reads only what changed from disk.
- A file is read into a rope without intermediate copies; a 150 MB log opens in about 0.2 s and uses about 1.2 times its size in memory.
- Only the lines in view are laid out, and of a very long line (over 10,000 characters, such as minified JSON) only the columns in view; such lines are drawn without colours.
- Files over 4 MB are not parsed for syntax highlighting (a syntax tree costs about 30 times the file's size in memory, freed when the tab closes). Files over 2 MB keep completion, navigation and diagnostics but skip the language-server features that process the whole file after every edit: inlay hints, semantic highlighting and usage counts.
- Files over 128 KB are parsed on a background thread: the file shows at once and is coloured when the parse arrives, and while you type the existing colours move with the text and the tree is brought up to date 120 ms after the last key. Agents' tools always see an exact tree.
- A tab that has been out of sight for a minute gives up its syntax tree and gets it back when it is shown (or when an agent's tool reads the file); the text, carets and undo history stay.
- Find in Files reads and matches on up to 32 threads (twice the cores), in batches that grow, so a search with few wanted results ends early; results keep the order of the files. Files over 2 MB and binary files are skipped. A search stops when a newer one starts. The first search after opening a large project reads every file from disk and can take a minute where a virus scanner checks each file; `search.find_in_files` gives up after 60 s with `"timed_out": true` and no matches.

Measured on a checkout of the Rust compiler (65,500 files) on a desktop PC with Windows 11:

| Action | Time |
| --- | --- |
| Open the folder until the first frame is on screen | 0.7 s, 160 MB (the folder scan itself: 0.2 s on 6 threads) |
| Go to File, per query | 10-30 ms |
| Find in Files, whole project, no match | 0.6-0.8 s |
| Find in Files, first 50 matches of a common text | 60 ms |
| Open a 3 MB Rust file (60,000 lines) | 15 ms; coloured about 0.3 s later; +100 MB while open |
| Type a character in that file | under 0.1 ms |
| Open a 150 KB source file | 15 ms, about +4 MB |
| Type a character in a 140 KB Rust file, rust-analyzer running | edit 0.35 ms, frame built in 0.75 ms; on screen at the next display refresh (16.4 ms mean, 18.8 ms at the 99th percentile at 60 Hz) |
| Scroll or move the mouse | frame built in 0.8 ms |
| Work between frames (workers, language servers) | 0.02 ms typical, 0.16 ms at the 99th percentile |

What keeps typing even, whatever the file size: the run markers are looked up only for the lines in view, with queries compiled once; the language server is asked for semantic colours 250 ms after the last key and for usage counts once it has been quiet for 1.5 s (the colours and counts already shown move with the text meanwhile). One case is slower: text that does not parse, typed at the very top of a file, makes the syntax tree recover over the whole file (about 0.1 ms per key for every KB of the file, up to the 128 KB where parsing moves to the background).

A key shows as soon as its frame is drawn, not at the display's next refresh: frames are handed over without waiting for it (present mode `Mailbox`, else `Immediate`, else `Fifo`), at most one every 7 ms, and a change that falls inside those 7 ms is drawn when they end. In a window on the samples that is 1.3 ms on average from key to frame. AIDE draws on the adapter the system lists first, as a rule the one the display hangs on; on a machine with two adapters `WGPU_POWER_PREF=low` (or `high`) chooses the integrated (or the discrete) one. An idle integrated adapter that does not drive the display took 45 ms to draw the first key after a pause.

Without a window (`--headless`) AIDE takes 17 MB on the sample projects; the GPU is only started when an agent asks for a screenshot. With a window it takes 100 to 170 MB there depending on the adapter, most of it the graphics driver. On Windows AIDE uses Vulkan when there is a driver (it starts faster and takes about 45 MB less than Direct3D 12) and falls back to the others; `WGPU_BACKEND=dx12` (or `vulkan`, `gl`) in the environment chooses one.

The language servers are separate programs with their own memory: rust-analyzer takes several gigabytes on that checkout.

Build and run need no setup: open a folder and press Shift+F10. For a CMake project AIDE configures into `build/aide` (see "Building C and C++" for other build types); Go programs are built into `.aide/bin`.

Debugging: click a line number to set a breakpoint (a red disc the size of the green run marker, hollow until the debugger has placed it; the line is tinted), press Shift+F9. Go is debugged with Delve only, found on `PATH` or in Go's own `bin` folder (`GOPATH/bin`). When debugging needs something that is not installed, AIDE offers to install it (see below) instead of trying another debugger. A debug adapter that exits before answering (for example LLVM's `lldb-dap` on Windows without the Python runtime it was built against) is reported as such, with the adapter's name, rather than as an ended session. In a folder without a project file, Run and Debug build the file in the editor on its own (C with `clang`, else `gcc` or `cc`). On Windows, gdb needs a program built by MinGW gcc; programs built by clang or MSVC are debugged with lldb-dap. The Debug tool window is described below. Breakpoints move with their line when you edit above them and are remembered per project in `.aide/breakpoints.json`. Go programs are debugged with Delve when `dlv` is installed (it builds the package itself, without optimizations), otherwise with lldb-dap or gdb.

### The Debug tool window

```
 Threads & Variables | Console   ↻ ■ │ ▶ ‖ │ ↷ ↓ ↑ ⇥ │ ☰ ⊘ ✕        Paused in mean: breakpoint
 Thread 1 ▾              │ Evaluate expression (Enter) or add a watch (Ctrl+Enter)
 mean    stats.c:11      │   total / count = {double} 3.1875
 main    main.c:9        │ ▾ values = {const double *} 0x000000229a0ff838
 invoke_main  exe_c...   │     *values = {const double} 3.5
                         │   count = {unsigned long long} 4
                         │   total = {double} 12.75
```

- **Toolbar**, left to right: Rerun, Stop, Resume, Pause, Step Over, Step Into, Step Out, Run to Cursor, View Breakpoints, Mute Breakpoints, Remove All Breakpoints. Buttons that do not apply (stepping while the program runs) are dimmed; each has a tooltip with its shortcut.
- **Frames** on the left, under the thread chooser (click it to see another thread's frames). Click a frame to see its line and variables; frames without source are dimmed. Drag the line between the columns to resize them.
- **Variables** on the right as a tree: click the arrow, double-click or press Right to open a structure, Left to close it or go to its parent. A value that changed since the previous stop is drawn in the accent colour, and structures you opened stay open from stop to stop.
- **Watches** stand above the variables. Type an expression in the field: Enter evaluates it, Ctrl+Enter keeps it as a watch that is evaluated again at every stop. Delete removes the selected watch. A watch that cannot be evaluated shows the debugger's reason in red.
- **Right-click** a variable: Set Value... (changes it in the paused program), Copy Value, Copy Name, Add to Watches, Evaluate Expression. Right-click a frame: Copy Stack.
- **In the editor**, while paused: the values of the variables a line mentions are shown after it, resting the mouse on a name shows its value and type, and **Run to Cursor** resumes until the caret's line.
- **Breakpoints**: click a line number to set or remove one; right-click it to give it a condition (the disc turns orange). **View Breakpoints** lists them all, Enter goes to one. **Mute Breakpoints** keeps them but stops the program at none (the discs turn grey).
- **Hit counts**: *Stop after a Number of Hits...* in the menu of a line number skips the first passes. With `100` the program stops at the hundredth.
- **Break When It Changes**, in the menu of a variable, stops the program where that value is written, and shows which line did it. Asking again for the same variable ends it; these stops last for the session. It needs a debugger that can do it: lldb can, Delve through DAP cannot.
- **Memory** view: bytes and characters at an address or at a variable (**Show in Memory** in its menu). Type an address or an expression above it; the wheel goes on in both directions. Delve needs an address there.
- **Disassembly** view: the machine code around the current instruction with its source lines, and the registers, those that changed marked. While it is shown, Step Over and Step Into go one instruction further.
- **Panics and exceptions** stop the program where they happen, at the line of your code, with the message in the status of the window. Preferences ▸ Tools ▸ Debugger chooses which: **uncaught** (every Rust panic, Go panics nothing recovers from), **all** (also recovered Go panics and C++ exceptions that are caught), or **off**. lldb cannot tell whether a C++ exception will be caught, so only **all** stops at those.
- **Attach to Process...** in Find Action lists the running programs; type a part of the name or the id, and Enter debugs it. Set breakpoints or Pause as usual. Stop lets go of the program, which runs on. Programs of other users, and on Linux and macOS often your own too, need rights the system may not give.
- **Step Into** a function that is reached through code without source (a linker's jump table) goes on into the function itself.
- **Console** view: the program's output and the debugger's messages, and where you type to the program (see [Programs that ask for input](#programs-that-ask-for-input)). It is shown when debugging starts; the variables take its place at the first stop.

| Action | Default | VS Code preset |
|---|---|---|
| Debug / Rerun | Shift+F9 / Ctrl+F5 | F5 / Ctrl+Shift+F5 |
| Resume | F9 | Ctrl+Alt+F5 |
| Step Over / Into / Out | F8 / F7 / Shift+F8 | F10 / F11 / Shift+F11 |
| Run to Cursor | Alt+F9 | Ctrl+F10 |
| Evaluate Expression | Alt+F8 | — |
| Toggle Breakpoint / View Breakpoints | Ctrl+F8 / Ctrl+Shift+F8 | — |

All of them can be changed in Preferences > Keymap.

**When debugging needs a tool.** If the debugger for the language is missing or cannot start, a popup says what is wrong and offers the fix; Enter runs the installer in the Run tool window, where you see its output, and debugging starts by itself when it succeeds. "Not now" or Escape closes the popup; the Debug Console keeps the explanation and the command.

| Situation | Offer |
| --- | --- |
| Go, no Delve | `go install github.com/go-delve/delve/cmd/dlv@latest` |
| Delve is too new for the installed Go (it refuses to start) | the last Delve release for that Go, e.g. `go install github.com/go-delve/delve/cmd/dlv@v1.27.0` for Go 1.25 |
| Rust or C, no `lldb-dap` and no `gdb` | LLVM, with `winget` on Windows or `brew` on macOS |
| `lldb-dap` exits at once on Windows because `python310.dll` is missing | Python 3.10 with `winget`; AIDE then adds its folder to the debugger's `PATH` only, your own Python stays as it is |

Without a package manager AIDE can use (for example on Linux), the Console names what to install. Agents use `debug.offer` (what is offered and the exact command), `debug.accept_offer` and `debug.decline_offer`:

```
debug.launch {"configuration": "go run ."}
debug.offer {}          -> {"problem": "Debugging Go needs Delve (dlv), which is not installed",
                            "action": "Install Delve", "command": "go install github.com/go-delve/delve/cmd/dlv@latest", ...}
debug.accept_offer {}   -> installs, then debugs "go run ."
```

Split editors: Split Right shows the active file in a second pane with its own carets and scroll position; edits appear in both. Click a pane or press F6 to move between them; any tab can be shown in the focused pane.

## Agents: the MCP server

A running AIDE serves the Model Context Protocol on `127.0.0.1` (streamable HTTP, bearer token, loopback origins only). The endpoint is written to `%APPDATA%/aide/mcp.json` (`~/.local/share/aide/mcp.json` elsewhere); `aide mcp` bridges it to stdio, so an agent is configured with:

```json
{ "mcpServers": { "aide": { "command": "aide", "args": ["mcp"] } } }
```

To keep the agent's context small, the server exposes five meta-tools instead of every tool:

| Meta-tool | Purpose |
|---|---|
| `list_toolsets` | Names, descriptions and sizes of the toolsets |
| `describe_toolsets` | The tools of chosen toolsets, one line each |
| `describe_tools` | Full JSON schemas of chosen tools |
| `search_tools` | Find tools by keyword |
| `call_tool` | Call a tool: `{ "tool": "text.get_range", "arguments": { ... } }` |

Toolsets: `workspace`, `files`, `editor`, `text`, `search`, `nav`, `lsp`, `refactor`, `format`, `diagnostics`, `build`, `run`, `test`, `debug`, `coverage`, `vcs`, `terminal`, `plugins`, `agent`, `settings`, `toolchain`, `commands`, `window`, `panel`, `project`, `file`, `history`, `compare`, `merge`, `markdown`, `sql`, `form`, `help`, `view`, `ui`.

Each tool has a level — `read`, `edit`, `execute` or `system` — and `--mcp-level` caps what agents may call. `files.write`, `files.create`, `files.delete` and `files.rename` only act inside the open folder. `vcs.fetch`, `vcs.pull` and `vcs.push` are `system` level, so agents cannot reach a remote unless you raise the cap. Positions are 1-based lines and columns; relative paths resolve against the open folder. A misspelt argument name is an error that lists the names the tool takes, so a call never runs with a default the caller did not mean.

A typical agent loop:

```json
{ "tool": "text.apply_edits", "arguments": { "path": "src/main.rs", "edits": [{ "range": { "start": { "line": 16, "column": 17 }, "end": { "line": 16, "column": 31 } }, "text": "sum_of_cubes" }] } }
{ "tool": "diagnostics.wait", "arguments": { "path": "src/main.rs" } }
{ "tool": "build.build", "arguments": {} }
{ "tool": "test.run", "arguments": { "name": "sums_small_ranges", "path": "src/main.rs" } }
```

Fixing a compiler error with the language server's quick fix:

```json
{ "tool": "refactor.code_actions", "arguments": { "path": "c-demo/main.c", "line": 12, "column": 5 } }
{ "tool": "refactor.apply_code_action", "arguments": { "index": 0 } }
```

The first call returns rows such as `{ "index": 0, "title": "insert ';'", "kind": "quickfix", "edits": 1 }`. Related tools: `lsp.signature_help` (signature and active parameter of the call at a position), `lsp.inlay_hints` (the hints of a file), `nav.workspace_symbols` (`{ "query": "mean" }` finds symbols across the project) and `lsp.restart`.

Debugging from an agent:

```json
{ "tool": "debug.set_breakpoint", "arguments": { "path": "c-demo/stats.c", "line": 11, "condition": "i == 2" } }
{ "tool": "debug.launch", "arguments": { "configuration": "c_demo" } }
{ "tool": "debug.evaluate", "arguments": { "expression": "total / count" } }
{ "tool": "debug.resume", "arguments": { "action": "step_over" } }
```

`debug.launch` and `debug.resume` wait for the next stop and return the state: stop reason, source location, threads, frames, loaded variables, watches and recent console output.

What the Debug tool window does is available as tools too:

```json
{ "tool": "debug.tree", "arguments": {} }
{ "tool": "debug.toggle_row", "arguments": { "index": 3 } }
{ "tool": "debug.set_value", "arguments": { "index": 1, "value": "25" } }
{ "tool": "debug.run_to_cursor", "arguments": { "path": "rust-demo/src/main.rs", "line": 17 } }
{ "tool": "debug.mute_breakpoints", "arguments": { "muted": true } }
{ "tool": "debug.threads", "arguments": {} }
{ "tool": "debug.select_thread", "arguments": { "id": 39744 } }
{ "tool": "debug.view", "arguments": { "view": "console" } }
```

Attaching, and stopping at panics:

```json
{ "tool": "debug.processes", "arguments": {} }
{ "tool": "debug.attach", "arguments": { "pid": 39744 } }
{ "tool": "debug.exceptions", "arguments": { "stop_at": "all" } }
```

`debug.tree` returns the lines as shown, e.g. `{ "index": 1, "depth": 0, "kind": "variable", "name": "limit", "value": "10", "type": "unsigned long long", "expandable": false, "changed": false }`; a watch that failed carries `error`. `debug.rerun` starts the session over.

Agents can also see and drive the UI itself: `ui.screenshot` returns a PNG of the window, `ui.widget_tree` its semantic tree, and `ui.click`, `ui.drag`, `ui.move_mouse`, `ui.type_keys`, `ui.type_text` act like a person. With `--headless` the same works without a window.

## Developer mode

For working on AIDE itself, not for its users: `aide <folder> --dev` turns on timers around the hot paths and adds the `dev` toolset to the MCP server. Without `--dev` nothing is measured and the tools do not exist.

| Tool | What it gives |
| --- | --- |
| `dev.timings {prefix?}` | Every timer with count, mean, median, 95th and 99th percentile, maximum and last value in microseconds |
| `dev.reset_timings` | Starts the timers afresh |
| `dev.memory` | Memory of the process, the start-up stages with time and memory at each, open documents, size of the file index, size of the last frame's scene |
| `dev.focus {in_front}` | Plays another program coming to the front, or the return of the user: tries the notifications without a window |
| `dev.bench {action, count?}` | Feeds `type`, `scroll`, `caret_down` or `mouse_move` events through the real input path, one per frame, and returns the timers of that run |

The timers: `input.key`, `input.mouse_move`, `input.scroll`, `input.click` (handling one event), `edit`, `frame.build` and its steps `paint.layout`, `paint.run_markers`, `paint.shell`, `paint.tree`, `paint.editor`, `paint.panel`, `paint.floating`, `frame.render` (GPU and presenting) and its steps `frame.acquire` (waiting for the surface), `frame.quads`, `frame.text` (shaping text, uploading glyphs), `frame.submit` (handing the draw calls to the GPU), `frame.trim`, `frame.present`, `latency.input_to_frame` (from an input event that changes the screen to its frame on screen), `tick` and its steps `tick.lsp_events`, `tick.lsp_sync`, `tick.syntax`, ..., `lsp.decode` and `lsp.event.<kind>` per kind of language-server answer, `parse.background`, `search.project`, and `tool.<name>` for every tool an agent calls.

```
aide big-project --dev --mcp-port 47110
dev.bench {"action": "type", "count": 300}
  -> [{"name": "latency.input_to_frame", "count": 299, "mean_us": 1297, "p95_us": 1492, "p99_us": 8414, "max_us": 8414},
      {"name": "frame.build", "count": 300, "mean_us": 748, ...}, {"name": "edit", "mean_us": 364, ...}, ...]
dev.timings {"prefix": "paint."}
dev.memory {}
  -> {"process_mb": 160, "startup": [{"stage": "project_opened", "at_ms": 182, "memory_mb": 28},
      {"stage": "first_frame", "at_ms": 690, "memory_mb": 160}], "indexed_files": 70487, ...}
```

Run a benchmark in a real window to include the GPU and the display's refresh; with `--headless` it measures building the frames only.

## Profiler

![A flame graph: functions of the project in orange, those of libraries in blue, each as wide as the time it took](docs/screens/profile.png)

**Profile** (the flame in the top bar, or Find Action) runs the selected configuration and measures which functions use the processor. When the program ends, or you press Stop, a page opens over the editor:

- **Flame Graph.** Every function is as wide as the time it took together with what it calls, and stands under its caller. Click one to make it as wide as the page, Backspace or **Zoom Out** goes back, a double click or F4 opens its code. The mouse on a function shows its times, its share and its file. The arrow keys walk through callers and calls, Enter zooms.
- **Functions** (Tab) lists them by the time spent in the function itself, beside the time with its calls.
- Orange functions are in your project, blue ones are not. **Run Again** measures once more.
- **Profile Current File** in Find Action takes the program around the caret, or a single `.c`, `.rs` or `.go` file.

| Program | How it is built | What measures it |
|---|---|---|
| Go | as `go build` does, with a starter added in memory; your files stay as they are | Go's own profiler, read with `go tool pprof` |
| Rust | with optimizations and line numbers, into `target/profiling` | Windows: AIDE itself. Linux: `perf`, which must be installed. macOS: `sample`, part of the system |
| C, one file | with `-O2 -g` | the same |
| CMake, Make, your own | as the configuration says; build with debug information to see names | the same |

Only time on the processor counts, not waiting. A Go program that leaves through `os.Exit` or is stopped loses its last second or so, up to five in a long run. Profiles of Go, `perf` and `sample` are written to `.aide/profile`, which Git ignores. Tests cannot be profiled.

```json
{ "tool": "profile.run", "arguments": { "configuration": "cpu", "stop_after_ms": 10000 } }
{ "configuration": "cpu", "total_ms": 937.5, "functions": [
  { "name": "cpu::collatz", "file": ".../src/main.rs", "line": 7, "own_ms": 517.5, "total_ms": 517.5 } ] }
```

`profile.report {"limit": 10}` returns the functions again, `profile.zoom {"function": "cpu::words"}` moves the flame graph.

## Problems and coverage

The Problems window (Alt+6) groups problems by file, in line order, and merges a compiler error with the same error from the language server. Two filters are in Find Action: **Problems: Show Errors Only** and **Problems: Show Current File Only** (tools `diagnostics.toggle_errors_only`, `diagnostics.toggle_current_file`).

### Check on save

When a file is saved, its linter runs in the background and what it finds is listed with the other problems and underlined in the text. AIDE uses the linters that are installed and installs none:

| Files | Linter |
|---|---|
| Rust | Clippy, through rust-analyzer |
| Go | `go vet` on the package |
| Python | `ruff` |
| JavaScript, TypeScript | `eslint`, the one of the project first |
| Shell | `shellcheck` |
| Ruby, Lua, YAML | `rubocop`, `luacheck`, `yamllint` |

Any other linter that prints `file:line:column: message` can be set for a file extension in the user `settings.toml`; an empty command turns the check off for that extension:

```toml
[check]
on_save = true

[check.commands]
py = "mypy {file}"
sh = ""
```

These settings are read from the user file only, so that a project cannot make AIDE run a program. **Check File with Its Linter** runs it at once, **Toggle Check on Save** turns it on or off (also in Preferences ▸ Editor ▸ Saving). Agents: `diagnostics.check_file`, `diagnostics.toggle_check_on_save`.

### Going through the problems

**Go to Next Problem** (F2) and **Go to Previous Problem** (Shift+F2) move the caret from one error or warning to the next, through all files that have some, and show the message in the status bar, for example `use of undeclared identifier 'x' (2 of 5)`. The filters count here, too: with errors only, warnings are passed over. A language server mostly reports the files that are open; a build finds the others. Agents: `nav.next_problem`.

On the scroll bar red marks show where in the file the errors are, yellow ones the warnings, and blue ones the matches of the last search, until Escape.

### The list of tests

When a run tells of tests, the Run window lists them at the left of its output, also while they still run: how many failed, passed and were skipped, then a row for each, with the time it took if the tool says so. Tests of several packages, files or classes are grouped, and only the groups in which something failed are open. When the run ends, the first test that failed is selected and the output shows what was said about it.

![The tests of a Go package beside the output of the run: two failed, four passed and one was skipped; the line that failed is underlined in the editor](docs/screens/tests.png)

| To | Do |
|---|---|
| See where a test failed | Click it. The output moves to its part, and the editor shows the line that failed, or the test's function when it passed |
| Edit it | Double-click it, or Enter |
| Run it again | The ▶ at its right; on a group, all its tests. The results of the others stay |
| Run what failed again | **Run N Failed Tests** in the header, or **Run Failed Tests** (Alt+Shift+F9) |
| See only what failed | **Failed Only** above the list |
| Go from one failure to the next | **Next Failed Test** and **Previous Failed Test** |
| Use the keyboard | Alt+4 goes to the list, Tab from there to the output. The arrows select, Left and Right close and open groups, Ctrl+C copies the name |

The right mouse button has the same, and **Go to Test** and **Go to Failure**. The list is there for the output of these, however the run was configured:

| Language | Tools |
|---|---|
| Rust | `cargo test`, `cargo nextest` |
| Go | `go test -v` |
| C, C++ | CTest, GoogleTest |
| Python | `pytest -v`, `unittest -v`, Django's `manage.py test` |
| JavaScript, TypeScript | `node --test`, Jest, Vitest, Mocha, Deno, directly or through a script of `package.json` |
| C#, F# | `dotnet test` |
| Java, Kotlin | Maven, Gradle |
| PHP, Ruby | PHPUnit, RSpec, Minitest |
| Swift, Elixir, Zig | `swift test`, `mix test`, `zig build test` |

Not every tool names the tests that passed. RSpec, `mix test` and Minitest without `-v` tell only of those that failed; Maven, and Jest and Vitest when they run many files, also of the classes or files in which all went well. Running single tests again works with all of them but `mix test` and `zig build test`.

Agents: `test.results` has the list, `test.output {"name": "adds"}` what was said about one, `test.open {"name": "adds"}` shows it and returns its place, `test.run {"name": "adds"}` runs it again, `test.run {"failed": true}` those that failed.

**Run Tests with Coverage** runs the tests of the project of the current file and marks each measured line at the left edge of the gutter: green if the tests ran it, red if not. The status bar shows the total, for example `Coverage 70% (7 of 10 lines)`. What it uses:

| Project | Runs | Needs |
|---|---|---|
| Go module | `go test -coverprofile` | nothing more |
| Cargo package | `cargo llvm-cov` when installed, else `cargo test` with the tools of the toolchain | `cargo install cargo-llvm-cov` or `rustup component add llvm-tools` |
| CMake project | A build of its own in `build/aide-coverage`, then `ctest` | clang with `llvm-cov` and `llvm-profdata`, or gcc with `gcov`; on Windows also Ninja (the one of Visual Studio is found) |

The reports are written to `.aide/` in the project. When a tool is missing the status bar says which. For anything else, **Load Coverage Report** reads `lcov.info`, `coverage/lcov.info`, `target/lcov.info` or `coverage.out` from the project folder. Editing a file removes its coverage marks; **Hide Coverage** removes all.

```json
{ "tool": "coverage.run", "arguments": {} }
{ "tool": "coverage.load", "arguments": { "path": "build/lcov.info" } }
```

Both return `{ "summary": "Coverage 92.3% (24 of 26 lines)", "files": [{ "path": "stats.c", "covered": 17, "lines": 19 }] }`.

## Version control

![The Git tool window: the tree of changes with checkboxes and the commit message on the left, the diff of the selected file on the right](docs/screens/git.png)

AIDE uses the `git` on your `PATH`. In a repository the status bar shows the branch (with ↑/↓ counts against its upstream) and the gutter marks lines that differ from the last commit: green added, blue modified, a red notch where lines were deleted.

### The Git tool window

Alt+0 opens it. It has two halves; drag the edge between them.

**Left: the changes as a tree.** Two groups, **Changes** (files git tracks) and **Unversioned Files**, with the folders inside them; a chain of folders holding one folder each is one row (`crates/app/src`). Names are blue for modified, green for new, grey for deleted, yellow for unversioned, red for conflicts.

- The **checkbox** of a row says what goes into the next commit: ticked is staged, a bar means some of it is. Click it (or press Space) to stage or unstage the file, or everything in the folder or group.
- Under the tree, type the **commit message** and press Enter or **Commit**; Shift+Enter starts a new line. What is ticked is committed; when nothing is ticked, every changed tracked file.
- **Draft Message** lets an agent write the message; see [below](#a-drafted-commit-message).
- **Review** asks the agent to look over what **Commit** would take, before you commit it; see [Asking from where you are](#asking-from-where-you-are).
- Double-click or Enter opens a file; the right button offers Jump to Source, Stage or Unstage, Rollback, Show History, Annotate and Ask Agent.
- **Add to .gitignore**, in the same menu on an unversioned file or folder, adds a line for exactly that path (`/notes/`) to the `.gitignore` at the root of the repository, creating it when there is none. Files Git already follows are not offered it, because ignoring has no effect on them. Agents: `vcs.ignore {"path": "notes"}`.

**Right: the diff of the selected file**, read-only, against the last commit: the line numbers before and after, removed lines red, added lines green. **Previous** and **Next** step through the changes, **Side by Side** puts the old and the new text in two columns with the characters that differ marked (the choice is kept; Tab, then Left and Right, move over long lines), **Whole File** shows the file around them, **Open** opens it in the editor. Binary files and files over 2 MB are named, not compared.

The toolbar has **Refresh**, **Rollback** (asks first; restores the selected files from the last commit, takes new files out of the next commit and leaves unversioned ones alone), **Fetch**, **Pull**, **Push**, and the branch at the right end, which switches branch when clicked.

The **Log** tab lists the last 300 commits; the selected one is shown on the right with its message, the files it touched and its diff. The button with **Current branch** shows the commits of another branch, or of all. Over the commit, and in the menu of the right mouse button:

- **Cherry-Pick** puts what the commit changed on top of the current branch.
- **Revert** adds a commit that undoes it.
- **New Branch...** starts a branch at it and switches there.
- **Rebase from Here...** plans an interactive rebase; see below. The menu also copies the hash.
- **New Tag Here...** names the commit. `v1.2.0` makes a plain tag, `v1.2.0 The second release` one with a message. Tags stand before the text of their commits.
- **Ask Agent...** has the commit explained or reviewed, or takes your own question about it.

**Git: Push Tag...**, **Delete Tag...**, **Delete Tag on the Remote...** and **Show Log of Tag...** are in Find Action; deleting asks first. Agents:

```json
{ "tool": "vcs.create_tag", "arguments": { "name": "v1.2.0", "message": "The second release", "commit": "HEAD" } }
{ "tool": "vcs.push_tag", "arguments": { "name": "v1.2.0" } }
{ "tool": "vcs.delete_tag", "arguments": { "name": "v1.2.0", "remote": true } }
```

| Key in the window | Effect |
|---|---|
| Up, Down, PageUp, PageDown | Move in the tree or the commits |
| Left, Right | Close or open a folder; Left on a file goes to its folder |
| Space | Stage or unstage the row |
| Enter | Open the file; open or close a folder |
| Tab | Move between the tree and the diff, where the arrows scroll |
| Any letter | Starts the commit message; Enter commits, Escape leaves the field |

Commands in Find Action act on the selected row or the active file:

| Command | Effect |
|---|---|
| Git: Commit... (Ctrl+K) | Asks for a message and commits the staged files, or every changed tracked file when nothing is staged |
| Git: Stage File / Unstage File / Stage or Unstage Selected | `git add`, `git reset` |
| Git: Add Selected to .gitignore | Ignores the unversioned file or folder selected |
| Git: Rollback... / Rollback File | Restore from the last commit, with or without the question |
| Git: Next Change / Previous Change / Show Whole File in Diff / Jump to Source | The buttons over the diff |
| Git: Show Log / Show Changes / Refresh | The tabs, and reading the repository again |
| Git: Show History / Annotate / Show Diff | Shown in an Output tab of the window |
| Git: Checkout Branch... | Switches branch; `+name` creates it. Unmodified open files are reloaded |
| Git: Fetch / Pull, Git: Create Repository | As named |
| Git: Push | Sends the commits of the branch. One that is not on the remote yet is created there (`git push -u origin <branch>`), so the first push needs nothing else |

#### One change at a time

A file with several changes need not go into one commit:

- **In the editor**, click the mark in the gutter to see what stood there, and to stage or roll back that change alone. Ctrl+Alt+Shift+Down and Up go from change to change, Ctrl+Alt+Z rolls the one at the caret back; it is an edit, so Ctrl+Z brings it back.
- **In the diff of the Git window**, every change has a box to stage it and **Roll Back**.

Agents: `vcs.stage_change`, `vcs.unstage_change` and `vcs.rollback_change` act at the caret.

#### A drafted commit message

**Draft Message** under the commit message (or **Git: Draft Commit Message with Agent**) sends the diff of what would be committed to the coding agent installed, Claude or Codex, and puts its answer into the field. Read it, change it, and commit as usual: nothing is committed by itself. Press the button again to stop waiting. The diff goes to the service your agent uses, under your account there.

The agent runs once, without a conversation: Claude with no tools, Codex in its read-only sandbox. Another program can be set in the user `settings.toml`; it gets the question with the diff on its standard input and prints the message:

```toml
[agent]
draft_command = ["my-agent", "--print"]
```

Agents: `vcs.draft_message`.

#### Amend, stash, merge and rebase

| Command, or button of the Git window | Effect |
|---|---|
| **Amend** beside Commit | The next commit replaces the last one, whose message is filled in to edit |
| **Stash** / **Unstash** | Puts the uncommitted changes aside under a name / lists what was put aside and brings one back |
| Git: Apply Stash... / Drop Stash... | Brings a stash back and keeps it / deletes it after a question |
| **Merge** | Merges the branch you choose into the current one |
| **Rebase** | Puts the commits of the current branch on top of the one you choose |

A merge or rebase that stops at a conflict says so beside the branch, and its buttons become **Continue** and **Abort**: resolve the files, then continue, or go back to how it was. **Git: Skip This Commit of the Rebase** is in Find Action. Git works in the background, so the editor stays usable.

```json
{ "tool": "vcs.stash", "arguments": { "message": "half of the parser" } }
{ "tool": "vcs.rebase", "arguments": { "branch": "main" } }
{ "tool": "vcs.continue", "arguments": {} }
{ "tool": "vcs.amend", "arguments": { "message": "Fix the parser" } }
```

#### Interactive rebase

**Rebase from Here...** on a commit of the current branch lists it and every later one, the oldest first, to be rewritten. Nothing happens until **Start Rebase**; **Cancel** or Escape drops the plan.

| Key | What becomes of the commit |
|---|---|
| P | Pick: stays as it is |
| R | Reword: asks for another message |
| S | Squash: joined to the one before, both messages kept |
| F | Fixup: joined to the one before, its message dropped |
| D, Delete | Drop: removed |
| Alt+Up, Alt+Down | Moves it |

The button in front of a commit has the same choices. A warning says how many of the commits were pushed already: rewriting those means others have to follow. At a conflict the rebase stops with **Continue** and **Abort**, as above.

```json
{ "tool": "vcs.cherry_pick", "arguments": { "commit": "3f7b697" } }
{ "tool": "vcs.create_branch", "arguments": { "name": "fix/parser", "commit": "3f7b697" } }
{ "tool": "vcs.rebase_plan", "arguments": { "commit": "c5bfe0d" } }
{ "tool": "vcs.rebase_set", "arguments": { "commits": [{ "commit": "c5bfe0d", "step": "reword", "message": "Add the parser" }, { "commit": "cf73aec", "step": "fixup" }] } }
{ "tool": "vcs.rebase_start", "arguments": {} }
```

#### Merge conflicts

![A file with a merge conflict: both versions tinted, and a bar with the choices over the text](docs/screens/merge-conflict.png)

After a merge, rebase or pull with conflicts, a file that has any shows a bar over its text. The current version (the branch merged into) is tinted green, the incoming one blue.

- **Accept Current**, **Accept Incoming** or **Accept Both**, beside a conflict, resolve that one. The same buttons in the bar resolve the one the caret is in and go on to the next; with the caret elsewhere they first go to a conflict, so that nothing is decided unseen.
- **Previous** and **Next** go through them; **Compare** shows the whole file with either version side by side. You can also edit the text as usual. Everything can be undone.
- **Merge: Accept All Current** and **Accept All Incoming** in Find Action resolve the whole file.
- **Ask Agent**, beside a conflict, in the bar or in the Alt+Enter list, writes a question that asks the agent to resolve it so that what both sides wanted is kept; see [Asking from where you are](#asking-from-where-you-are).
- When none is left the bar offers **Mark as Resolved**, which saves the file and stages it (`git add`). Then commit.

**In three columns.** **Three Columns** in the bar shows the current version on the left, the incoming one on the right and the result between them:

![A merge in three columns: the current version, the result and the incoming version, with one conflict to decide](docs/screens/merge-columns.png)

What only one side changed is taken already (blue is changed, green is new); a conflict is red until you decide it. The arrows beside a change take that side or leave it out; with both, the lines go one after the other in the order you clicked. **×** takes neither. **Rest: Current** and **Rest: Incoming** decide what is still open. **Apply** writes the result, saves the file and stages it; **Edit as Text** puts the result into the editor to work on by hand, and **Close** changes nothing.

| Key | Effect |
|---|---|
| N, P | Next, previous conflict |
| C, I | Take the current, the incoming side, or leave it out again |
| X | Take neither |
| Arrows, Page Up, Page Down, Home, End | Scroll |
| Escape | Close |

Agents: `merge.open`, `merge.view` (the changes with all their versions), `merge.take {"change": 2, "take": "current_then_incoming"}` and `merge.apply`. On the text, `merge.conflicts {"path": "src/main.rs"}` lists them with both versions, `merge.resolve {"conflict": 1, "keep": "incoming"}` and `merge.mark_resolved` finish the job.

Agents use the `vcs` toolset:

```json
{ "tool": "vcs.status", "arguments": {} }
{ "tool": "vcs.diff", "arguments": { "path": "src/main.rs" } }
{ "tool": "vcs.stage", "arguments": { "paths": ["src/main.rs"] } }
{ "tool": "vcs.commit", "arguments": { "message": "Fix the off-by-one in sum_of_squares" } }
```

and drive the window itself: `vcs.select_change` selects a file in the tree, `vcs.window_state` returns the rows, the message and the diff shown.

```json
{ "tool": "vcs.select_change", "arguments": { "path": "go-demo/main.go" } }
{ "tool": "vcs.window_state", "arguments": {} }
```

`vcs.window_state` answers with `{ "tab": "changes", "rows": [{ "key": "file:go-demo/main.go", "staged": "on", "state": "modified", "selected": true, ... }], "diff": { "path": "go-demo/main.go", "added": 2, "removed": 1, "lines": ["@@ line 14 @@", "-    return out.String()", "+    return strings.TrimSpace(out.String())"] }, ... }`.

### Checks and pull requests on GitHub

![The GitHub tab: the jobs of a push on the left, the log of the one that failed on the right, with a link to the line in the editor above](docs/screens/github.png)

After a push, from AIDE or from anywhere else, AIDE asks GitHub how the checks of the commit go (GitHub Actions and every other service that reports there) until all have ended. The status bar says **CI running**, **CI passed** or **CI failed** beside the branch; a failure is told as soon as there is one, in another program as [a notification](#when-you-are-in-another-program). Click it, or run **GitHub: Show Checks and Pull Request**, for the **GitHub** tab of the Git tool window:

| Part | What it does |
|---|---|
| The list | The pull request of the branch, then each workflow with its jobs and how long they took; what failed is first. Double-click or Enter opens the page |
| The log | Of the selected job, once it has ended: the steps that failed, or all of it when none did. Places such as `src/main.rs:12:5` are links to the file in your project, and rows can be selected and copied |
| **Re-run Failed** | GitHub runs the failed jobs again, and AIDE follows them |
| **Ask Agent** | Asks the agent why the selected job failed, with the part of the log that tells; see [Asking from where you are](#asking-from-where-you-are) |
| **Create Pull Request...** | See below; **Open Pull Request** once there is one |
| **Open on GitHub**, **Refresh** | The page of the selected row; asking again |

AIDE asks through GitHub's own program, `gh`, which keeps your sign-in: AIDE never sees a password or a key. When it is missing the tab offers **Install GitHub CLI**, and **Sign In...** runs `gh auth login` in a terminal tab. The repository is that of your remotes, also on GitHub Enterprise. To be asked about only when you open the tab, switch off **Watch CI after a push** in Preferences, or:

```toml
[git]
watch_ci = false
```

**A pull request.** The dialog is filled in from your commits: one commit gives its message, several become a list; a `pull_request_template.md` of the repository comes before that. Choose the branch to merge into and whether it is a draft. The line above the buttons says what goes in, and what you did not commit yet. Commits that are not on GitHub are pushed first. What you typed stays when you close the dialog or GitHub refuses it. In a fork the pull request goes to the original: the remote called `upstream`, or the one you chose with `gh repo set-default`.

Agents:

```json
{ "tool": "github.status", "arguments": {} }
{ "tool": "github.log", "arguments": { "check": "Build and test (macos-latest)", "lines": 100 } }
{ "tool": "github.create_pull_request", "arguments": { "title": "Ask for the password once", "base": "main", "draft": true } }
```

`github.status` waits for GitHub's answer: `{ "branch": "main", "summary": "1 of 4 checks failed", "checks": [{ "name": "Format and lint", "state": "failed", ... }], "pull_request": null, ... }`. `github.rerun_failed` and `github.create_pull_request` are `system` level, as `vcs.push` is.

## Terminal

Alt+F12 opens your shell in the project folder: PowerShell on Windows, `$SHELL` elsewhere. It is a real terminal, so full-screen and coloured programs (vim, htop, lazygit, pagers) work.

- **Tabs.** **+** or **New Terminal Tab** opens another one (Ctrl+Shift+backtick in the VS Code preset), the x ends it with everything it runs. **Open in Terminal** in the Project tree opens one in that folder.
- **Keys** go to the program, Escape and Ctrl+C included. AIDE keeps the Ctrl+Shift shortcuts, Alt with a digit, function keys with Ctrl, Shift or Alt, and Ctrl+backtick.
- **Copy and paste.** Drag, double-click or triple-click selects; Ctrl+C copies while something is selected, Ctrl+Shift+C always does, Ctrl+Shift+V pastes. The wheel scrolls back through the last 5000 lines.
- **Links.** Hold Ctrl (Cmd on macOS): the path or web address under the mouse is underlined, and a click opens it. `src/main.rs:42:7`, `main.c(42,7)` and the `a/` and `b/` paths of a Git diff go to the line, and so do the places in the stacks of Python, Node.js, Java and other languages; a path is looked up from the project folder, or by its end when only one file fits. One that is wrapped over two rows is still one link. This works in the agent's terminal, too.
- **Memory.** No shell runs before the window is first opened, and a closed tab leaves nothing behind.

The **Commands** tab holds what agents and AIDE itself run with `terminal.run`, in a shell of its own that keeps `cd` and variables from one command to the next.

```toml
[terminal]
program = ["bash", "-l"]   # the shell of the tabs
shell = ["bash"]           # the one of terminal.run: any that reads commands from stdin
```

```json
{ "tool": "terminal.run", "arguments": { "command": "cargo tree -d", "timeout_ms": 120000 } }
{ "tool": "terminal.new_tab", "arguments": { "folder": "crates/app" } }
{ "tool": "terminal.send_keys", "arguments": { "text": "git log --oneline\n" } }
{ "tool": "terminal.screen", "arguments": {} }
```

`terminal.run` waits for the command and returns its output; `terminal.send_input` answers a program that reads stdin. `terminal.send_keys` types into the tab in view and `terminal.screen` reads it.

## The Agent tab

The first tab of the tab row is always **Agent**: the conversation with a coding agent, over the whole editor area. Click it or press Alt+9; click a file tab or press Escape to return to the files. While the agent works the tab shows `…`, and when it is done or waits for an answer while you are in a file it shows a dot and the status bar says so (the keyboard stays where you are typing). In another program you get [a notification](#when-you-are-in-another-program).

An agent can work in the tab in two ways, and the list of agents offers both for each agent it finds:

- **Terminal** — the agent's own program (`claude`, `codex`, ...) runs in a terminal that fills the tab, exactly as in a terminal window: its slash commands, modes, settings, login and every option of its command line are there. See [The agent's own program in a terminal](#the-agents-own-program-in-a-terminal).
- **ACP** — AIDE talks to the agent through the [Agent Client Protocol](https://agentclientprotocol.com) and draws the conversation itself: messages, plan and tool calls, permissions to answer with a key, and every file change as a diff to accept or reject.

For ACP, AIDE hosts any agent that speaks the protocol over stdio, and looks on the `PATH` for the ones it knows:

| Agent | Found when | Started with |
|---|---|---|
| Claude | `claude-agent-acp`, or `claude` and `npx` | `claude-agent-acp`, else `npx -y @agentclientprotocol/claude-agent-acp` |
| Codex | `codex-acp`, or `codex` and `npx` | `codex-acp`, else `npx -y @agentclientprotocol/codex-acp` |
| Gemini CLI, GitHub Copilot, Qwen Code, Auggie, Cline | `gemini`, `copilot`, `qwen`, `auggie`, `cline` | `<program> --acp` |
| OpenCode, Cursor, Goose, Kiro, Kimi | `opencode`, `cursor-agent`, `goose`, `kiro-cli`, `kimi` | `<program> acp` |
| Mistral Vibe, Amp | `vibe-acp`, `amp-acp` | the program itself |

Before a conversation the page lists the agents it found, each as `Name — terminal` and `Name — ACP`; click one to start it. The name in the page's header (or **Choose Agent...** in Find Action) opens the same list to switch at any time, **New session** starts the agent again with an empty conversation, and **Stop** ends it. The choice is saved as `[agent] command` in the user settings (with `terminal = true` for a terminal). In ACP mode Claude and Codex run through their protocol adapter; through `npx` the adapter is downloaded the first time, which the list says.

Any other agent is set by hand, for a project (`.aide/settings.toml`) or for the user, and is listed with the others:

```toml
[agent]
command = ["my-agent", "--acp"]
```

Agents driving AIDE through MCP use `agent.available`, `agent.select {"id": "opencode"}` (`"opencode-terminal"` for the terminal), `agent.restart`, `agent.prompt {"text": "..."}` and `agent.status`:

```json
{ "found": [{ "id": "opencode-terminal", "name": "OpenCode", "terminal": true, "command": ["opencode"], "note": "runs opencode itself, with all its commands and options", "in_use": false },
            { "id": "opencode", "name": "OpenCode", "terminal": false, "command": ["opencode", "acp"], "note": "runs opencode acp", "in_use": false }],
  "not_found": ["Gemini CLI", "Goose"] }
```

### Asking from where you are

**Alt+A** asks the agent about what has the keyboard. AIDE writes down what the question is about and puts it into the message field, with the caret behind it: read it, change it, and press Enter to send. Nothing is sent before that.

| Where | How | What goes along |
|---|---|---|
| Code | Alt+A, or **Ask Agent...** in the right-click menu: choose **Explain**, **Change**, **Write Tests** or **Ask Something Else**, or type your own question | The selected lines, or the function around the caret, with file and line numbers |
| An error or warning | **Fix with Agent** in the Alt+Enter list; in the Problems window Alt+A or the right-click menu (several rows, or the row of a file for all of its problems) | The messages and the code around them |
| A run, build or test that failed | **Ask Agent Why It Failed** in the header of the Run window, or Alt+A there | The commands, the exit code, the failed tests, the errors, the last 100 lines of output, and the code they name |
| A paused program | **?** in the toolbar of the Debug window, or Alt+A there | The reason, the call stack, the variables as shown (open one to include what is in it), the watches, the end of the console, and the code around the line |
| Your changes, before you commit | **Review** under the commit message, or **Review My Changes with Agent** | The diff of what **Commit** would take and the message typed so far; the files that are not in it: not staged, new to Git, not saved, still in conflict |
| A changed file or folder | Alt+A in the **Changes** tab of the Git window, or **Ask Agent...** in its right-click menu | The change since the last commit. In the **Agent** tab: what the agent in front changed, which is also the one that is asked |
| A commit | The same in the **Log** tab: **Explain**, **Review**, or your own question | The message and the diff; for a merge, what it brought into its branch |
| A merge conflict | **Ask Agent** beside the conflict or in the bar over the text, Alt+Enter in it, or **Resolve Conflict with Agent** in the menu of the Changes tab, for the selected files | Both versions, whose they are, and how to read the one both started from |
| A check that failed on GitHub | **Ask Agent** in the **GitHub** tab, or Alt+A there | The job, its commit and branch, the log around the first error and its end, and the code they name |

For example, on a function of `src/main.rs`:

````
`src/main.rs`, lines 4-6:

```rust
fn half(n: u32) -> u32 {
    n / 2
}
```

Explain what this code does and why it is written this way.
````

and after **Review**, with one file staged:

````
The changes that are staged for the next commit (`git diff --cached`):

```diff
@@ -3,3 +3,5 @@ mod shop;
 fn main() {
     println!("{}", shop::price(3));
 }
+
+// TODO: remove
```

Not in it:
- Changed, but not staged: `README.md`
- New, and not followed by git yet: `notes.txt`

Review this before I commit it: look for mistakes, cases that are not handled, leftovers of debugging and tests that are missing. ...
````

Only code of the open folder is added around problems, output and stacks. More than 200 lines of code are named instead of shown, for the agent to read itself; of a diff of more than 600 lines the files are listed, with the command that prints it. A question goes behind text you typed already, and replaces an earlier one you did not touch.

With an agent in a terminal the question is pasted into its program, which is started first if needed, and Enter there sends it. AIDE waits until the program is ready for a paste; if it first shows a question of its own (such as whether to trust the folder), answer that and ask again. The agent reads files from disk, so save your changes first; the question says when there are unsaved ones.

Tools: `agent.ask`, `agent.explain_code`, `agent.change_code`, `agent.write_tests`, `agent.ask_about_code`, `agent.fix_problem`, `agent.ask_about_run`, `agent.ask_about_stop`, `agent.review_my_changes`, `agent.explain_change`, `agent.ask_about_change`, `agent.explain_commit`, `agent.review_commit`, `agent.ask_about_commit`, `agent.resolve_conflict`, `agent.ask_about_check`. They write the question and do not send it.

### Reviewing what the agent changed

AIDE notes the state of the files when an agent starts, and lists every file that is different since then: also those an agent in a terminal wrote itself. **Review N changed files** in the header of the page (or **Review Agent Changes**) opens the list, the **Agent** tab of the Git window, with the diff of the selected file.

- **Keep** takes a change, a file or, with **Keep All**, everything off the list. The files stay as they are.
- **Undo** gives the lines, or the whole file, the text from before the agent; a file it created is deleted and one it deleted comes back. **Undo All** asks first. The version from the agent stays in [Local History](#local-history).

This is apart from your commits: what you had changed before the agent started is not on the list and is not undone, and nothing is staged. When you edit a line right beside one of the agent's, both are one change. Files you create, move or change yourself with AIDE, and those Git changes when you switch branch, pull or merge, are not counted as the agent's.

It needs a Git repository, does not list files Git ignores, and lasts until the window closes. Agents: `agent.changes`, `agent.keep_changes`, `agent.keep_all_changes`; `agent.undo_changes_prompt` asks the person at the screen.

### Several agents at once

**+ Worktree** in the header of the page (or **New Agent in a Worktree...**) asks for a branch name and starts another agent in a [Git worktree](https://git-scm.com/docs/git-worktree): a folder of its own beside the project, with that branch. Agents that work there do not get in each other's way, nor in yours. For the branch `fix/login` of `D:/work/api` it is `D:/work/api-worktrees/fix-login`. A branch or a worktree that exists already is used.

With more than one agent the header shows them in a row: click one to see it. The others go on working; `…` stands for a working agent, a dot for one that is done or waits for an answer, and a number for the files it changed. **Worktree ▾** has what can be done with the one in front:

| Entry | Effect |
|---|---|
| Review Changes | The list of what this agent changed |
| Merge into the Project's Branch... | Asks for a commit message if something is not committed yet, commits it all in the worktree, and merges the branch into the one of the project folder. Conflicts are resolved as after any [merge](#merge-conflicts) |
| Open in New Window | The worktree as a project, to build or run it |
| Close, Keep the Folder | Stops the agent and takes it off the row; the same branch name brings it back |
| Remove Worktree... | Stops the agent and deletes the folder. Refused while something is not committed. The branch is deleted only if it is merged |

A new worktree holds what is committed: build output, `.env` and other files Git does not follow are not in it. **Ask Agent** goes to the agent of the project folder, except about what another one changed, and only that one gets AIDE's own MCP server, whose tools work on the project folder. The row is not kept when the window closes; the worktrees are.

```json
{ "tool": "agent.new_worktree", "arguments": { "branch": "fix/login" } }
{ "tool": "agent.crew", "arguments": {} }
{ "tool": "agent.switch", "arguments": { "number": 0 } }
{ "tool": "agent.merge_worktree", "arguments": { "message": "Fix the login" } }
```

`agent.remove_worktree` and `agent.close_worktree` end it. All `agent.*` tools act on the agent in front.

### When you are in another program

An agent works for minutes, so you do something else meanwhile. The system then shows a notification when there is news, and AIDE's button in the taskbar (its icon in the Dock) draws attention. A click brings the window to the front with what the news is about: the agent, also one that works in a [worktree](#several-agents-at-once), the terminal tab, or the GitHub tab.

| What happened | The notification |
|---|---|
| An agent ended its turn | **Claude is done** |
| It asks for permission, or has a change to accept | **Claude needs your answer**, and the question |
| It could not go on | **Claude stopped with an error**, and the error |
| The agent's own program in a terminal worked and has been still for four seconds | **Claude is done or waits for you** |
| That program has ended | **Claude has ended** |
| The checks of a push have ended, or the first one failed | **CI passed on main**, **CI failed on main** and which |
| A program in a terminal rings the bell or sends a message | **zsh calls you**, and the message |

Nothing is shown while you are in AIDE, and the same thing is told once. What you have not seen yet goes along with the next (`Earlier: CI passed on main`), and the notification disappears when you come back.

So a long command can call you, too. The bell is enough; a text goes into the message that many terminals know (`OSC 9`, or `OSC 777` with a title):

```bash
cargo test; printf '\a'
make && printf '\e]9;The build is ready\a'
```

- **Windows:** the notification belongs to an icon beside the clock, which goes away with it. *Do not disturb* and the settings of Windows for notifications apply.
- **macOS:** the system asks once whether AIDE may send them. They need the app, `AIDE.app`: the bare program cannot send any.
- **Linux:** `notify-send` shows them (package `libnotify-bin` or `libnotify`). A click only closes them.

To have none, switch off **Notify in other programs** in Preferences, or:

```toml
[notifications]   # user file only
enabled = false
```

### The agent's own program in a terminal

![Claude Code running in the terminal of the Agent tab](docs/screens/agent-terminal.png)

Choose `Claude — terminal`, `Codex — terminal` (or Gemini CLI, OpenCode, GitHub Copilot, Cursor, Qwen Code, Auggie, Mistral Vibe, Amp — whichever program is on the `PATH`) and the program starts in the project folder, in a terminal the size of the tab. It is the program itself, in a real pseudo-terminal (ConPTY on Windows, a pty elsewhere), so what you know from a terminal window works: colours, the full-screen interface, menus, slash commands, pasting.

To pass options, or to run a program AIDE does not know, write the command yourself:

```toml
[agent]
command = ["claude", "--model", "opus", "--continue"]
terminal = true
```

| Key or action | What it does |
|---|---|
| Any key, Ctrl+letter, Alt+letter, Escape, arrows, Tab, Enter | Goes to the program. Shift+Enter and Alt+Enter send Escape then Enter, which Claude Code and others read as a new line without submitting |
| Ctrl+Shift+V, Shift+Insert, Cmd+V | Pastes the clipboard (as a bracketed paste when the program asks for it) |
| Ctrl+Shift+..., Cmd+..., function keys | Stay with the IDE: Find Action (Ctrl+Shift+A), Find in Files, Run, Debug |
| Mouse wheel | Scrolls back through up to 5000 lines that left the screen; typing returns to the end |
| Click a file tab | Returns to the files; the program keeps running, and the Agent tab brings it back |
| **New session**, **Stop** in the header | Start the program again, or end it. When the program ends by itself its last screen stays, and Enter starts it again |

In this mode the agent works on the files itself, as it does in any terminal: changes are not shown as diffs to accept first (you can [review them afterwards](#reviewing-what-the-agent-changed)), and `agent.prompt` is not available. Open files without unsaved changes show what the agent wrote as soon as you return to them (they are read again from disk while the program is writing to its terminal); a file with unsaved changes keeps your text. Tools can still type and read the screen:

```json
{ "tool": "agent.terminal_send", "arguments": { "text": "/help\r", "raw": true } }
{ "tool": "agent.terminal_screen", "arguments": {} }
```

`agent.terminal_send` pastes its text, or with `raw` sends it byte for byte (`\r` is Enter, `\u001b` Escape); `agent.terminal_screen` returns the lines on screen, the cursor, the title and whether the program has ended.

The terminal understands what such programs use: cursor movement, 16, 256 and true colours, bold/dim/italic/underline/inverse (bold is drawn in the regular weight), erasing and inserting, scrolling regions, the alternate screen, wide characters, window titles, and the questions programs ask (cursor position, terminal type, text and background colour, so that programs pick a light or dark look to match the theme). It does not report the mouse to the program.

### The conversation through ACP

The page shows the agent's messages, thoughts, plan and tool calls, wrapped to its width. When the agent asks for permission, press the option's number or click it. Escape cancels a running turn.

The agent reads and writes files through the IDE: reads see unsaved editor text, writes to an open file are one undoable edit, and both are refused outside the open folder.

Every file change the agent asks for is first shown on the page as a diff (`+` added, `-` removed lines, three lines of context; click a line to open it in the editor):

```
Review change to c-demo/stats.c (+1 −1)
  @@ line 4 @@
    double mean(const double *values, size_t count) {
  -     double total = 0.0;
  +     double total = 0;
  [1] Accept
  [2] Reject
```

Press 1 to write it or 2 to refuse it (the agent is told the change was rejected). Agents driving AIDE through MCP use `agent.review` with `{ "accept": true }`. Set `review_edits = false` under `[agent]` to write changes without asking. AIDE also hands its own MCP server to the agent, so it can use every IDE tool.

`samples/mock-agent/agent.py` is a scripted agent (no model, no network) for trying the page (the `samples` project is set up to use it): `read c-demo/main.c`, `write notes.txt hello`.

## Plugins

A plugin is a folder with a `plugin.toml` and a WebAssembly module, placed in `<project>/.aide/plugins/` or `<user dir>/plugins/`:

```toml
name = "text-tools"
version = "0.1.0"
description = "Uppercase, sort and count the selected text."
wasm = "text_tools.wasm"            # .wat text modules work too
capabilities = ["selection.read", "selection.write", "status"]

[[command]]
id = "upper"
title = "Uppercase Selection"
```

Its commands appear in Find Action and can be bound in a keymap or called by agents as `plugin:text-tools/upper`.

The module exports `memory` and `aide_run(command: i32) -> i32` (the command's position in the manifest; return 0 for success) and may import from module `aide`:

| Import | Capability | Meaning |
|---|---|---|
| `text_len(kind) -> i32`, `text_read(kind, ptr)` | `selection.read` (kind 0), `buffer.read` (kind 1), none (kind 2: file path) | Read editor text as UTF-8 |
| `replace_selection(ptr, len)` | `selection.write` | Replace the selected text (one undo step) |
| `set_status(ptr, len)` | `status` | Show a status bar message |
| `log(ptr, len)` | — | Write to the plugin log (`plugins.list`) |

Plugins run in an interpreter with no access to files, network or processes, a 64 MB memory limit and an instruction budget; a call that uses an undeclared capability fails and changes nothing.

The sample plugin's source is in `samples/plugins-src/text-tools`:

```
cd samples/plugins-src/text-tools
cargo build --release --target wasm32-unknown-unknown
```

## Settings

Settings are TOML, layered lowest to highest: built-in language defaults → user `settings.toml` (`%APPDATA%/aide/` or `~/.local/share/aide/`) → its `[language.<name>]` sections → `.editorconfig` → `<project>/.aide/settings.toml`.

```toml
keymap = "vscode"                      # default, vscode, emacs
theme = "light"                        # dark, light, system (user file only)

[code_font]                            # user file only
family = "Consolas"                    # an installed font of one width; AIDE adds its file

[updates]                              # user file only
check = true                           # look once a day for a newer AIDE

[editor]
indent_style = "spaces"                # or "tabs"
indent_width = 4
detect_indentation = true    # indent a file the way its text is
rulers = [100]
trim_trailing_whitespace = true
insert_final_newline = true
format_on_save = false                 # reformat with the language server on Ctrl+S
auto_pairs = ["()", "[]", "{}", "\"\""]
comment_line = "//"
font_size = 14.0
line_numbers = true
inlay_hints = true          # parameter names and types from the language server
semantic_highlighting = true # colour names by what the language server says they are
code_vision = true           # "N usages" after function declarations; click to list them (not shown on main and tests)
indent_guides = true         # thin lines at every level of indentation
show_whitespace = false      # dots for spaces, arrows for tabs
word_wrap = false            # show long lines on several rows
minimap = true               # the file in small beside the scroll bar
sticky_scroll = true         # keep the lines that begin the blocks in view at the top
breadcrumbs = true           # folders, file and function over the text
preview_tabs = false         # true: files clicked in the Project tree share one tab until you keep it
build_flags = true           # ask CMake or make how C and C++ files are compiled, for clangd
auto_save = false            # save when you switch to another program

[language.go]
indent_style = "tabs"
format_on_save = true

[agent]
command = ["claude"]        # the coding agent of the Agent tab
terminal = true             # run its own program in a terminal; false or absent: Agent Client Protocol,
                            # with a command that speaks it, such as ["opencode", "acp"]
review_edits = true         # ACP: show the agent's file changes as diffs to accept first

# draft_command = ["my-agent", "--print"]   # writes commit messages (user file only)

[check]                                # user file only
on_save = true                         # run the linter of a file when it is saved

[check.commands]                       # another linter, by file extension
py = "mypy {file}"

[run]
terminal = true                         # false: programs write to plain pipes and cannot be typed to

[run.commands]                         # how a file is run, by file extension
py = "uv run {file}"

[servers.python]                       # another language server (see Other languages)
command = ["pylsp"]

[debug]
adapter = ["gdb", "--interpreter=dap"]  # replaces auto-detection
# An adapter that serves DAP on TCP gets its address in place of {address}:
# adapter = ["dlv", "dap", "--listen={address}"]
exceptions = "uncaught"                 # stop at panics and exceptions: uncaught, all, off (user file only)

[git]                                  # user file only
side_by_side = false                   # the diff of the Git window in two columns
watch_ci = true                        # after a push, follow its checks on GitHub

[notifications]                        # user file only
enabled = true                         # tell about agents, checks and terminals while you are in another program

[terminal]
program = ["pwsh", "-NoLogo"]   # the shell of the terminal tabs
shell = ["pwsh", "-NoLogo", "-NoProfile", "-Command", "-"]   # the one of terminal.run

[local_history]
days = 30

[sql]
dialect = "postgresql"   # standard, postgresql, mysql, sqlite, sqlserver
```

Switch keymaps from Find Action ("Keymap: vscode") or with the `settings.set_keymap` tool; the choice is saved to the user settings. Single shortcuts are changed in Preferences (see Preferences) and kept in `keymap.toml` in the same folder.

## Architecture

A Cargo workspace; each crate has one job and depends on traits, so everything is unit-tested without touching disk, processes or sockets.

| Crate | Role |
|---|---|
| `text` | Rope buffer, transactions, selections, undo history |
| `syntax` | tree-sitter parsing, highlighting, syntax errors |
| `workspace` | Paths, `FileSystem` trait, file index, fuzzy matching, settings, `.editorconfig` |
| `editor` | Documents, views, editing actions |
| `lang`, `lang-rust`, `lang-go`, `lang-c` | Language bundles: grammar, entry points, language server |
| `process` | `ProcessHost` trait, child processes, pseudo-terminals, JSON streams, TCP-served programs |
| `term` | Terminal emulation: screen, colours, history, key encoding (no I/O) |
| `runner` | Run configuration discovery, build/test output parsers |
| `lsp`, `dap`, `acp` | Protocol clients as transport-free state machines |
| `profile` | Running a program under a profiler, reading what it says, AIDE's own sampler for Windows |
| `vcs` | Parsers of what Git and GitHub's `gh` say, and their command lines |
| `plugin` | WebAssembly plugin host |
| `tools` | Typed tool registry with JSON schemas and levels |
| `agent` | MCP server, HTTP transport, stdio bridge |
| `ui`, `gfx` | Layout, scene, keymaps; wgpu renderer, text, window loop |
| `app` | The IDE: state, commands, painting, `aide` binary |

One tool registry feeds the command palette, the keymaps and the MCP server. The UI thread owns all state; language servers, debug adapters, agents, builds and searches run in other processes or threads and report through channels.

## Tool windows

Tool windows dock on the left, right or bottom; drag a panel edge to resize it: the edge lights up and the pointer becomes a resize arrow when the mouse is on it. The bottom tool windows can take the whole height of the editor area: double-click their top edge, click the ▲ button on the right of their tabs, or run **Tool Window: Maximize or Restore the Bottom Tool Window** from Find Action (tool `window.maximize_bottom`); the same again, or dragging the edge, restores the height. The left bar has a button per side tool window and, at its bottom, one button that opens or closes the bottom tool windows (**Toggle Bottom Tool Windows**); which bottom window shows is chosen with its tabs. Two modes apply to the side whose window has the keyboard (the bottom side when the editor has it), both in Find Action:

- **Tool Window: Toggle Undocked Mode** — the panel floats over the editor instead of taking room from it.
- **Tool Window: Toggle Auto-Hide** — the panel closes when the keyboard returns to the editor (click in the code or press Escape).

Together they give a terminal or Run window that appears over the code when called and gets out of the way afterwards. Both modes are saved with the project's layout.

## Toolchain

**Show Toolchain Status** lists every external tool AIDE uses, what it is for and whether it is installed (tool `toolchain.status`):

```
Tools AIDE uses:
  rust-analyzer  Rust code insight        missing — Install Missing Tools runs: rustup component add rust-analyzer
  gopls          Go code insight          missing — Install Missing Tools runs: go install golang.org/x/tools/gopls@latest
  clangd         C code insight           installed
```

**Install Missing Tools** runs those installer commands in the Terminal tool window, where you see their output. It covers rust-analyzer (through `rustup`), gopls and Delve (through `go install`), and for the languages of the files that are open the server to prefer, through npm, uv, pipx, pip, gem, Cargo, `dotnet tool` or Homebrew (see [Other languages](#other-languages)). Programs are found on `PATH` and in the folders these installers use for one user: `~/.local/bin`, `~/.cargo/bin`, `~/go/bin`, `~/.dotnet/tools` and npm's folder on Windows. The MCP tool `toolchain.install` is `system` level, so agents cannot download software unless you raise `--mcp-level`.

## Project state

AIDE keeps per-project state in `.aide/` inside the opened folder:

| File | Contents |
| --- | --- |
| `settings.toml` | Project settings (see Settings) |
| `session.json` | Tool window layout (sides, sizes, which are open), the open tabs with their order and pins, the bookmarks, and how C and C++ projects are built; restored when the folder is opened again |
| `snippets.toml` | Snippets of the project (see Snippets) |
| `breakpoints.json` | Breakpoints with their conditions |
| `run.toml` | Your own run configurations (see Run configurations of your own) |
| `profile/` | What the last profiler run wrote (see Profiler) |
| `flags/` | How a Makefile compiles its files, for clangd (see Building C and C++) |

A language server that exits unexpectedly is started again at once and told about the open files, up to three times; **Restart Language Servers** in Find Action (tool `lsp.restart`) resets that and starts fresh servers for the open files.

## Continuous integration and releases

GitHub Actions, in `.github/workflows`:

- `ci.yml` runs on every push to `main` and on pull requests: `cargo fmt --check` and `cargo clippy -D warnings`, then build and `cargo test --workspace` on Windows, Linux and macOS, where the installer is tried as well with what was built (`bin/check-install.sh`).
- `release.yml` runs when a tag starting with `v` is pushed: it tests and builds the release binary on the three systems and publishes a GitHub release with `aide-<tag>-windows-x86_64.zip`, `aide-<tag>-linux-x86_64.tar.gz` and `aide-<tag>-macos-arm64.tar.gz`.

```
git tag v0.2.0
git push origin v0.2.0
```

## What is not included

- Mouse reports to the programs in a terminal: the mouse selects text there.
- Typing into a program that is debugged with gdb.
- Profiling of tests, of memory, and of a program that already runs.
- Images from the web in rendered Markdown.
- Reviews, comments and merging of pull requests, and issues: their pages are one click away. Checks and pull requests of other hosts than GitHub.
- Typing in the page that compares two files and in the three columns of a merge; **Edit as Text** goes to the editor.
- Editing images, and drawing SVG files.
- Encodings other than UTF-8, UTF-16 and Windows-1252.
- Installing a newer AIDE by itself: it tells about it, and the install command is yours to run.
- Themes of your own.
- Stopping in the middle of an interactive rebase to change a commit (`edit`). The commits of the log are shown as unified text.
- More than two editor panes, and horizontal splits.
- A WASI component model for plugins: plugins are core WebAssembly modules with the ABI above.
- Code lenses sent by the language server (run/debug lenses); the usage counts are AIDE's own.
- Tool windows in their own operating system window; undocked ones float inside the main window.
- Single C++ tests in Makefile projects, and tests whose names are put together by macros of your own.
- Coverage of C built with the Microsoft compiler, which has no report AIDE can read.
- A built-in downloader: missing tools are installed by their own installers (`rustup`, `go install`); LLVM, Go, Rust, CMake and Git themselves come from your package manager.
- Embedded HTML other than `<img>` in the rendered view of Markdown.
- Grammars for the languages highlighted line by line: without a language server there are no errors or structure for them.
- A debugger, a profiler and ▶ beside the tests of languages other than Rust, Go, C and C++. The list of tests runs single ones again once all have run.
- Servers that need more than a command: those of Vue (beside one for TypeScript), Godot (over the network) and PowerShell.
- Server-sent event streams in the MCP server: responses are plain JSON.

Troubleshooting: if debugging fails at once on Windows with `lldb-dap`, LLVM's build needs `python310.dll`; AIDE offers to install Python 3.10 for it (see "When debugging needs a tool").

## License

[MIT](LICENSE).
