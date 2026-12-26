//! 最近分支快速切换、过期/已合并分支清理（Regular/Squash/Cherry-pick）、推送当前分支指定标签。

use std::collections::HashSet;

use openidea_plugin::{host, Error, Invocation, NotificationLevel, PickItem, Project};
use regex::Regex;

use crate::config::{tr, Config};
use crate::git_cli::{notify_git_cli_error, run_git_in_repo};
use crate::time_fmt::now_unix_secs;

const RECENT_BRANCHES_PREFIX: &str = "recent_branches.";

/// 记录最近切换/访问的分支，按时间倒序持久化在 `storage` 中。
pub fn record_recent_branch(repo_root: &str, branch: &str, limit: usize) {
    let branch = branch.trim();
    if repo_root.is_empty() || branch.is_empty() {
        return;
    }
    let key = format!("{RECENT_BRANCHES_PREFIX}{repo_root}");
    let mut list: Vec<String> = host::storage::get(&key)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();

    if list.first().map(String::as_str) == Some(branch) {
        return;
    }
    list.retain(|b| b != branch);
    list.insert(0, branch.to_string());
    list.truncate(limit.max(1));

    if let Ok(json) = serde_json::to_string(&list) {
        let _ = host::storage::set(&key, &json);
    }
}

pub fn load_recent_branches(repo_root: &str) -> Vec<String> {
    let key = format!("{RECENT_BRANCHES_PREFIX}{repo_root}");
    host::storage::get(&key)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// 命令：`recent-branches`（切换最近使用过的本地分支）。
pub fn switch_recent_branch_command(
    ctx: &Invocation,
    cfg: &Config,
    zh: bool,
) -> Result<(), Error> {
    let Some(project) = ctx.project() else {
        return Ok(());
    };
    let Ok(Some(st)) = project.vcs_status() else {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "当前项目未关联 Git 仓库", "No Git repository found"),
        );
        return Ok(());
    };

    let mut recent = load_recent_branches(&st.root);
    if let Some(cur) = st.branch.as_deref() {
        recent.retain(|b| b != cur);
    }

    // 如果历史记录为空，尝试用 git 分支最近提交时间补齐候选
    if recent.is_empty()
        && let Ok(out) = run_git_in_repo(
            &project,
            &st.root,
            &[
                "for-each-ref",
                "--sort=-committerdate",
                "--format=%(refname:short)",
                "refs/heads/",
            ],
        )
    {
        for line in out.lines().map(str::trim).filter(|s| !s.is_empty()) {
            if Some(line) != st.branch.as_deref() {
                recent.push(line.to_string());
            }
            if recent.len() >= cfg.recent_branches_limit {
                break;
            }
        }
    }

    if recent.is_empty() {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "暂无可切换的其他最近分支", "No other recent branches available"),
        );
        return Ok(());
    }

    let items: Vec<PickItem> = recent
        .into_iter()
        .map(|b| PickItem::new(&b, &b))
        .collect();
    let Some(chosen) = host::pick(
        tr(zh, "切换到最近分支", "Switch to Recent Branch"),
        &items,
    )? else {
        return Ok(());
    };

    match run_git_in_repo(&project, &st.root, &["checkout", &chosen]) {
        Ok(_) => {
            record_recent_branch(&st.root, &chosen, cfg.recent_branches_limit);
            host::notify(
                NotificationLevel::Info,
                "OiGitToolBox",
                &format!("{}: {chosen}", tr(zh, "已切换到分支", "Switched to branch")),
            );
        }
        Err(err) => notify_git_cli_error(&err, zh),
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CleanupReason {
    Merged,
    Squashed,
    CherryPicked,
    StaleDays(u64),
}

impl CleanupReason {
    pub fn label(&self, zh: bool) -> String {
        match self {
            Self::Merged => tr(zh, "已合并", "merged").into(),
            Self::Squashed => tr(zh, "已 Squash 合并", "squash-merged").into(),
            Self::CherryPicked => tr(zh, "已 Cherry-pick 合并", "cherry-picked").into(),
            Self::StaleDays(d) => {
                if zh {
                    format!("已过期 {d} 天")
                } else {
                    format!("stale {d}d")
                }
            }
        }
    }

    pub fn needs_force(&self) -> bool {
        !matches!(self, Self::Merged)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanupCandidate {
    pub branch: String,
    pub reason: CleanupReason,
}

/// 保留扫描时的提交号，用于在用户确认后识别被更新或重建的同名分支。
#[derive(Debug, PartialEq, Eq)]
struct LocalBranch {
    name: String,
    committed_at: i64,
    tip: String,
}

/// 命令：`branch-cleanup`（检测并交互清理已合并、Squash、Cherry-pick 与过期本地分支）。
pub fn branch_cleanup_command(ctx: &Invocation, cfg: &Config, zh: bool) -> Result<(), Error> {
    let Some(project) = ctx.project() else {
        return Ok(());
    };
    let Ok(Some(st)) = project.vcs_status() else {
        return Ok(());
    };

    let task = host::begin_task(
        tr(zh, "OiGitToolBox: 正在扫描可清理分支...", "OiGitToolBox: Scanning branches..."),
        true,
    );

    let refs_raw = match run_git_in_repo(
        &project,
        &st.root,
        &[
            "for-each-ref",
            "--format=%(refname:strip=2)%09%(committerdate:unix)%09%(objectname)",
            "refs/heads/",
        ],
    ) {
        Ok(out) => out,
        Err(err) => {
            notify_git_cli_error(&err, zh);
            return Ok(());
        }
    };

    let Some(local_branches) = parse_for_each_ref(&refs_raw) else {
        host::notify(
            NotificationLevel::Warning,
            "OiGitToolBox",
            tr(
                zh,
                "分支记录不完整，已停止清理",
                "Incomplete branch data. Cleanup stopped.",
            ),
        );
        return Ok(());
    };
    let base_branch = resolve_base_branch(&cfg.branch_cleanup_base_branch, &local_branches)
        .or_else(|| st.branch.clone());
    // 短名称可能优先解析到同名标签。显式指定本地分支，并保留合法的 Unicode 空白。
    let base_ref = base_branch
        .as_ref()
        .map_or_else(|| "HEAD".into(), |name| format!("refs/heads/{name}"));
    let merged_set = match run_git_in_repo(
        &project,
        &st.root,
        &[
            "branch",
            "--merged",
            &base_ref,
            "--format=%(refname:strip=2)",
        ],
    ) {
        Ok(out) => out.lines().map(str::to_owned).collect::<HashSet<_>>(),
        Err(err) => {
            notify_git_cli_error(&err, zh);
            return Ok(());
        }
    };

    let now = now_unix_secs();
    let stale_threshold_secs = (cfg.branch_cleanup_stale_days * 86_400) as i64;
    let exclusions = compile_exclusion_regexes(&cfg.branch_cleanup_exclusions);
    if exclusions.len()
        != cfg
            .branch_cleanup_exclusions
            .iter()
            .filter(|p| !p.trim().is_empty())
            .count()
    {
        host::notify(
            NotificationLevel::Warning,
            "OiGitToolBox",
            tr(
                zh,
                "分支保护正则无效，已停止清理",
                "Invalid protected branch regex. Cleanup stopped.",
            ),
        );
        return Ok(());
    }

    let mut candidates: Vec<CleanupCandidate> = Vec::new();
    for (idx, snapshot) in local_branches.iter().enumerate() {
        let branch = &snapshot.name;
        if task.is_cancelled() {
            return Ok(());
        }
        task.report(idx as u32, Some(local_branches.len() as u32), Some(branch));

        if Some(branch.as_str()) == st.branch.as_deref()
            || Some(branch) == base_branch.as_ref()
            || is_protected_branch(branch, &exclusions)
        {
            continue;
        }

        if merged_set.contains(branch) {
            candidates.push(CleanupCandidate {
                branch: branch.clone(),
                reason: CleanupReason::Merged,
            });
            continue;
        }

        let reference = format!("refs/heads/{branch}");
        if is_squash_merged(&project, &st.root, &base_ref, &reference) {
            candidates.push(CleanupCandidate {
                branch: branch.clone(),
                reason: CleanupReason::Squashed,
            });
            continue;
        }

        if is_cherry_picked(&project, &st.root, &base_ref, &reference) {
            candidates.push(CleanupCandidate {
                branch: branch.clone(),
                reason: CleanupReason::CherryPicked,
            });
            continue;
        }

        let age = now.saturating_sub(snapshot.committed_at);
        if age >= stale_threshold_secs {
            candidates.push(CleanupCandidate {
                branch: branch.clone(),
                reason: CleanupReason::StaleDays((age / 86_400) as u64),
            });
        }
    }
    drop(task);

    if candidates.is_empty() {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "未发现可清理的已合并或过期分支", "No merged or stale branches found to clean up"),
        );
        return Ok(());
    }

    let items: Vec<PickItem> = candidates
        .iter()
        .map(|c| PickItem::new(&c.branch, &c.branch).description(&c.reason.label(zh)))
        .collect();
    let Some(selected) = host::pick_many(
        tr(zh, "勾选要删除的本地分支", "Select Local Branches to Delete"),
        &items,
    )? else {
        return Ok(());
    };
    if selected.is_empty() {
        return Ok(());
    }

    let confirm_body = if zh {
        format!(
            "确认删除以下 {} 个本地分支？此操作不可撤销：\n{}",
            selected.len(),
            selected.join(", ")
        )
    } else {
        format!(
            "Delete {} local branch(es)? This cannot be undone:\n{}",
            selected.len(),
            selected.join(", ")
        )
    };
    if !host::confirm(tr(zh, "确认清理分支", "Confirm Branch Cleanup"), &confirm_body)? {
        return Ok(());
    }

    let mut deleted = 0usize;
    let mut errors = Vec::new();
    for branch in selected {
        let Some(candidate) = candidates.iter().find(|c| c.branch == branch) else {
            continue;
        };
        let Some(snapshot) = local_branches.iter().find(|b| b.name == branch) else {
            continue;
        };
        // 选择和二次确认期间可能有新的提交，不能把旧的合并/过期判断用于新分支头。
        let reference = format!("refs/heads/{branch}");
        match run_git_in_repo(&project, &st.root, &["rev-parse", "--verify", &reference]) {
            Ok(tip) if tip.trim() == snapshot.tip => {}
            Ok(_) => {
                errors.push(format!(
                    "{branch}: {}",
                    tr(zh, "分支已更新，已跳过", "Branch changed, skipped")
                ));
                continue;
            }
            Err(err) => {
                errors.push(format!("{branch}: {}", err.to_user_message(zh)));
                continue;
            }
        }
        let flag = if candidate.reason.needs_force() {
            "-D"
        } else {
            "-d"
        };
        match run_git_in_repo(&project, &st.root, &["branch", flag, &branch]) {
            Ok(_) => deleted += 1,
            Err(err) => errors.push(format!("{branch}: {}", err.to_user_message(zh))),
        }
    }

    if errors.is_empty() {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            &if zh {
                format!("已成功删除 {deleted} 个分支。")
            } else {
                format!("Deleted {deleted} branch(es).")
            },
        );
    } else {
        host::notify(
            NotificationLevel::Warning,
            "OiGitToolBox",
            &format!(
                "{}: {deleted}, {}: {}",
                tr(zh, "已删除", "Deleted"),
                tr(zh, "失败", "Failed"),
                errors.join("; ")
            ),
        );
    }
    Ok(())
}

/// 命令：`push-selected-tags`（按需推送当前分支包含的 Git Tags）。
pub fn push_selected_tags_command(ctx: &Invocation, zh: bool) -> Result<(), Error> {
    let Some(project) = ctx.project() else {
        return Ok(());
    };
    let Ok(Some(st)) = project.vcs_status() else {
        return Ok(());
    };

    let tags_raw = match run_git_in_repo(&project, &st.root, &["tag", "--merged", "HEAD"]) {
        Ok(out) => out,
        Err(err) => {
            notify_git_cli_error(&err, zh);
            return Ok(());
        }
    };
    let head_tags: HashSet<String> = crate::git_cli::head_tags_if_permitted(&project, &st.root)
        .unwrap_or_default()
        .into_iter()
        .collect();

    let mut tags: Vec<String> = tags_raw
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if tags.is_empty() {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "当前分支没有可推送的标签", "No tags found on current branch"),
        );
        return Ok(());
    }
    // 优先将直接指向 HEAD 的标签排到前面
    tags.sort_by_key(|t| if head_tags.contains(t) { 0 } else { 1 });

    let items: Vec<PickItem> = tags
        .into_iter()
        .map(|t| {
            let item = PickItem::new(&t, &t);
            if head_tags.contains(&t) {
                item.description("HEAD")
            } else {
                item
            }
        })
        .collect();

    let Some(chosen_tags) = host::pick_many(
        tr(zh, "勾选要推送到远端的标签", "Select Tags to Push"),
        &items,
    )? else {
        return Ok(());
    };
    if chosen_tags.is_empty() {
        return Ok(());
    }

    let remotes = project.vcs_remotes()?;
    if remotes.is_empty() {
        host::notify(
            NotificationLevel::Warning,
            "OiGitToolBox",
            tr(zh, "当前仓库未配置任何 Remote", "No remotes configured"),
        );
        return Ok(());
    }
    let remote_name = if remotes.len() == 1 {
        remotes[0].0.clone()
    } else {
        let remote_items: Vec<PickItem> = remotes
            .iter()
            .map(|(n, u)| PickItem::new(n, n).description(u))
            .collect();
        let Some(chosen) = host::pick(
            tr(zh, "选择目标 Remote", "Select Target Remote"),
            &remote_items,
        )? else {
            return Ok(());
        };
        chosen
    };

    let task = host::begin_task(
        tr(zh, "OiGitToolBox: 正在推送选定标签...", "OiGitToolBox: Pushing selected tags..."),
        true,
    );
    task.report(0, None, Some(&remote_name));

    let mut args = vec!["push", &remote_name];
    for tag in &chosen_tags {
        args.push(tag.as_str());
    }
    match run_git_in_repo(&project, &st.root, &args) {
        Ok(_) => host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            &if zh {
                format!("已推送 {} 个标签到 `{remote_name}`。", chosen_tags.len())
            } else {
                format!("Pushed {} tag(s) to `{remote_name}`.", chosen_tags.len())
            },
        ),
        Err(err) => notify_git_cli_error(&err, zh),
    }
    Ok(())
}

/// Git 引用名允许竖线但不允许制表符。任一记录无法可靠还原时中止整次扫描，避免误判过期。
fn parse_for_each_ref(raw: &str) -> Option<Vec<LocalBranch>> {
    raw.lines()
        .map(|line| {
            let (name, rest) = line.split_once('\t')?;
            let (timestamp, tip) = rest.split_once('\t')?;
            if name.is_empty()
                || name.starts_with('-')
                || name.contains('\u{fffd}')
                || !matches!(tip.len(), 40 | 64)
                || !tip.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return None;
            }
            Some(LocalBranch {
                name: name.into(),
                committed_at: timestamp.parse().ok()?,
                tip: tip.into(),
            })
        })
        .collect()
}

/// 优先选用实际存在的配置基准分支，找不到常见基准时由调用方回退到当前分支。
fn resolve_base_branch(configured: &str, local_branches: &[LocalBranch]) -> Option<String> {
    if !configured.is_empty() && local_branches.iter().any(|b| b.name == configured) {
        return Some(configured.to_string());
    }
    for candidate in ["main", "master", "develop"] {
        if local_branches.iter().any(|b| b.name == candidate) {
            return Some(candidate.to_string());
        }
    }
    None
}

fn is_squash_merged(project: &Project, root: &str, base: &str, branch: &str) -> bool {
    let Ok(merge_base) = run_git_in_repo(project, root, &["merge-base", base, branch]) else {
        return false;
    };
    let merge_base = merge_base.trim();
    if merge_base.is_empty() {
        return false;
    }
    let tree_spec = format!("{branch}^{{tree}}");
    let Ok(temp_commit) = run_git_in_repo(
        project,
        root,
        &["commit-tree", &tree_spec, "-p", merge_base, "-m", "_"],
    ) else {
        return false;
    };
    let temp_commit = temp_commit.trim();
    if temp_commit.is_empty() {
        return false;
    }
    run_git_in_repo(project, root, &["cherry", base, temp_commit])
        .map(|out| {
            let lines: Vec<&str> = out.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            !lines.is_empty() && lines.iter().all(|l| l.starts_with('-'))
        })
        .unwrap_or(false)
}

fn is_cherry_picked(project: &Project, root: &str, base: &str, branch: &str) -> bool {
    run_git_in_repo(project, root, &["cherry", base, branch])
        .map(|out| {
            let lines: Vec<&str> = out.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            !lines.is_empty() && lines.iter().all(|l| l.starts_with('-'))
        })
        .unwrap_or(false)
}

pub fn compile_exclusion_regexes(patterns: &[String]) -> Vec<Regex> {
    patterns
        .iter()
        .filter_map(|p| {
            let trimmed = p.trim();
            if trimmed.is_empty() {
                None
            } else {
                Regex::new(trimmed).ok()
            }
        })
        .collect()
}

pub fn is_protected_branch(branch: &str, exclusions: &[Regex]) -> bool {
    exclusions.iter().any(|re| re.is_match(branch))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_protected_branches_by_regex() {
        let patterns = vec!["^main$".into(), "^release/.*".into()];
        let regexes = compile_exclusion_regexes(&patterns);
        assert!(is_protected_branch("main", &regexes));
        assert!(is_protected_branch("release/1.2", &regexes));
        assert!(!is_protected_branch("feat/login", &regexes));
    }

    #[test]
    fn parses_for_each_ref_lines() {
        let tip = "a".repeat(40);
        let raw = format!("main\t1700000000\t{tip}\nfeat/a|ready\t1695000000\t{tip}\n");
        let parsed = parse_for_each_ref(&raw).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].name, "main");
        assert_eq!(parsed[0].committed_at, 1700000000);
        assert_eq!(parsed[1].name, "feat/a|ready");
        assert_eq!(parsed[1].committed_at, 1695000000);
        assert_eq!(parsed[1].tip, tip);
        assert!(parse_for_each_ref(&format!("{raw}feat\tbad\t{tip}")).is_none());
        assert!(parse_for_each_ref("feat\t1700000000\tshort").is_none());
    }
}
