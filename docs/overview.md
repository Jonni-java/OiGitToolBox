# OiGitToolBox

Git productivity suite for **OpenIDEA** (`v0.1.56+`, API `^1.19`), inspired by JetBrains IDEA's GitToolBox.

- **Context menus**. Right-click in the editor or Project View and choose **OiGitToolBox**. Editor links include the current line or selection. Project View links point to the selected file or folder.
- **Inline Blame & Markdown Hover** supports `current-line`, `commit-blocks` and `all-lines`, with custom colors, blank-line hiding, a large-file limit and links to issues from `#123` or custom rules.
- **Blame menu and commit diffs** — Press `Shift+Alt+Q` (`Shift+Option+Q` on macOS) to view blame details for the current line. The `line-blame` status bar button shows the current mode. Click it to change and save the mode, copy the commit hash, inspect changes or open the commit or line in the remote repository.
- **Code Vision**: Optional cached Inlay Hints above declarations showing last modification time and Issue keys.
- **Project View & Status Bar**: Branch, ahead/behind counts, uncommitted changes (`N Δ` / `∅`), HEAD tags, plus a focused `git-status` menu for sync, branches, and remote links.
- **Auto Fetch & Behind Tracker** supports periodic fetch (1–480 min), a startup grace period, repository and remote exclusions, and branch-behind notifications. Fetch requires `vcs.write`. Remote exclusions also require `process:git`. The plugin skips fetch if either required permission is unavailable.
- **Commit Message Tools**: Pre-commit regex & Issue validation, 40+ Gitmoji picker, and branch/Issue reference insertion.
- **Branch & Tag Utilities**: Recent Branches switcher (`Shift+Alt+G`), merged/squash/cherry-pick/stale Branch Cleanup, and Push Selected Tags.
- **Remote Repository Links & In-IDE Preview Dialog**: Bidirectional file/line/commit links for GitHub, GitLab, Bitbucket, Gitee, GitCode, Azure Repos, AWS CodeCommit, and custom self-hosted domains (`Shift+Alt+O`), with automatic normalization for SSH aliases (such as GitID) and URL deduplication. Opens in an **in-IDE Remote Preview Dialog** by default (multi-remote switching, source context highlighting, side-by-side diffs, and inline public `#123` Issue lookup via optional `net:ask`; can be switched back to direct browser jump in Settings), plus first-push Create PR notifications.
- **Pending Changes Check**: Warns on project close if uncommitted changes or unpushed commits remain.

**Author's website**: SunCall — [suncall.net](https://suncall.net)

**Limitations**

This plugin runs only in OpenIDEA. Files exceeding the line limit skip inline blame. In `current-line` mode the annotation can take several hundred milliseconds to appear. The `commit-blocks` and `all-lines` modes draw annotations in advance.
