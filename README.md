<p align="center">
  <img src="assets/figit.svg" alt="figit logo" width="160">
</p>

# figit

[![Release](https://img.shields.io/github/v/release/agom/figit?color=89b4fa)](https://github.com/agom/figit/releases/latest)
[![CI](https://github.com/agom/figit/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/agom/figit/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/github/license/agom/figit?color=a6e3a1)](LICENSE)
[![GitHub release downloads](https://img.shields.io/github/downloads/agom/figit/total?color=cba6f7)](https://github.com/agom/figit/releases)

## Install

Prebuilt binaries support macOS and Linux on Intel/AMD64 and ARM64. Requires
`git` on `PATH`. A [Nerd Font](https://www.nerdfonts.com/) is recommended for
file and branch icons. Windows is not currently a supported release target.

```sh
curl -sSfL https://figit.dev/install | sh
```

Or install from source:

```sh
cargo install --git https://github.com/agom/figit.git
```

Press `U` to check for or install an update, then restart.
Source and package-manager installations use their own update mechanism.

## Overview

A visual Git workspace for your terminal.

`figit` renders a multi-lane DAG (merge topology, branch colors, refs) and puts
useful workflows on top of it: file/hunk/line staging, commit/amend/fixup,
branch and tag actions, fetch/pull/push, stash management, interactive rebase,
and conflict resolution.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="assets/screenshot-light.png">
    <img src="assets/screenshot.png" alt="figit showing a repository with staged and unstaged changes" width="880">
  </picture>
</p>

Inspecting a commit shows its details and syntax-highlighted diff:

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="assets/screenshot-commit-light.png">
    <img src="assets/screenshot-commit.png" alt="figit showing a commit's details and diff" width="880">
  </picture>
</p>

Resolve merge conflicts with an aligned Ours / Theirs / Result view. The active
conflict is highlighted; `[`/`]` jumps between conflicts. With the resolver
focused, `1`/`2` previews that conflict’s Ours/Theirs version and `3`/`4` combines
both versions in either order. `Enter` confirms and `Esc` cancels the preview.
`b` toggles a read-only Base view; `B` previews restoring the **entire file** from Base. Use `e` for an
external editor or `:` for resolver commands. Arrow keys, mouse scrolling, and
Page Up/Down keep all three panes synchronized; `z` maximizes the resolver.

The file lists stay compact while resolving conflicts:

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="assets/screenshot-conflict-light.png">
    <img src="assets/screenshot-conflict.png" alt="figit resolving a merge conflict with a three-way view" width="880">
  </picture>
</p>

Plan an interactive rebase — reorder, reword, squash, fixup, or drop:

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="assets/screenshot-rebase-light.png">
    <img src="assets/screenshot-rebase.png" alt="figit planning an interactive rebase" width="880">
  </picture>
</p>

Manage stashes without leaving the app:

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="assets/screenshot-stash-light.png">
    <img src="assets/screenshot-stash.png" alt="figit's stash manager" width="880">
  </picture>
</p>

## Usage

```sh
figit [PATH]        # open PATH (defaults to the current directory)
figit --help
figit --version
```

### Creating and checking out branches

Select a commit in the graph and press `b` to create a branch. **Checkout after
creating** is enabled by default; press `Ctrl+S` in the dialog to toggle it.

Press `Enter` on a commit to check out a branch. When several branches point
to that commit, use the arrows to choose a branch and `Enter` to switch. Remote
choices create a local tracking branch; branches already checked out in another
worktree open the worktree picker. Press `Esc` to cancel.

### Worktrees

Open `:` and choose **Worktrees…** to switch between checkouts. The picker
shows the branch (or detached commit), directory, and current checkout.
Use the arrows and `Enter` to open a worktree. Each checkout keeps its own
index and working files. Press `n` to create a worktree from the current HEAD.

From a selected graph row, **Open in worktree…** uses its local branch, remote
branch, or commit. If the branch already has another checkout, the picker opens
with that directory selected. Otherwise review the source and suggested sibling
directory. For a commit, enter a new branch name or leave it empty for detached
HEAD. For a remote branch, the suggested new branch tracks the remote.
Use `Tab` to change fields, `Ctrl+U` to clear the active field, `Enter` to
create and open, and `Esc` to cancel. Relative paths start at the current
worktree root. Worktree removal remains available through Git.

### Background fetching

After the first screen is displayed, figit fetches configured remotes in the
background and repeats every two minutes. It prunes deleted remote branches,
respects `remote.<name>.skipFetchAll`, and preserves panel focus and graph scroll.
Background fetch never prompts for credentials; failures appear in the footer,
with details in `: Background fetch status`. Manual Fetch remains available.

```sh
git config figit.fetchInterval 300  # seconds; minimum 10, 0 disables
git config figit.autoFetch false    # disable background fetching
```

Settings take effect on the next scheduled check, or on restart if fetching was
disabled. `FIGIT_AUTO_FETCH=0 figit` disables it for one session. Foreground Git
operations cancel a running background fetch before taking over. Force-with-lease
pushes use the remote commit recorded when the push dialog opened.

### Fixup and autosquash

Stage the correction and stage or stash any remaining tracked changes. Highlight
a non-merge commit on the current branch and press `f` to preview folding the
staged changes into that commit. From the graph, `:` also offers **Fixup and autosquash staged changes…** and
**Autosquash existing fixup commits…**. Select a target on the current branch;
confirmation shows the target, affected commit count, staged file count, and
whether the history is published. Autosquash preserves merges and stops in the
normal conflict workflow if necessary. Resolve and continue, or abort; a newly
created fixup commit is retained when the rebase is aborted.

### Pulling and updating branches

Select the checked-out branch in the graph and press `p` to choose a pull strategy:
your configured Git behavior, fast-forward only, rebase, or merge. The choice
applies to this pull without changing your Git configuration. If Git reports
divergent histories, choose rebase to replay local commits or merge to combine
both histories. Resolve any conflicts with the normal conflict workflow.

For any local branch in the graph, press `:` and search for:

- **Update branch from upstream…** — fetch and fast-forward the branch. Stops
  if updating would discard local commits. An inactive branch is updated without
  checking it out or changing your current files or index.
- **Reset branch to upstream…** — fetch and move the branch to its upstream's
  latest commit, discarding local-only commits. Requires confirmation, with
  Cancel selected initially. Resetting the checked-out branch also discards
  staged and unstaged changes; untracked files obstructing checkout may be removed.

These commands require a configured upstream and refuse to update a branch
checked out in another worktree. A branch or checkout changed while the command
was pending requires a fresh confirmation.

## Key map

### General

The mouse wheel scrolls the panel under the pointer. In the staged, unstaged,
and commit file lists, it moves the file selection and updates the diff.

| Key | Action |
| --- | --- |
| `Tab` / `Shift+Tab` | Focus the next / previous panel |
| `g` | Toggle the graph pane |
| `z` | Maximize / restore the focused panel |
| `j` / `k` (or `↑` / `↓`) | Move the selection / scroll |
| `/` | Search commit messages and local or remote branch names: type a query, `Enter` runs it, `↑`/`↓` jump to a match, `Esc` closes |
| `u` | Restore from reflog: pick an entry (`↑`/`↓`, then `Enter` restores) |
| `U` | Check for or install an update |
| `:` | Fuzzy-find commands for the focused panel |
| `Shift+H` | Show / hide shortcuts in the focused panel’s bottom border |
| `?` | Toggle the in-app key map |
| `q` | Quit |
| `Esc` | Close the active overlay |

The focused panel shows compact shortcuts in its bottom border. The graph
shows `p` for Pull on the checked-out branch and `P` for Cherry-pick on other
commit rows, alongside Fetch, Checkout, and Search when available. Other panels show up to three relevant shortcuts.
Hints adapt to the selected file and diff mode, and fit without wrapping in narrow
panels. Press `Shift+H` to hide or show them for the current session; hints start
visible on each launch. Press `?` for the full key map.

Search is case-insensitive and treats the query as literal text. A branch name
matches its tip commit. For example, searching `origin/feature` finds matching
remote-tracking branches, and a commit appears only once even if several names
or its message match. Press `Enter` to search loaded rows and `a` to search all
history with Git in the background. Arrow keys jump between results. Figit loads
older graph pages only as needed to reach the selected commit; `Esc` closes search.

Press `:` to open commands above the focused panel’s bottom border. Type to
fuzzy-filter command names, use `↑`/`↓` to select, `Enter` to run, and `Esc` to
close. Commands depend on the current panel and selection. Existing confirmation
dialogs still apply. Printable keys, including `j`/`k`, enter text in the picker.

External repository changes refresh automatically. If filesystem watching is
unavailable (for example, Linux watch limits are reached), Figit falls back to
background polling every five seconds.

### Graph

| Key | Action |
| --- | --- |
| `Enter` | Check out the selected ref / commit |
| `c` | Checkout |
| `b` / `t` | Create branch / tag (the tag popup can push the tag with `Ctrl-P`) |
| `r` | Reset (soft, mixed, hard) |
| `n` / `d` | Rename branch / delete branch or tag (←/→ picks the target; `r` also deletes remotely) |
| `p` | Pull the selected checked-out branch |
| `f` | Fixup and autosquash staged changes into the selected commit |
| `P` | Cherry-pick the selected commit onto the checked-out branch |
| `x` | Revert commit |
| `w` / `e` | Reword / edit commit (edit pauses an interactive rebase) |
| `i` | Interactive rebase plan |
| `R` | Rebase the checked-out branch onto the selected commit or ref |
| `F` | Fetch |
| `+` | Push the selected branch, or the selected tag when the commit has no branch |

In the rename dialog, `Ctrl+R` includes the upstream branch. In the delete
dialog, `r` includes the remote target. Check the displayed upstream name
before confirming. Remote rename preserves the upstream commit even when the
local branch is ahead or behind, and requires an unused destination name.

`u` opens **Restore from reflog**. The selected entry previews a checkout or
a soft reset. A soft reset moves the current branch while keeping the index
and working files; changes relative to the restored commit appear staged.
The reflog cannot recover discarded uncommitted file contents.

Local branches whose configured upstream no longer exists are marked with `✗`.

### Staging and diff

Hide the graph with `g` for a full-width diff below side-by-side Unstaged and
Staged lists. When inspecting a commit, Changes and Commit Details occupy the
top row. Empty lists shrink without moving the diff boundary; `Tab` follows
these panels from left to right, then moves to the diff. Use `z` to maximize
any focused panel. Selection, diff mode, and scroll position carry across layouts
(scroll is clamped when the visible area grows).

The header shows the repository, branch, and working-tree state. Contextual keys
appear along the bottom; `?` opens the full shortcut reference. Colors adapt to
the terminal background. Focused graph and file selections use a subtle neutral background,
preserving icon and change-count colors. With `NO_COLOR`, the active filename or
commit subject is bold and underlined; inactive selections remain bold.

File and branch icons use a [Nerd Font](https://www.nerdfonts.com/). For a standard
terminal font, run `figit --plain-icons [PATH]` or set `git config --global figit.plainIcons true`.
Omit `--global` for a single repository. Plain mode omits file icons and uses
text indicators such as `HEAD`, `tag`, `gone`, and `+2 -1` for ahead/behind counts.

| Key | Action |
| --- | --- |
| `Space` | Stage/unstage the selected file, hunk, or line |
| `f` / `h` / `l` | File / hunk / line mode |
| `F` | Apply the whole file |
| `x` | Discard unstaged changes |
| `s` | Stash manager |
| `c` / `a` | Commit / amend |
| `v` | Toggle unified and side-by-side diffs |
| `[` / `]` | Previous / next hunk |
| `j` / `k` | Previous / next changed line in line mode |
| `←` / `→` | Pan the diff horizontally |
| `L` | Load the full diff when a large diff was truncated |

In file mode, `f` from staging starts fixup target selection; `Enter` confirms
the selected commit and `Esc` cancels back to staging.

### Conflict resolver

| Key | Action |
| --- | --- |
| `1` / `2` | Preview Ours / Theirs for the selected conflict (or whole file when no text conflict exists) |
| `3` / `4` | Preview Ours + Theirs / Theirs + Ours for the selected text conflict |
| `b` | Toggle a read-only Base view |
| `B` | Preview restoring the entire file from Base |
| `u` | Undo the last applied resolution, including a staged resolution |
| `e` | Open the file in `$VISUAL` / `$EDITOR` |
| `Enter` | Confirm the previewed result (including deletion when the chosen side has no file) |
| `Esc` | Cancel the preview without changing the file |
| `[` / `]`, `h` / `l` | Switch hunk, pan |

### Stash manager (`s`)

| Key | Action |
| --- | --- |
| `↑` / `↓` | Select a stash |
| `u` | Include untracked files |
| `s` | Save a new stash |
| `a` | Apply the selected stash |
| `p` | Pop the selected stash |
| `d` | Drop the selected stash |
| `Esc` / `q` | Close |

While saving, type a message and press `Enter` (`Tab` toggles untracked, `Esc`
cancels); dropping asks to confirm with `y` or `Enter`.

### Rebase

| Key | Action |
| --- | --- |
| `↑` / `↓` | Move between commits |
| `Alt`+`↑` / `Alt`+`↓` | Reorder the selected commit |
| `←` / `→` or `Space` | Cycle the action |
| `p` / `w` / `e` / `s` / `f` / `d` | pick / reword / edit / squash / fixup / drop |
| `Enter` | Run the plan |
| `Ctrl+C` | Continue a paused rebase |
| `Ctrl+A` | Abort a paused rebase |
| `c` | Replace the edited commit while paused |

## License

MIT
