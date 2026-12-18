# OiGitToolBox

> Git productivity suite for **OpenIDEA** — inspired by JetBrains IDEA's GitToolBox.  
> Author: SunCall (日出来电) · [suncall.net](https://suncall.net) · Apache-2.0

Read this in [简体中文](README-zh.md).

## Features

- **Inline Blame & Hover Details**: Supports 3 display modes (`current-line`, 0ms `commit-blocks`, and 0ms `all-lines`), customizable foreground/background colors, blank-line hiding, large-file threshold, and rich Markdown hover cards with Issue links.
- **Blame Actions & Commit Diff**: Inspect line blame details (`Shift+Alt+B`), or use the bottom `line-blame` anchored popup menu to switch & persist modes or copy commit hash, view changed files & native diffs, and open the commit remotely in one click.
- **Code Vision (Inlay Hints)**: Optional cached last-change hints above classes, structs, and functions.
- **Project View & Status Bar**: Displays current branch, ahead/behind counts (`arrows` / `compact` / `verbose`), uncommitted changes (`N Δ` / `∅`), and HEAD tags; includes a focused `git-status` menu (sync, branches, remote links) and a persistent `line-blame` mode/action menu.
- **Auto Fetch & Behind Tracker**: Silent background `git fetch` on configurable intervals (1–480 min) with startup grace period, repo/remote exclusions, and branch-behind notifications.
- **Commit Message Validation & Helpers**: Regex & required-Issue pre-commit checks (`CommitChecks`), built-in 40+ Gitmoji picker (`unicode` / `markdown`), and branch/Issue reference insertion.
- **Branch & Tag Management**: Recent Branches switcher (`Shift+Alt+G`), Outdated & Merged Branch Cleanup (regular merge, squash-merge, cherry-pick, stale days), and Push Selected Tags.
- **Multi-Platform Remote Links**: Open/copy file, line, selection, or commit URLs on GitHub, GitLab, Bitbucket (Cloud & Server), Gitee, Azure Repos, AWS CodeCommit, and custom domains; jump back to local files from clipboard URLs; Create-PR notification on first push.
- **Safety Checks**: Warns on project close when uncommitted changes or unpushed commits remain.

## Build & Test (Docker)

```sh
docker build -t oi-gittoolbox .
docker run --rm -v "$PWD":/build -w /build oi-gittoolbox cargo test
docker run --rm -v "$PWD":/build -w /build oi-gittoolbox cargo build --release --target wasm32-wasip2
```

Requires OpenIDEA API `^1.18` (IDE `v0.1.55`+).
