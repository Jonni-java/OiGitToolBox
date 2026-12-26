# OiGitToolBox

Git productivity suite for **OpenIDEA** (`v0.1.56+`, API `^1.19`), inspired by JetBrains IDEA's GitToolBox.

- **Context menus**. Right-click in the editor or Project View and choose **OiGitToolBox**. Editor links include the current line or selection. Project View links point to the selected file or folder.
- **Inline Blame & Markdown Hover**: Supports 3 display modes (`current-line`, 0ms `commit-blocks`, and 0ms `all-lines`) with custom colors, blank-line hiding, large-file guard, and automatic `#123` / custom-rule Issue linkification.
- **Anchored Bottom Blame Menu & Diff**: The bottom `line-blame` widget shows your current mode, switches & persists modes from an upward popup menu, and runs one-click actions (copy commit hash, inspect changed files & diffs, open commit/line remotely); `Shift+Alt+B` (`Shift+Option+B` on macOS) is also supported.
- **Code Vision**: Optional cached Inlay Hints above declarations showing last modification time and Issue keys.
- **Project View & Status Bar**: Branch, ahead/behind counts, uncommitted changes (`N Δ` / `∅`), HEAD tags, plus a focused `git-status` menu for sync, branches, and remote links.
- **Auto Fetch & Behind Tracker** supports periodic fetch (1–480 min), a startup grace period, repository and remote exclusions, and branch-behind notifications. Fetch requires `vcs.write`. Remote exclusions also require `process:git`. The plugin skips fetch if either required permission is unavailable.
- **Commit Message Tools**: Pre-commit regex & Issue validation, 40+ Gitmoji picker, and branch/Issue reference insertion.
- **Branch & Tag Utilities**: Recent Branches switcher (`Shift+Alt+G`), merged/squash/cherry-pick/stale Branch Cleanup, and Push Selected Tags.
- **Remote Repository Links & In-IDE Preview Dialog**: Bidirectional file/line/commit links for GitHub, GitLab, Bitbucket, Gitee, GitCode, Azure Repos, AWS CodeCommit, and custom self-hosted domains (`Shift+Alt+O`), with automatic normalization for SSH aliases (such as GitID) and URL deduplication. Opens in an **in-IDE Remote Preview Dialog** by default (multi-remote switching, source context highlighting, side-by-side diffs, and inline public `#123` Issue lookup via optional `net:ask`; can be switched back to direct browser jump in Settings), plus first-push Create PR notifications.
- **Pending Changes Check**: Warns on project close if uncommitted changes or unpushed commits remain.

**Author's website**: SunCall — [suncall.net](https://suncall.net)

**Limitations**: OpenIDEA only, not JetBrains IDEA. Files exceeding the configured max line threshold skip inline blame rendering. `current-line` mode follows host caret throttling, whereas `commit-blocks` and `all-lines` provide 0ms caret navigation.
