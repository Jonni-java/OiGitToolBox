# OiGitToolBox

Git productivity suite for **OpenIDEA** (`v0.1.55+`, API `^1.18`), crafted by SunCall ([suncall.net](https://suncall.net)).

## Highlights

- **Inline Blame & Markdown Hover**: Supports 3 display modes (`current-line`, 0ms `commit-blocks`, and 0ms `all-lines`) with custom colors, blank-line hiding, large-file guard, and Issue linkification.
- **Blame Actions & Commit Diff**: Switch & persist modes directly from the bottom `line-blame` anchored popup menu or run one-click actions (copy commit hash, inspect changed files & diffs, open commit in browser); `Shift+Alt+B` shortcut is also supported.
- **Code Vision**: Optional cached Inlay Hints above declarations showing last modification time and Issue keys.
- **Project View & Status Bar**: Branch, ahead/behind counts, uncommitted changes (`N Δ` / `∅`), HEAD tags, plus dual status bar widgets (`git-status` for sync/branches/remotes and `line-blame` for persistent mode switching & line actions).
- **Auto Fetch & Behind Tracker**: Periodic silent fetch (1–480 min) with startup grace period, repo/remote exclusions, and branch-behind notifications.
- **Commit Message Tools**: Pre-commit regex & Issue validation, 40+ Gitmoji picker, and branch/Issue reference insertion.
- **Branch & Tag Utilities**: Recent Branches switcher (`Shift+Alt+G`), merged/squash/cherry-pick/stale Branch Cleanup, and Push Selected Tags.
- **Remote Repository Links**: Bidirectional file/line/commit links for GitHub, GitLab, Bitbucket, Gitee, Azure Repos, AWS CodeCommit, and custom self-hosted domains, plus first-push Create PR notifications.
- **Pending Changes Check**: Warns on project close if uncommitted changes or unpushed commits remain.
