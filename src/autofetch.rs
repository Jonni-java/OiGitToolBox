//! 后台定时 Auto Fetch（支持仓库/Remote 排除与启动宽限期）与 Behind Tracker 落后提醒。

use std::collections::HashMap;

use openidea_plugin::{
    host, Error, Invocation, NotificationAction, NotificationLevel, Project, RepositoryStatus,
};

use crate::config::{tr, Config};
use crate::git_cli::{GitCliError, run_git_in_repo};
use crate::time_fmt::now_unix_secs;

const STORAGE_LAST_FETCH_PREFIX: &str = "autofetch.last.";

#[derive(Default)]
pub struct AutoFetchState {
    pub activated_at_secs: i64,
    pub runtime_paused: bool,
    pub warned_vcs_write_denied: bool,
    warned_git_denied: bool,
    vcs_write_granted: bool,
    /// repo_root -> (branch_name, last_behind)
    last_behind: HashMap<String, (Option<String>, u32)>,
}

impl AutoFetchState {
    /// 保存本次激活的授权快照。按远端执行 Git 时，宿主只检查进程权限，需另行核对写权限。
    pub fn mark_activated(&mut self, ctx: &openidea_plugin::Context) {
        self.activated_at_secs = now_unix_secs();
        self.vcs_write_granted = ctx.has("vcs.write");
        self.warned_vcs_write_denied = false;
        self.warned_git_denied = false;
    }

    /// 监测当前分支 `behind` 数是否相比上次严格增大，若是则发出落后通知。
    pub fn check_behind(&mut self, project: &Project, status: &RepositoryStatus, cfg: &Config, zh: bool) {
        if !cfg.enabled || !cfg.behind_tracker_enabled {
            return;
        }
        let prev = self.last_behind.get(&status.root).cloned();
        self.last_behind
            .insert(status.root.clone(), (status.branch.clone(), status.behind));

        let Some((prev_branch, prev_behind)) = prev else {
            return;
        };
        if prev_branch == status.branch && status.behind > prev_behind && status.behind > 0 {
            let branch = status.branch.as_deref().unwrap_or("HEAD");
            let body = if zh {
                format!("分支 `{branch}` 当前落后远端 {} 个提交，建议及时拉取更新。", status.behind)
            } else {
                format!(
                    "Branch `{branch}` is {} commit(s) behind remote.",
                    status.behind
                )
            };
            let action = NotificationAction::new(
                tr(zh, "刷新状态", "Refresh Status"),
                "refresh-status",
            );
            let _ = project.notify(
                NotificationLevel::Info,
                tr(zh, "分支落后远端提醒", "Branch Behind Remote"),
                &body,
                &[action],
            );
        }
    }

    /// 由 `Event::Scheduled`（每 60s）触发；按配置周期与宽限期调度后台 fetch。
    pub fn on_scheduled(&mut self, cfg: &Config, zh: bool) {
        if !cfg.enabled || !cfg.auto_fetch_enabled || self.runtime_paused {
            return;
        }
        let now = now_unix_secs();
        if now.saturating_sub(self.activated_at_secs) < cfg.auto_fetch_grace_seconds as i64 {
            return;
        }
        let Ok(projects) = host::projects() else {
            return;
        };
        let interval_secs = (cfg.auto_fetch_interval_minutes * 60) as i64;
        for project in projects {
            let Ok(Some(st)) = project.vcs_status() else {
                continue;
            };
            if is_repo_excluded(&st.root, &cfg.auto_fetch_exclude_repos) {
                continue;
            }
            let storage_key = format!("{STORAGE_LAST_FETCH_PREFIX}{}", st.root);
            let last_secs = host::storage::get(&storage_key)
                .ok()
                .flatten()
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            if now.saturating_sub(last_secs) < interval_secs {
                continue;
            }
            self.fetch_project(&project, &st.root, cfg, true, zh);
        }
    }

    /// 命令：`fetch-now`（忽略间隔立即对当前项目执行 fetch）。
    pub fn fetch_now_command(&mut self, ctx: &Invocation, cfg: &Config, zh: bool) {
        let Some(project) = ctx.project() else {
            return;
        };
        let Ok(Some(st)) = project.vcs_status() else {
            host::notify(
                NotificationLevel::Info,
                "OiGitToolBox",
                tr(zh, "当前项目未关联 Git 仓库", "No Git repository in current project"),
            );
            return;
        };
        self.fetch_project(&project, &st.root, cfg, false, zh);
    }

    fn fetch_project(
        &mut self,
        project: &Project,
        repo_root: &str,
        cfg: &Config,
        silent: bool,
        zh: bool,
    ) {
        let title = tr(zh, "OiGitToolBox: 正在执行 Git Fetch...", "OiGitToolBox: Fetching...");
        let task = host::begin_task(title, true);
        task.report(0, None, Some(repo_root));

        let result = if cfg.auto_fetch_exclude_remotes.is_empty() {
            project.vcs_fetch().map(|()| true)
        } else if !self.vcs_write_granted {
            Err(Error::Denied("vcs.write".into()))
        } else {
            fetch_excluding_remotes(project, repo_root, &cfg.auto_fetch_exclude_remotes, &task)
        };

        if task.is_cancelled() {
            return;
        }

        match result {
            Ok(false) => {
                if !silent {
                    host::notify(
                        NotificationLevel::Info,
                        "OiGitToolBox",
                        tr(
                            zh,
                            "没有可拉取的远端，已跳过 Fetch",
                            "No eligible remotes. Skipped Fetch.",
                        ),
                    );
                }
            }
            Ok(true) => {
                let now = now_unix_secs();
                let key = format!("{STORAGE_LAST_FETCH_PREFIX}{repo_root}");
                let _ = host::storage::set(&key, &now.to_string());
                if let Ok(Some(new_st)) = project.vcs_status() {
                    self.check_behind(project, &new_st, cfg, zh);
                }
                if !silent {
                    host::notify(
                        NotificationLevel::Info,
                        "OiGitToolBox",
                        tr(zh, "Git Fetch 已完成", "Git Fetch completed"),
                    );
                }
            }
            Err(Error::Denied(cap)) if cap == "process:git" => {
                if !silent || !self.warned_git_denied {
                    self.warned_git_denied = true;
                    host::notify(
                        NotificationLevel::Warning,
                        "OiGitToolBox",
                        tr(
                            zh,
                            "按远端排除需要 `process:git` 权限。为保留排除规则，本次已跳过 Fetch。",
                            "Filtering remotes requires `process:git`. Fetch skipped to respect exclusions.",
                        ),
                    );
                }
            }
            Err(Error::Denied(_)) => {
                if !silent || !self.warned_vcs_write_denied {
                    self.warned_vcs_write_denied = true;
                    host::notify(
                        NotificationLevel::Warning,
                        "OiGitToolBox",
                        tr(
                            zh,
                            "需要授予可选权限 `vcs.write` 才能执行 Fetch，请在 Settings › Plugins › OiGitToolBox 中启用。",
                            "Optional capability `vcs.write` is required for Fetch. Please grant it in Settings › Plugins › OiGitToolBox.",
                        ),
                    );
                }
            }
            Err(err) => {
                if !silent {
                    host::notify(
                        NotificationLevel::Error,
                        "OiGitToolBox",
                        &format!("{}: {err}", tr(zh, "Fetch 失败", "Fetch failed")),
                    );
                }
            }
        }
    }
}

/// 仅拉取未排除的远端。返回是否真正完成了拉取，取消、拒绝授权或进程失败时不更新时间戳。
fn fetch_excluding_remotes(
    project: &Project,
    repo_root: &str,
    excluded: &[String],
    task: &openidea_plugin::Task,
) -> Result<bool, Error> {
    let remotes = project.vcs_remotes()?;
    let active: Vec<String> = remotes
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| !excluded.iter().any(|e| e.trim() == name))
        .collect();
    if active.is_empty() {
        return Ok(false);
    }
    let total = active.len() as u32;
    for (idx, remote) in active.iter().enumerate() {
        if task.is_cancelled() {
            return Err(Error::Cancelled);
        }
        task.report(idx as u32, Some(total), Some(remote));
        // 原生 vcs_fetch 固定使用 --all，回退会重新访问已明确排除的远端。
        run_git_in_repo(project, repo_root, &["fetch", "--prune", "--", remote]).map_err(
            |err| match err {
                GitCliError::PermissionDenied => Error::Denied("process:git".into()),
                GitCliError::Failed(msg) => Error::Failed(msg),
            },
        )?;
    }
    Ok(true)
}

pub fn is_repo_excluded(repo_root: &str, exclude_repos: &[String]) -> bool {
    let normalized = repo_root.trim_end_matches('/');
    exclude_repos
        .iter()
        .map(|r| r.trim().trim_end_matches('/'))
        .any(|r| !r.is_empty() && r == normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_repo_exclusion_with_trailing_slash() {
        let excluded = vec!["/workspace/vendor-repo/".into()];
        assert!(is_repo_excluded("/workspace/vendor-repo", &excluded));
        assert!(!is_repo_excluded("/workspace/main-repo", &excluded));
    }
}
