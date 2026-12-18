//! Project View 项目树装饰、状态栏双组件与下拉菜单、关闭项目未提交/未推送检测。

use std::collections::HashMap;

use openidea_plugin::{
    host, BlameLine, Invocation, NotificationLevel, Project, RepositoryStatus, StatusItem,
    StatusMenuEntry,
};

use crate::blame::format_status_blame;
use crate::config::{tr, Config, InlineBlameDisplayMode, ProjectViewStyle};
use crate::git_cli::head_tags_if_permitted;
use crate::time_fmt::now_unix_secs;

pub const PROJECT_TREE_SET_ID: &str = "oigittoolbox.repo-status";
pub const STATUS_BAR_GIT_ID: &str = "git-status";
pub const STATUS_BAR_BLAME_ID: &str = "line-blame";

/// 底部状态栏与下拉菜单展示用的当前 Blame 模式快照。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlameStatusSummary {
    pub mode: InlineBlameDisplayMode,
    pub inline_enabled: bool,
}

impl BlameStatusSummary {
    /// 返回状态栏菜单标题与 tooltip 所需的简短当前状态文案。
    pub fn label(self, zh: bool) -> &'static str {
        if !self.inline_enabled {
            tr(zh, "已关闭", "Off")
        } else {
            self.mode.short_label(zh)
        }
    }
}

/// 跟踪打开项目各仓库的最新状态，用于关闭项目时提醒以及 Behind 检测。
#[derive(Default)]
pub struct StatusTracker {
    pub last_status_by_project_root: HashMap<String, RepositoryStatus>,
}

/// 格式化 Ahead / Behind 文案。
pub fn format_ahead_behind(ahead: u32, behind: u32, style: ProjectViewStyle, zh: bool) -> String {
    if ahead == 0 && behind == 0 {
        return String::new();
    }
    match style {
        ProjectViewStyle::Arrows => {
            let mut parts = Vec::new();
            if ahead > 0 {
                parts.push(format!("↑{ahead}"));
            }
            if behind > 0 {
                parts.push(format!("↓{behind}"));
            }
            parts.join(" ")
        }
        ProjectViewStyle::Compact => format!("+{ahead}/-{behind}"),
        ProjectViewStyle::Verbose => {
            let mut parts = Vec::new();
            if ahead > 0 {
                parts.push(if zh {
                    format!("领先 {ahead}")
                } else {
                    format!("{ahead} ahead")
                });
            }
            if behind > 0 {
                parts.push(if zh {
                    format!("落后 {behind}")
                } else {
                    format!("{behind} behind")
                });
            }
            parts.join(", ")
        }
    }
}

/// 构建 Project View 节点旁附加展示的状态笔记（不超过 200 字符）。
pub fn format_project_note(
    status: &RepositoryStatus,
    head_tags: Option<&[String]>,
    cfg: &Config,
    zh: bool,
) -> String {
    let mut parts = Vec::new();

    if cfg.project_view_show_branch {
        let branch = status.branch.clone().unwrap_or_else(|| {
            let short = status
                .commit
                .as_deref()
                .map(|c| c.chars().take(7).collect::<String>())
                .unwrap_or_else(|| "HEAD".into());
            format!("@{short}")
        });
        parts.push(branch);
    }

    if cfg.project_view_show_ahead_behind {
        let ab = format_ahead_behind(status.ahead, status.behind, cfg.project_view_style, zh);
        if !ab.is_empty() {
            parts.push(ab);
        }
    }

    if cfg.project_view_show_changes {
        if status.changed_files > 0 {
            parts.push(format!("{} Δ", status.changed_files));
        } else {
            parts.push("∅".to_string());
        }
    }

    if cfg.project_view_show_tags
        && let Some(tags) = head_tags
        && !tags.is_empty()
    {
        let shown = if tags.len() <= 2 {
            tags.join(",")
        } else {
            format!("{},+{}", tags[0], tags.len() - 1)
        };
        parts.push(format!("🏷 {shown}"));
    }

    let note = parts.join(" · ");
    truncate_utf8(&note, 200)
}

fn mode_radio_entry(selected: bool, label: &str, desc: &str, arg: &str) -> StatusMenuEntry {
    let prefix = if selected { "●" } else { "○" };
    StatusMenuEntry::action(format!("{prefix} {label}"), "set-inline-blame-mode")
        .with_description(desc)
        .with_argument(arg)
}

/// 构建状态栏菜单项（含当前 Blame 模式提示与单选直选分组）。
pub fn build_status_menu(
    auto_fetch_paused: bool,
    blame_status: BlameStatusSummary,
    zh: bool,
) -> Vec<StatusMenuEntry> {
    let toggle_fetch_label = if auto_fetch_paused {
        tr(zh, "▶ 恢复自动 Fetch", "▶ Resume Auto Fetch")
    } else {
        tr(zh, "⏸ 暂停自动 Fetch", "⏸ Pause Auto Fetch")
    };
    let blame_header = if zh {
        format!("Blame 模式（当前：{}）", blame_status.label(true))
    } else {
        format!("Blame Mode (Current: {})", blame_status.label(false))
    };

    vec![
        StatusMenuEntry::Header(tr(zh, "同步与状态", "Sync & Status").into()),
        StatusMenuEntry::action(tr(zh, "↻ 立即执行 Fetch", "↻ Fetch Now"), "fetch-now"),
        StatusMenuEntry::action(toggle_fetch_label, "toggle-autofetch"),
        StatusMenuEntry::action(
            tr(zh, "⚠ 检查未提交/未推送变更", "⚠ Check Pending Changes"),
            "check-pending-changes",
        ),
        StatusMenuEntry::Separator,
        StatusMenuEntry::Header(tr(zh, "分支与标签", "Branches & Tags").into()),
        StatusMenuEntry::action(tr(zh, "⇄ 切换最近分支...", "⇄ Switch Recent Branch..."), "recent-branches"),
        StatusMenuEntry::action(tr(zh, "🧹 清理已合并/过期分支...", "🧹 Cleanup Branches..."), "branch-cleanup"),
        StatusMenuEntry::action(tr(zh, "🏷 推送当前分支标签...", "🏷 Push Selected Tags..."), "push-selected-tags"),
        StatusMenuEntry::Separator,
        StatusMenuEntry::Header(tr(zh, "远程仓库链接", "Remote Links").into()),
        StatusMenuEntry::action(tr(zh, "🌐 在远程仓库打开", "🌐 Open in Remote Repository"), "open-in-remote"),
        StatusMenuEntry::action(tr(zh, "🔗 复制远程仓库链接", "🔗 Copy Remote Repository Link"), "copy-remote-link"),
        StatusMenuEntry::action(tr(zh, "📋 从剪贴板链接跳转本地", "📋 Navigate from Clipboard URL"), "navigate-from-clipboard"),
        StatusMenuEntry::Separator,
        StatusMenuEntry::Header(blame_header),
        mode_radio_entry(
            blame_status.inline_enabled && blame_status.mode == InlineBlameDisplayMode::CurrentLine,
            InlineBlameDisplayMode::CurrentLine.short_label(zh),
            tr(zh, "随光标移动更新单行", "Active line only"),
            InlineBlameDisplayMode::CurrentLine.as_str(),
        ),
        mode_radio_entry(
            blame_status.inline_enabled && blame_status.mode == InlineBlameDisplayMode::CommitBlocks,
            InlineBlameDisplayMode::CommitBlocks.short_label(zh),
            tr(zh, "打开即铺每段首行，切行零延迟", "Pre-rendered block headers"),
            InlineBlameDisplayMode::CommitBlocks.as_str(),
        ),
        mode_radio_entry(
            blame_status.inline_enabled && blame_status.mode == InlineBlameDisplayMode::AllLines,
            InlineBlameDisplayMode::AllLines.short_label(zh),
            tr(zh, "打开即铺全文件行尾，切行零延迟", "Pre-rendered on all lines"),
            InlineBlameDisplayMode::AllLines.as_str(),
        ),
        mode_radio_entry(
            !blame_status.inline_enabled,
            tr(zh, "关闭行尾 Inline Blame", "Off (Hide Inline Blame)"),
            tr(zh, "隐藏行尾注释（保留状态栏）", "Hide editor inline annotations"),
            "off",
        ),
        StatusMenuEntry::Separator,
        StatusMenuEntry::action(tr(zh, "ℹ 查看当前行 Blame 详情", "ℹ Show Line Blame Details"), "show-blame-details"),
    ]
}

/// 刷新指定项目的 Project View 树装饰及当前窗口状态栏组件。
pub fn refresh_project_status_ui(
    tracker: &mut StatusTracker,
    project: &Project,
    cfg: &Config,
    auto_fetch_paused: bool,
    blame_status: BlameStatusSummary,
    current_blame: Option<&BlameLine>,
    zh: bool,
) {
    if !cfg.enabled {
        let _ = host::clear_file_decorations(PROJECT_TREE_SET_ID);
        let _ = host::remove_window_status_item(STATUS_BAR_GIT_ID);
        let _ = host::remove_window_status_item(STATUS_BAR_BLAME_ID);
        return;
    }

    let status = project.vcs_status().ok().flatten();
    if let Some(ref st) = status {
        if let Ok(proj_root) = project.root() {
            tracker
                .last_status_by_project_root
                .insert(proj_root, st.clone());
        }
        tracker
            .last_status_by_project_root
            .insert(st.root.clone(), st.clone());
    }

    // 1. Project View 装饰
    if cfg.project_view_enabled {
        if let Some(ref st) = status {
            let mut roots = project.vcs_roots().unwrap_or_default();
            if roots.is_empty() {
                roots.push(st.root.clone());
            }
            for root in roots {
                let tags = if cfg.project_view_show_tags {
                    head_tags_if_permitted(project, &root)
                } else {
                    None
                };
                // 主仓库直接用已有 status，多根情况下主根用 st，其他根复用根名提示
                let note = format_project_note(st, tags.as_deref(), cfg, zh);
                let tooltip = format_status_tooltip(st, tags.as_deref(), None, zh);
                let _ = host::set_file_note(&root, PROJECT_TREE_SET_ID, &note, Some(&tooltip));
            }
        } else {
            let _ = host::clear_file_decorations(PROJECT_TREE_SET_ID);
        }
    } else {
        let _ = host::clear_file_decorations(PROJECT_TREE_SET_ID);
    }

    // 2. 状态栏 Git 状态与下拉菜单
    if cfg.status_bar_enabled
        && let Some(ref st) = status
    {
        apply_git_status_menu_item(st, auto_fetch_paused, blame_status, zh);
    } else {
        let _ = host::remove_window_status_item(STATUS_BAR_GIT_ID);
    }

    // 3. 状态栏当前行 Blame
    update_status_bar_blame(current_blame, blame_status, cfg, zh);
}

/// 轻量刷新底部状态栏 Git 菜单与 tooltip（不重绘 Project View 树装饰、不拉 git tag），
/// 用于切换 Blame 模式后即时同步单选勾选标记。
pub fn refresh_git_status_menu(
    tracker: &StatusTracker,
    project: &Project,
    cfg: &Config,
    auto_fetch_paused: bool,
    blame_status: BlameStatusSummary,
    zh: bool,
) {
    if !cfg.enabled || !cfg.status_bar_enabled {
        let _ = host::remove_window_status_item(STATUS_BAR_GIT_ID);
        return;
    }
    let cached_status = project
        .root()
        .ok()
        .and_then(|root| tracker.last_status_by_project_root.get(&root).cloned())
        .or_else(|| project.vcs_status().ok().flatten());
    if let Some(ref st) = cached_status {
        apply_git_status_menu_item(st, auto_fetch_paused, blame_status, zh);
    }
}

fn apply_git_status_menu_item(
    st: &RepositoryStatus,
    auto_fetch_paused: bool,
    blame_status: BlameStatusSummary,
    zh: bool,
) {
    let text = format_status_bar_text(st);
    let tooltip = format_status_tooltip(st, None, Some(blame_status), zh);
    let item = StatusItem {
        text,
        tooltip: Some(tooltip),
        command: Some("refresh-status".into()),
    };
    let menu = build_status_menu(auto_fetch_paused, blame_status, zh);
    if host::set_window_status_item_menu(STATUS_BAR_GIT_ID, &item, &menu).is_err() {
        host::set_status_item(STATUS_BAR_GIT_ID, &item);
    }
}

/// 仅刷新底部状态栏的当前行 Blame 文本，不触发仓库状态查询或 Project View 重绘。
pub fn update_status_bar_blame(
    current_blame: Option<&BlameLine>,
    blame_status: BlameStatusSummary,
    cfg: &Config,
    zh: bool,
) {
    if cfg.enabled
        && cfg.status_bar_blame_enabled
        && let Some(blame) = current_blame
    {
        let now = now_unix_secs();
        let text = format_status_blame(blame, cfg, now, zh);
        let mode_line = format!(
            "{}: {}",
            tr(zh, "当前 Blame 模式", "Blame mode"),
            blame_status.label(zh)
        );
        let tooltip = if blame.summary.trim().is_empty() {
            mode_line
        } else {
            format!("{}\n{mode_line}", blame.summary.trim())
        };
        let item = StatusItem {
            text,
            tooltip: Some(tooltip),
            command: Some("show-blame-details".into()),
        };
        if host::set_window_status_item(STATUS_BAR_BLAME_ID, &item).is_err() {
            host::set_status_item(STATUS_BAR_BLAME_ID, &item);
        }
    } else {
        let _ = host::remove_window_status_item(STATUS_BAR_BLAME_ID);
    }
}

pub fn format_status_bar_text(st: &RepositoryStatus) -> String {
    let branch = st.branch.as_deref().unwrap_or("HEAD");
    let mut text = format!("⎇ {branch}");
    if st.ahead > 0 || st.behind > 0 {
        let mut ab = Vec::new();
        if st.ahead > 0 {
            ab.push(format!("↑{}", st.ahead));
        }
        if st.behind > 0 {
            ab.push(format!("↓{}", st.behind));
        }
        text.push(' ');
        text.push_str(&ab.join(" "));
    }
    if st.changed_files > 0 {
        text.push_str(&format!(" · {} Δ", st.changed_files));
    }
    text
}

fn format_status_tooltip(
    st: &RepositoryStatus,
    tags: Option<&[String]>,
    blame_status: Option<BlameStatusSummary>,
    zh: bool,
) -> String {
    let branch = st.branch.as_deref().unwrap_or("DETACHED HEAD");
    let mut lines = vec![
        format!("{}: {branch}", tr(zh, "分支", "Branch")),
        format!(
            "{}: ↑{} ↓{}",
            tr(zh, "领先 / 落后", "Ahead / Behind"),
            st.ahead,
            st.behind
        ),
        format!(
            "{}: {}",
            tr(zh, "未提交变更文件", "Uncommitted files"),
            st.changed_files
        ),
    ];
    if let Some(op) = st.operation.as_deref() {
        lines.push(format!("{}: {op}", tr(zh, "进行中操作", "Operation")));
    }
    if let Some(t) = tags
        && !t.is_empty()
    {
        lines.push(format!("Tags: {}", t.join(", ")));
    }
    if let Some(status) = blame_status {
        lines.push(format!(
            "{}: {}",
            tr(zh, "Inline Blame 模式", "Inline Blame mode"),
            status.label(zh)
        ));
    }
    lines.join("\n")
}

/// 关闭项目事件触发时，基于缓存检查未提交或未推送变更并提醒。
pub fn on_project_closed(tracker: &mut StatusTracker, closed_root: &str, cfg: &Config, zh: bool) {
    let Some(st) = tracker.last_status_by_project_root.remove(closed_root) else {
        return;
    };
    if !cfg.enabled || !cfg.pending_changes_on_close {
        return;
    }
    if st.changed_files > 0 || st.ahead > 0 {
        let branch = st.branch.as_deref().unwrap_or("HEAD");
        let body = if zh {
            format!(
                "项目 `{closed_root}`（分支 `{branch}`）仍有 {} 个未提交文件、{} 个未推送提交。",
                st.changed_files, st.ahead
            )
        } else {
            format!(
                "Project `{closed_root}` (branch `{branch}`) still has {} uncommitted file(s) and {} unpushed commit(s).",
                st.changed_files, st.ahead
            )
        };
        host::notify(
            NotificationLevel::Warning,
            tr(zh, "关闭前未提交/未推送提醒", "Pending Changes Warning"),
            &body,
        );
    }
}

/// 命令：`check-pending-changes`（主动检查当前窗口项目未提交与未推送状态）。
pub fn check_pending_changes_command(ctx: &Invocation, zh: bool) {
    let Some(project) = ctx.project() else {
        return;
    };
    let Ok(Some(st)) = project.vcs_status() else {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "当前项目未关联 Git 仓库", "No Git repository found in project"),
        );
        return;
    };
    let branch = st.branch.as_deref().unwrap_or("HEAD");
    if st.changed_files == 0 && st.ahead == 0 {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            &if zh {
                format!("分支 `{branch}` 工作区干净且无待推送提交。")
            } else {
                format!("Branch `{branch}` is clean with no unpushed commits.")
            },
        );
    } else {
        host::notify(
            NotificationLevel::Warning,
            tr(zh, "检测到待处理变更", "Pending Changes Detected"),
            &if zh {
                format!(
                    "分支 `{branch}`：{} 个未提交文件，{} 个待推送提交。",
                    st.changed_files, st.ahead
                )
            } else {
                format!(
                    "Branch `{branch}`: {} uncommitted file(s), {} unpushed commit(s).",
                    st.changed_files, st.ahead
                )
            },
        );
    }
}

fn truncate_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes.saturating_sub(1);
    while !s.is_char_boundary(end) && end > 0 {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_project_view_notes_across_styles() {
        let st = RepositoryStatus {
            root: "/repo".into(),
            branch: Some("main".into()),
            commit: Some("1234567".into()),
            upstream: Some("origin/main".into()),
            ahead: 2,
            behind: 1,
            operation: None,
            changed_files: 3,
        };
        let mut cfg = Config::default();
        assert_eq!(
            format_project_note(&st, Some(&["v1.0.0".into()]), &cfg, false),
            "main · ↑2 ↓1 · 3 Δ · 🏷 v1.0.0"
        );

        cfg.project_view_style = ProjectViewStyle::Compact;
        assert_eq!(
            format_project_note(&st, None, &cfg, false),
            "main · +2/-1 · 3 Δ"
        );

        cfg.project_view_style = ProjectViewStyle::Verbose;
        let clean = RepositoryStatus { ahead: 0, behind: 0, changed_files: 0, ..st };
        assert_eq!(format_project_note(&clean, None, &cfg, false), "main · ∅");
    }
}
