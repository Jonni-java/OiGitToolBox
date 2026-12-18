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
