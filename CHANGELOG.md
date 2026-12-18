# Changelog

## 0.1.9 - 2026-12-18

### Improved

- Choose the branch to check out when several branches point to the selected commit. Show the current branch and remote choices, and offer the existing worktree for an occupied branch.
- Check out newly created branches by default. Toggle **Checkout after creating** with `Ctrl+S` to create a branch without switching.

### Fixed

- Create and check out branches in one Git operation so a blocked checkout preserves uncommitted changes and does not leave a new branch behind.

## 0.1.8 - 2026-11-23

### Added

- Open **Worktrees…** from the command palette to switch checkouts or create a worktree. Each checkout keeps its staged and unstaged changes.
- Choose **Open in worktree…** on a graph branch or commit to open its existing checkout or create a new one. Remote branches can create tracking branches, and commits can open in detached HEAD mode.

## 0.1.7 - 2026-11-20

### Added

- Search commit messages and local or remote branch names. Press `a` after a search to scan all history in the background and jump to a matching commit.
- Press `f` on an eligible graph commit to preview and autosquash staged changes into it.
- Use `--plain-icons` or set `figit.plainIcons` for terminals without a Nerd Font.

### Changed

- In the graph, `p` pulls the checked-out branch and `Shift+P` cherry-picks the selected commit.
- The `u` command is now **Restore from reflog** and previews which branch or commit it will restore.

### Fixed

- Remote branch rename and deletion use the configured upstream ref and protect against concurrent changes. Rename preserves a divergent remote tip, and deletion rollback restores the original remote commit.
- Preserve loaded history across periodic refreshes so searches can reach older commits.
- Fall back to a prerelease installer only after GitHub confirms no stable release exists.

## 0.1.6 - 2026-11-17

### Added

- Toggle full-file context in working-tree, staged, and historical diffs with `C` or the command palette. Preserve original hunk boundaries for partial staging and discarding.
- Show file, hunk, and line selection shortcuts in the diff footer, emphasize the active mode, and expose the context toggle beside the diff title.

### Fixed

- Wrap overflowing branch and tag pills onto continuation rows so tags remain visible when several references point to the same commit. Keep graph scrolling and mouse selection aligned with wrapped rows.

## 0.1.5 - 2026-11-09

### Added

- Choose configured behavior, fast-forward only, rebase, or merge when pulling, without changing Git settings.
- Add command-palette actions to fetch and fast-forward a local branch from its upstream, or reset it to the upstream's latest commit, without checking out inactive branches. Confirm destructive resets and protect branches used by other worktrees.

### Improved

- Load file diffs in the background with a bounded worker that skips intermediate selections and rejects stale results during rapid navigation.
- Render only visible file-list rows and reuse loaded status entries for rename-aware diffs instead of rescanning the repository for each file.
- Preserve the current diff and viewport during refresh, clamp scrolling when content shrinks, and avoid reloading unchanged diffs on periodic checks.
- Keep hunk and line actions consistent after partial staging, unstaging, and discarding.

### Fixed

- Support mouse-wheel navigation in staged, unstaged, and commit file lists, and scroll the graph under the pointer without requiring keyboard focus.
- Preserve coalesced wheel distances and handle horizontal scrolling separately, including in the conflict resolver.
- Stop line and hunk counters blinking on periodic refresh by retaining displayed values until replacements arrive and coalescing counter jobs.
- Ignore counter results from previously selected commits and avoid optional index writes during read-only diff queries.

## 0.1.4 - 2026-11-05

### Added

- Fetch remotes in the background after startup and every two minutes, with configurable timing, quiet failures, pruning, and preserved focus and graph scroll.
- Add command-palette actions to fix up staged changes and immediately autosquash, or autosquash existing fixup commits, with confirmation and conflict recovery.
- Preview conflict choices with `1` (ours), `2` (theirs), `3` (ours then theirs), and `4` (theirs then ours); keep `o`/`t` as aliases.
- Toggle a read-only Base view with `b` and undo applied conflict resolutions with `u`, including after staging. Use `B` to preview restoring the entire file from Base.

### Improved

- Detect staged and committed renames, show both filenames, and count only content edits instead of full deletion and addition. Partial unstaging preserves the rename.
- Use clearer conflict source labels, explain rebase sides, and open the resolver directly when autosquash stops on conflicts.
- Give light-theme branch pills and diff highlights a warmer palette with consistent selection colors and verified text contrast.
- Add a themed screenshot gallery, persistent sun/moon toggle, geometric background, and contact links to the website. Share image assets with the README and generate matching light and dark screenshots.
- Update rustls to 0.23.46.

### Fixed

- Set the upstream after a successful first branch push, including an up-to-date push that repairs missing tracking, while preserving existing upstreams.
- Hide the redundant remote HEAD alias and preserve original reference names so `origin/main` does not appear twice.
- Pin force-with-lease pushes to the remote commit recorded when the push dialog opened, protecting against background fetches changing tracking refs.
- Keep external repository refresh reliable on macOS when filesystem watcher events are missed.
- Render screenshot branch pills as continuous rounded surfaces without clipped caps or seams.

## 0.1.3 - 2026-10-30

### Improved

- Show the installed version in the footer and the available version when an update is found; check for updates at startup and hourly.
- Show aggregate added and removed line counts in staging panels and commit details.
- Preserve syntax highlighting while horizontally scrolling diffs.

## 0.1.2 - 2026-10-30

### Improved

- Check out remote-tracking branches from the graph by creating a local tracking branch.

## 0.1.1 - 2026-10-30

### Improved

- Navigate staged and unstaged hunk selections with `j`/`k` or the arrow keys, and discard individual unstaged hunks or lines from the diff.
- Return focus to the commit graph after completed graph and rebase operations.
- Refresh visible diffs after rapid external saves, including on macOS filesystems that do not reliably deliver native change events.
- Prune deleted remote-tracking branches when fetching.

### Fixed

- Preserve color assertions in PTY tests regardless of the caller's `NO_COLOR` environment.
- Keep file and line selection navigation separate in the contextual command picker.

## 0.1.0 - 2026-10-28

### Highlights

- First stable release, with prebuilt binaries for macOS and Linux on x86-64 and ARM64.
- Browse the commit graph, stage files/hunks/lines, manage branches/tags/stashes and remotes, plan interactive rebases, and resolve conflicts in the aligned three-way view.

### Improved

- Avoid idle redraws; repaint for input, background results, resize, and active operation timers.
- Run commits, rebases, and graph mutations in a serialized background worker, keeping navigation responsive during hooks and signing.
- Derive panel shortcuts and normal keyboard dispatch from the command catalog, retaining existing context-sensitive aliases.
- Organize application state and handlers by feature, with dedicated diff, conflict, graph, terminal, rebase, refresh, and update modules.
- Clarify that commit search covers loaded titles and descriptions, and document supported platforms and release verification.

### Fixed

- Pan ordinary unified and side-by-side diffs by terminal display columns, including partially visible wide glyphs and fixed side-by-side alignment.
- Omit staging commands while a selected commit's diff is still loading.

## 0.1.0-alpha.6 - 2026-10-26

### Improved

- Open a fuzzy command picker with `:` for the focused panel, with commands adapted to the current selection and repository state.
- Prioritize Fetch, Pull, Checkout, and Search in graph shortcuts, and simplify the commit search bar and navigation hints.
- Render only visible conflict rows with cached syntax highlighting, keeping large three-way merges responsive while scrolling.
- Align Ours, Theirs, and Result on one shared row grid, with synchronized scrolling, fixed line-number gutters, and active-conflict highlighting.
- Keep file lists compact during conflict resolution, and clarify conflict previews, confirmation, cancellation, and whole-file Base restoration.

### Fixed

- Jump to the selected conflict when navigating hunks, and consistently clamp keyboard, page, and mouse scrolling while preserving wheel distance.
- Apply horizontal panning to all three conflict panes, including result previews and wide characters.
- Keep local resolver commands available while inspecting historical commits, and focus the resolver when opening a repository with conflicts.
- Preserve preview safety checks for external edits, missing-file deletions, and partially resolved files.

## 0.1.0-alpha.5 - 2026-10-26

### Improved

- Show up to three contextual shortcuts in the focused panel's bottom border, with no additional content rows.
- Toggle panel shortcuts with Shift+H for the current session; hints start visible on each launch.
- Adapt shortcuts to staging, diff selection modes, historical commits, and conflicts, omitting unavailable actions and j/k navigation hints.
- Fit whole shortcut items to narrow panels while preserving right-aligned diff scope and mode labels.
- Simplify the global shortcut bar and document the panel-hint toggle in help.

## 0.1.0-alpha.4 - 2026-10-23

### Fixed

- Automatically fall back to background polling every five seconds when filesystem watcher setup fails, including when Linux file watch limits are reached.
- Catch changes missed during failed watcher setup and continue detecting external file and index changes without overlapping refresh workers or interrupting commit editing.
- Show a concise polling status while keeping refresh and action failures visible.

## 0.1.0-alpha.3 - 2026-10-23

### Improved

- Render the initial screen before registering filesystem watchers, keeping startup responsive in large repositories on Linux.
- Avoid redundant recursive watches and traversal of symlinked directories; refresh once registration completes to catch changes made during setup.
- Use vertical tracking arrows and Nerd Font tag and ahead/behind indicators in branch pills.

### Fixed

- Unreadable branch-pill indicators and text after dimming, with explicit contrasting foreground colors across terminal themes.
- Local changes failing to refresh after external staging and unstaging.
- New untracked directories appearing as a single folder instead of individually selectable files.
- Read-only status checks unnecessarily updating the Git index.
- Watcher setup errors disappearing after successful repository refreshes.

## 0.1.0-alpha.2 - 2026-10-23

### Improved

- Full-width diffs below side-by-side file lists when the graph is hidden; historical commits show Changes and Commit Details above the diff.
- Pane maximization with `z`, reverse focus navigation with Shift+Tab, and contextual shortcut hints.
- Neutral selection backgrounds that preserve colored file-type icons, change counts, graph lanes, and rounded branch pills.
- Light and dark terminal presentation, with bold and underlined selection for `NO_COLOR`.
- File-list readability, repository status headers, and visible commit failures that retain the entered message.
- Startup profiling now measures from process start and prints after the terminal is restored.

### Fixed

- Conflict previews interfering with external editor results, premature writes, and missing-side deletion resolutions.
- Stale diffs after repeated external saves and inconsistent graph/details after external history rewrites.
- Scrolled file-list mouse targeting, popup input isolation, and fixup-selection cancellation.
- Unstaging files before the first commit.
- Unified diff source ordering and cursor positioning in wrapped reword descriptions.
