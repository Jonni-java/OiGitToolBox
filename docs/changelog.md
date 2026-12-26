## 0.2.0

- Branch cleanup preserves names containing a vertical bar and rechecks branch tips after confirmation. It skips changed branches and stops on incomplete records or invalid protection rules.
- Manual and automatic fetch honor remote exclusions. Missing permissions leave the last successful fetch time unchanged.
- File and folder links preserve special characters. Clipboard navigation recognizes secondary remotes, current branch names with slashes and self-hosted service ports.
- Switching remotes or issues discards outdated replies. The browser fallback opens the selected remote.
- Commit diffs handle initial commits, Unicode and whitespace in paths, and both names of a renamed file.
- Fixed stale commit hashes after unsaved edits and improved spacing next to end-of-line comments. Inline blame and Markdown hover details remain available.

- The minimum supported version is OpenIDEA `v0.1.56` (plugin API `^1.19`), matching the WASM component.
- Grouped four editor actions and three Project View actions under the **OiGitToolBox** context submenu. Removed the plugin name prefix from all 21 command titles. Command IDs and categories are unchanged.
- Changed the default for **Show Line Blame Details** from `Shift+Alt+B` to `Shift+Alt+Q` (`Shift+Option+Q` on macOS) to avoid a conflict with backward cycling in OiCamelCase. Custom bindings are preserved. If you assigned B manually, adjust this command in **Settings › Keymap**.
- Fixed remote links and previews in Project View using the current or last edited file. They now use the selected file or folder.
- Fixed Show Line Blame Details becoming disabled when the context menu took focus. The command requires an active text editor and ignores cached locations from closed files.

## 0.1.1

- Added an in-IDE **Remote Preview Modal Dialog** (`remote-preview`) when opening current lines or commits from the status bar or editor menu: supports switching across multiple remotes, copying/opening web URLs, inspecting changed files side-by-side, and fetching public Issue details inline via optional `net:ask` (can be toggled back to direct browser jump in Settings).
- Added built-in **GitCode** (`gitcode.com`) support and automatic host normalization for SSH config aliases (such as GitID's `gitid-github-*`, `gitid-gitee-*`, `gitid-gitcode-*`).
- Fixed status bar Blame menu getting stuck without bottom line actions after file edits or cursor settle, preserved useful diff/remote actions on uncommitted lines, and avoided silent no-op when the editor loses focus on status bar click.
- Automatically linkifies `#123` Issue references in Inline Blame Markdown hover cards for supported repositories even when custom `issueRules` are empty.

## 0.1.0

- Initial release of **OiGitToolBox** for OpenIDEA (`^1.18`, IDE `v0.1.55+`).
- Added Inline Blame with 3 display modes (`current-line`, 0ms `commit-blocks`, 0ms `all-lines`), Markdown hover cards, multi-tier caching, commit diff viewer, and Code Vision inlay hints.
- Added Project View repository status notes, dual Status Bar widgets with an anchored bottom `line-blame` mode/action popup menu (persisted across restarts), a focused `git-status` menu, and project-close pending changes warning.
- Added background Auto Fetch with exclusions and Behind Tracker notifications.
- Added Commit Message validation (`CommitChecks`), Gitmoji picker, and branch/Issue reference insertion.
- Added Recent Branches switcher, Branch Cleanup (merged/squash/cherry-pick/stale), Push Selected Tags, and multi-platform Remote Repository Links with clipboard navigation and Create PR notifications.
