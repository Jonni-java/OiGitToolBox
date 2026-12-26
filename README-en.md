# OiGitToolBox Help

> Made by SunCall · Website: [suncall.net](https://suncall.net)

OiGitToolBox is an all-in-one Git productivity suite for **OpenIDEA** (inspired by JetBrains IDEA's GitToolBox). It combines line-level Inline Blame, Markdown Hover cards, Code Vision hints, Project View and Status Bar indicators with an anchored bottom popup menu, silent Auto Fetch, Behind Tracker, Commit checks & Gitmoji, Branch Cleanup, Tag Push, bidirectional multi-platform remote links, and project-close safety warnings.

- Made by: SunCall
- Website: [suncall.net](https://suncall.net)
- Source: [github.com/Jonni-java/OiGitToolBox](https://github.com/Jonni-java/OiGitToolBox)
- Mirror (Gitee): [gitee.com/jonniyang/OiGitToolBox](https://gitee.com/jonniyang/OiGitToolBox.git)
- Mirror (GitCode): [gitcode.com/J_onni/OiGitToolBox](https://gitcode.com/J_onni/OiGitToolBox.git)
- License: Apache-2.0
- Version: 0.2.0
- Compatibility: OpenIDEA `v0.1.56+` (Plugin API `^1.19`)
- Platform: OpenIDEA only — not for JetBrains IDEA

## 1. What it solves

Inspecting commit history and managing daily Git tasks often requires switching between tool windows, terminals, and browser tabs. OiGitToolBox brings line attribution, commit diffs, issue links, branch hygiene, commit message checks, and remote code navigation directly inside OpenIDEA — out of the box.

## 2. Features

### 2.1 Inline Blame, Markdown Hover & Code Vision

- **Three display modes (persisted & switchable from the bottom bar)**:
  - `commit-blocks` shows the first line of each consecutive commit block when you open a file.
  - `all-lines` shows blame on each non-blank line when you open a file.
  - `current-line` (**Active line only**): Follows only the active caret line for a minimal editor look.
  - One click in the bottom menu can also turn inline annotations **Off** while keeping the Status Bar blame widget active.
- **Formatting & appearance**: Configurable author style (Full / First / Last / Initials), date format (Relative / ISO / Datetime / Hidden), commit subject toggle, blank-line hiding, large-file threshold guard, and custom hex foreground/background colors (`#rrggbb` / `#rrggbbaa`).
- **Markdown Hover cards**: Hover any blamed line for full commit subject, body, short hash, author email, timestamps, clickable Issue links, and a **View Commit in Remote** link.
- **Code Vision (Inlay Hints)**: Optional cached last-modification hints above classes, structs, and functions.

### 2.2 Project View & Dual Status Bar Widgets

- **Project View annotations**: Displays `branch · ↑ahead ↓behind · N Δ / ∅ · 🏷 HEAD Tag` next to repository roots (`arrows`, `compact`, or `verbose` style).
- **Bottom `line-blame` anchored popup menu**: Always displays the current line's blame summary together with the active mode badge (e.g. `👤 Jonni · 2d ago · Blocks 0ms`). Clicking opens a menu anchored above the bottom bar:
  - Top section: radio selection for `Commit Blocks (0ms)`, `All Lines (0ms)`, `Current Line`, or `Off (Hide Inline)`, persisted across IDE restarts.
  - Bottom section (when on a committed line): one-click **Copy Commit Hash**, **Show Commit Changes**, **Open Commit in Remote**, and **Open Current Line in Remote**.
- **Bottom `git-status` menu**: Focused repository menu for Fetch Now, Pause/Resume Auto Fetch, Check Pending Changes, Switch Recent Branch, Cleanup Branches, Push Selected Tags, and Remote Repository Links.

### 2.3 Auto Fetch & Behind Tracker

- Silent background fetch on configurable intervals (1–480 min) with startup grace period, excluded repo roots, and excluded remote names.
- Both automatic and manual fetch require `vcs.write`. Remote exclusions also require `process:git` to fetch only the allowed remotes. Missing permissions or an empty list of eligible remotes skip the fetch and leave the last success time unchanged.
- Notifies you when the current branch falls behind remote (`behind` count increases), with a quick refresh button.

### 2.4 Commit Checks, Gitmoji & Branch/Issue References

- **Commit validation (`CommitChecks`)**: Enforce a custom commit message regex and optional required Issue reference before committing.
- **Commit toolbar helpers**: Insert 40+ standard Gitmoji (`unicode` or `markdown`) and extract Issue/branch references directly from the active branch name.
- **Issue rules**: Multiple `{ pattern, urlTemplate }` rules with a **Test Issue Rules** button directly inside Settings.

### 2.5 Recent Branches, Branch Cleanup & Push Tags

- **Recent Branches switcher**: Persists recently used local branches per repository for quick switching.
- **Branch Cleanup**: Detects regular-merged, squash-merged, cherry-pick-merged, and stale branches with configurable age threshold, base branch, and regex protection rules (`^main$`, `^master$`, `^develop$`, `^release/.*`).
- **Push Selected Tags**: Pick and push merged tags on the current branch to a chosen remote.

### 2.6 Multi-Platform Remote Links & Create PR

- Supports **GitHub**, **GitLab** (including self-hosted), **Bitbucket** (Cloud & Server), **Gitee**, **Azure Repos**, **AWS CodeCommit**, and custom host mappings.
- **Bidirectional navigation**: Open or copy file/line/selection/commit links; parse a remote code URL from your clipboard and jump straight to the matching local file and line.
- **First Push PR notification**: Offers a one-click **Create Pull Request** action when a local branch first gains an upstream.

### 2.7 Safety Checks

- Warns on project close if uncommitted files or unpushed commits remain.

## 3. Installation

Any of these:

1. **Marketplace**: Settings › Plugins › Marketplace, search for **OiGitToolBox**, install and review requested capabilities.
2. **Package file**: Settings › Plugins gear menu → Install Plugin from Package File…, pick `suncall.oi.gittoolbox-0.2.0.oiplugin`.
3. **Local folder**: Settings › Plugins gear menu → Install Plugin from Disk…, pick the project folder containing `plugin.toml` (an unsigned folder shows a warning).

Requires OpenIDEA `v0.1.56` or newer (Plugin API `^1.19`).

## 4. Usage

### 4.1 Shortcuts

| Action | Windows / Linux | macOS | Find Action |
|---|---|---|---|
| Show Line Blame Details | `Shift+Alt+Q` | `Shift+Option+Q` | `Show Line Blame Details` |
| Switch Recent Branch | `Shift+Alt+G` | `Shift+Option+G` | `Switch Recent Branch` |
| Open in Remote Repository | `Shift+Alt+O` | `Shift+Option+O` | `Open in Remote Repository` |

**Upgrading to 0.2.0** — Show Line Blame Details moves from `Shift+Alt+B` to `Shift+Alt+Q`, leaving B free for OiCamelCase to cycle backward. The new default applies automatically. If you assigned B manually, search for `OiGitToolBox` in **Settings › Keymap**, remove only the B shortcut from **Show Line Blame Details** and add Q. To discard all custom shortcuts for that command, right-click it and choose **Reset Shortcuts**. Use Option for Alt on macOS.

Built-in shortcuts and personal bindings take priority. If a shortcut is taken, choose another in Keymap or use Find Action (macOS `⌘⇧A`, Windows/Linux `Ctrl+Shift+A`) to run any of the 21 commands.

### 4.2 Context menus

- Right-click in the editor and choose **OiGitToolBox** to view line blame details, inspect commit changes, or open or copy a remote link. Line blame details require an active text editor.
- Right-click a file or folder in Project View and choose **OiGitToolBox** to open or copy its remote link or run Fetch Now. File links refer to the whole file without a line number.

### 4.3 Settings Pages

Open **Settings › Plugins › OiGitToolBox** (supports **Global** and **This project** overrides) for 5 organized configuration pages:

- **General**: Master switch, Project View styles, Status Bar toggles, project-close warning.
- **Blame & Code Vision**: Inline Blame mode, blank-line hiding, max-line limit, author/date format, hex colors, Code Vision.
- **Auto Fetch & Behind**: Interval, startup grace period, repo/remote exclusions, Behind Tracker.
- **Commit & Issue**: Regex/Issue commit checks, Gitmoji format, Issue navigation rules + `Test Issue Rules`.
- **Branches & Remotes**: Recent branches limit, Branch Cleanup rules, Create PR notifications, custom hosting mappings.

> Display mode changes made from the bottom Status Bar menu are persisted in plugin storage. Modifying `Inline blame display mode` or `Show inline blame in editor` in Settings overrides the menu state.

## 5. Capabilities & Graceful Degradation

| Capability | Requirement | Risk | Purpose & Fallback |
|---|---|---|---|
| `project.read` / `editor.read` / `vcs.read` / `events` / `storage` | Required | Low | Read project/editor state, VCS blame/status, handle events, and persist preferences |
| `vcs.write` | Optional | Medium | Background Auto Fetch & Fetch Now; safely skipped with guidance if denied |
| `clipboard` / `clipboard.read` | Optional | Medium | Copy/read URLs and commit hashes; falls back to an input prompt if denied |
| `process:git` | Optional | High | Run Git for filtered fetch, branch switching and cleanup, tag pushes, HEAD tags and commit diffs |
| `net:ask` | Optional | Medium | Request access to the selected service when you click an issue. If denied, you can open the selected remote in your browser |

## 6. Known Limitations

- OpenIDEA only — not for JetBrains IDEA.
- In `current-line` mode, host event scheduling and rendering can delay the annotation by several hundred milliseconds. In the other two modes, `0ms` in the menu means moving the caret reuses annotations drawn when the file opened.
- Files exceeding the line threshold (default `5000`) skip inline blame rendering; pre-populated rendering is capped at `10,000` decorations per file.
- Open **Settings › Plugins › OiGitToolBox** to configure the plugin. The status bar has no settings shortcut.

## 7. Troubleshooting

| Symptom | What to do |
|---|---|
| Not visible in marketplace | Confirm IDE supports API `^1.19` (`v0.1.56+`); click **Rescan Plugins** in the Plugins gear menu |
| Delay when moving the caret | Choose **Commit Blocks** or **All Lines** in the `line-blame` menu to see annotations before moving the caret |
| Branch/tag action asks for permission | Grant `process:git` (and `vcs.write` for Auto Fetch) in **Settings › Plugins › OiGitToolBox** |
| Clipboard URL navigation misses file | Verify the remote URL host/path matches a remote configured in the open repository |
| Local updates not picked up | Re-select the folder with **Install Plugin from Disk…**, or run **Reload Plugins** if linked |

Logs: **Help › Show Log in Finder / Explorer / Files** (prefix: `suncall.oi.gittoolbox`).

## 8. Feedback & License

- Issues & suggestions: [github.com/Jonni-java/OiGitToolBox/issues](https://github.com/Jonni-java/OiGitToolBox/issues)
- Author's website: [suncall.net](https://suncall.net)
- Licensed under Apache-2.0 — see `LICENSE` at the repository root.
