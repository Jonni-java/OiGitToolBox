//! Commit Message 提交前校验（CommitChecks）、Gitmoji 词典与分支/Issue 引用插入。

use openidea_plugin::commit::CommitProblem;
use openidea_plugin::{host, CommitDraft, Error, Invocation, NotificationLevel, PickItem};
use regex::Regex;

use crate::config::{extract_issues, tr, Config, GitmojiFormat};

pub struct GitmojiEntry {
    pub emoji: &'static str,
    pub code: &'static str,
    pub desc_en: &'static str,
    pub desc_zh: &'static str,
}

pub const GITMOJIS: &[GitmojiEntry] = &[
    GitmojiEntry { emoji: "✨", code: ":sparkles:", desc_en: "Introduce new features", desc_zh: "引入新功能" },
    GitmojiEntry { emoji: "🐛", code: ":bug:", desc_en: "Fix a bug", desc_zh: "修复 Bug" },
    GitmojiEntry { emoji: "🚑️", code: ":ambulance:", desc_en: "Critical hotfix", desc_zh: "紧急热修复" },
    GitmojiEntry { emoji: "🎨", code: ":art:", desc_en: "Improve structure / format of code", desc_zh: "改进代码结构与格式" },
    GitmojiEntry { emoji: "⚡️", code: ":zap:", desc_en: "Improve performance", desc_zh: "性能优化" },
    GitmojiEntry { emoji: "🔥", code: ":fire:", desc_en: "Remove code or files", desc_zh: "移除无用代码或文件" },
    GitmojiEntry { emoji: "📝", code: ":memo:", desc_en: "Add or update documentation", desc_zh: "新增或更新文档" },
    GitmojiEntry { emoji: "🚀", code: ":rocket:", desc_en: "Deploy stuff", desc_zh: "部署发布" },
    GitmojiEntry { emoji: "💄", code: ":lipstick:", desc_en: "Add or update UI and style files", desc_zh: "更新界面与样式" },
    GitmojiEntry { emoji: "🎉", code: ":tada:", desc_en: "Begin a project", desc_zh: "项目初始化" },
    GitmojiEntry { emoji: "✅", code: ":white_check_mark:", desc_en: "Add, update, or pass tests", desc_zh: "新增或更新测试" },
    GitmojiEntry { emoji: "🔒️", code: ":lock:", desc_en: "Fix security or privacy issues", desc_zh: "修复安全或隐私问题" },
    GitmojiEntry { emoji: "🔖", code: ":bookmark:", desc_en: "Release / Version tags", desc_zh: "发布版本或标签" },
    GitmojiEntry { emoji: "♻️", code: ":recycle:", desc_en: "Refactor code", desc_zh: "重构代码" },
    GitmojiEntry { emoji: "🔧", code: ":wrench:", desc_en: "Add or update configuration files", desc_zh: "修改配置文件" },
    GitmojiEntry { emoji: "🔨", code: ":hammer:", desc_en: "Add or update development scripts", desc_zh: "更新构建或开发脚本" },
    GitmojiEntry { emoji: "➕", code: ":heavy_plus_sign:", desc_en: "Add a dependency", desc_zh: "添加依赖" },
    GitmojiEntry { emoji: "➖", code: ":heavy_minus_sign:", desc_en: "Remove a dependency", desc_zh: "移除依赖" },
    GitmojiEntry { emoji: "⬆️", code: ":arrow_up:", desc_en: "Upgrade dependencies", desc_zh: "升级依赖版本" },
    GitmojiEntry { emoji: "⬇️", code: ":arrow_down:", desc_en: "Downgrade dependencies", desc_zh: "降级依赖版本" },
    GitmojiEntry { emoji: "📌", code: ":pushpin:", desc_en: "Pin dependencies to specific versions", desc_zh: "锁定依赖版本" },
    GitmojiEntry { emoji: "👷", code: ":construction_worker:", desc_en: "Add or update CI build system", desc_zh: "更新 CI/CD 构建流程" },
    GitmojiEntry { emoji: "📈", code: ":chart_with_upwards_trend:", desc_en: "Add or update analytics or tracking", desc_zh: "添加埋点或统计" },
    GitmojiEntry { emoji: "🌐", code: ":globe_with_meridians:", desc_en: "Internationalization and localization", desc_zh: "国际化与本地化" },
    GitmojiEntry { emoji: "✏️", code: ":pencil2:", desc_en: "Fix typos", desc_zh: "修正拼写错误" },
    GitmojiEntry { emoji: "🚧", code: ":construction:", desc_en: "Work in progress", desc_zh: "进行中的工作 (WIP)" },
    GitmojiEntry { emoji: "⏪️", code: ":rewind:", desc_en: "Revert changes", desc_zh: "回滚更改" },
    GitmojiEntry { emoji: "🔀", code: ":twisted_rightwards_arrows:", desc_en: "Merge branches", desc_zh: "合并分支" },
    GitmojiEntry { emoji: "📦️", code: ":package:", desc_en: "Add or update compiled files or packages", desc_zh: "更新打包产物" },
    GitmojiEntry { emoji: "👽️", code: ":alien:", desc_en: "Update code due to external API changes", desc_zh: "适配外部接口变更" },
    GitmojiEntry { emoji: "🚚", code: ":truck:", desc_en: "Move or rename resources", desc_zh: "移动或重命名文件/资源" },
    GitmojiEntry { emoji: "💡", code: ":bulb:", desc_en: "Add or update comments in source code", desc_zh: "补充代码注释" },
    GitmojiEntry { emoji: "🗃️", code: ":card_file_box:", desc_en: "Perform database related changes", desc_zh: "数据库相关变更" },
    GitmojiEntry { emoji: "🔊", code: ":loud_sound:", desc_en: "Add or update logs", desc_zh: "新增或调整日志" },
    GitmojiEntry { emoji: "🔇", code: ":mute:", desc_en: "Remove logs", desc_zh: "移除冗余日志" },
    GitmojiEntry { emoji: "💥", code: ":boom:", desc_en: "Introduce breaking changes", desc_zh: "引入破坏性变更" },
    GitmojiEntry { emoji: "🚨", code: ":rotating_light:", desc_en: "Fix compiler / linter warnings", desc_zh: "修复编译器或 Lint 警告" },
    GitmojiEntry { emoji: "♿️", code: ":wheelchair:", desc_en: "Improve accessibility", desc_zh: "改进无障碍访问" },
    GitmojiEntry { emoji: "🏷️", code: ":label:", desc_en: "Add or update types", desc_zh: "补充或更新类型定义" },
    GitmojiEntry { emoji: "🩹", code: ":adhesive_bandage:", desc_en: "Simple fix for a non-critical issue", desc_zh: "非关键小问题修补" },
    GitmojiEntry { emoji: "🧑‍💻", code: ":technologist:", desc_en: "Improve developer experience", desc_zh: "改进开发体验" },
];

/// 执行 Commit Message 规范校验。
pub fn validate_commit_draft(draft: &CommitDraft, cfg: &Config, zh: bool) -> Vec<CommitProblem> {
    if !cfg.enabled || !cfg.commit_validation_enabled {
        return Vec::new();
    }
    let msg = draft.message.trim();
    let mut problems = Vec::new();

    if msg.is_empty() {
        problems.push(CommitProblem::new(tr(
            zh,
            "Commit Message 不能为空",
            "Commit message must not be empty",
        )));
        return problems;
    }

    let pattern = cfg.commit_validation_regex.trim();
    if !pattern.is_empty() {
        match Regex::new(pattern) {
            Ok(re) => {
                if !re.is_match(msg) {
                    problems.push(CommitProblem::new(cfg.commit_validation_message.clone()));
                }
            }
            Err(err) => {
                problems.push(CommitProblem::new(format!(
                    "{}: {err}",
                    tr(zh, "提交校验正则表达式无效", "Invalid commit validation regex")
                )));
            }
        }
    }

    if cfg.commit_validation_require_issue {
        if cfg.issue_rules.is_empty() {
            problems.push(CommitProblem::new(tr(
                zh,
                "已启用强制 Issue 引用检查，但尚未配置任何 Issue 匹配规则",
                "Issue reference is required, but no Issue rules are configured",
            )));
        } else if extract_issues(msg, &cfg.issue_rules).is_empty() {
            problems.push(CommitProblem::new(tr(
                zh,
                "提交信息中缺少符合 Issue 规则的任务编号",
                "Commit message does not contain any matching Issue reference",
            )));
        }
    }

    problems
}

/// 命令：`commit-insert-gitmoji`。
pub fn insert_gitmoji_command(cfg: &Config, zh: bool) -> Result<(), Error> {
    let Some(draft) = host::pending_commit()? else {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "当前窗口没有处于 Commit 中的仓库", "No pending commit in this window"),
        );
        return Ok(());
    };

    let items: Vec<PickItem> = GITMOJIS
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let label = format!("{} {}  {}", g.emoji, g.code, if zh { g.desc_zh } else { g.desc_en });
            PickItem::new(&i.to_string(), &label)
        })
        .collect();

    let Some(chosen) = host::pick(tr(zh, "选择要插入的 Gitmoji", "Select Gitmoji to Insert"), &items)? else {
        return Ok(());
    };
    let Ok(idx) = chosen.parse::<usize>() else {
        return Ok(());
    };
    let Some(entry) = GITMOJIS.get(idx) else {
        return Ok(());
    };

    let token = match cfg.gitmoji_format {
        GitmojiFormat::Unicode => entry.emoji,
        GitmojiFormat::Markdown => entry.code,
    };
    let next_msg = prepend_token(&draft.message, token);
    write_commit_message(draft.revision, &next_msg, zh)
}

/// 命令：`commit-insert-reference`（从当前分支名提取 Issue Key 或分支引用并写入 Commit Message）。
pub fn insert_reference_command(ctx: &Invocation, cfg: &Config, zh: bool) -> Result<(), Error> {
    let Some(draft) = host::pending_commit()? else {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "当前窗口没有处于 Commit 中的仓库", "No pending commit in this window"),
        );
        return Ok(());
    };

    let Some(project) = ctx.project() else {
        return Ok(());
    };
    let Ok(Some(st)) = project.vcs_status() else {
        return Ok(());
    };
    let Some(branch) = st.branch else {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "当前处于游离 HEAD，无分支名称", "HEAD is detached; no branch name"),
        );
        return Ok(());
    };

    let candidates = build_reference_candidates(&branch, cfg, zh);
    let Some(chosen) = host::pick(
        tr(zh, "选择要插入的分支 / Issue 引用", "Select Branch / Issue Reference"),
        &candidates,
    )? else {
        return Ok(());
    };

    let next_msg = append_reference(&draft.message, &chosen);
    write_commit_message(draft.revision, &next_msg, zh)
}

pub fn build_reference_candidates(branch: &str, cfg: &Config, zh: bool) -> Vec<PickItem> {
    let mut items = Vec::new();
    for m in extract_issues(branch, &cfg.issue_rules) {
        items.push(
            PickItem::new(&m.text, &m.text)
                .description(tr(zh, "从分支名提取的 Issue 引用", "Issue extracted from branch")),
        );
    }
    if let Some((_, short_name)) = branch.rsplit_once('/')
        && !short_name.is_empty()
    {
        items.push(
            PickItem::new(short_name, short_name)
                .description(tr(zh, "分支短名称", "Short branch name")),
        );
    }
    items.push(
        PickItem::new(branch, branch).description(tr(zh, "完整分支名称", "Full branch name")),
    );
    items
}

pub fn prepend_token(current: &str, token: &str) -> String {
    let trimmed = current.trim_start();
    if trimmed.is_empty() {
        format!("{token} ")
    } else if trimmed.starts_with(token) {
        current.to_string()
    } else {
        format!("{token} {trimmed}")
    }
}

pub fn append_reference(current: &str, reference: &str) -> String {
    let trimmed_end = current.trim_end();
    if trimmed_end.is_empty() {
        format!("{reference} ")
    } else if trimmed_end.contains(reference) {
        current.to_string()
    } else {
        format!("{trimmed_end} {reference}")
    }
}

fn write_commit_message(revision: u64, message: &str, zh: bool) -> Result<(), Error> {
    match host::set_commit_message(revision, message) {
        Ok(()) => Ok(()),
        Err(Error::Stale) => {
            host::notify(
                NotificationLevel::Warning,
                "OiGitToolBox",
                tr(
                    zh,
                    "提交内容在编辑期间已发生变化，请重新触发插入操作。",
                    "Commit draft changed while selecting; please retry.",
                ),
            );
            Ok(())
        }
        Err(Error::Denied(_)) => {
            host::notify(
                NotificationLevel::Warning,
                "OiGitToolBox",
                tr(
                    zh,
                    "需要授予可选权限 `vcs.write` 才能自动修改 Commit Message。",
                    "Optional capability `vcs.write` is required to update commit message.",
                ),
            );
            Ok(())
        }
        Err(e) => Err(e),
    }
}

/// 命令：`test-issue-rules`（Settings 页面的动作按钮回调）。
pub fn test_issue_rules_command(cfg: &Config, zh: bool) -> Result<(), Error> {
    if cfg.issue_rules.is_empty() {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(
                zh,
                "当前尚未配置任何 Issue 规则，请先在下方表格添加规则。",
                "No Issue rules configured yet. Add at least one rule below first.",
            ),
        );
        return Ok(());
    }
    let Some(sample) = host::input(
        tr(
            zh,
            "输入示例提交文本或分支名以测试 Issue 规则匹配：",
            "Enter sample commit message or branch name to test Issue rules:",
        ),
        Some("feat/PROJ-123: fix login issue"),
    )? else {
        return Ok(());
    };
    let matches = extract_issues(&sample, &cfg.issue_rules);
    if matches.is_empty() {
        host::notify(
            NotificationLevel::Warning,
            "OiGitToolBox",
            tr(zh, "未匹配到任何 Issue 引用", "No Issue references matched"),
        );
    } else {
        let lines: Vec<String> = matches
            .iter()
            .map(|m| format!("{} -> {}", m.text, m.url))
            .collect();
        host::notify(
            NotificationLevel::Info,
            tr(zh, "Issue 规则匹配结果", "Issue Rule Matches"),
            &lines.join("\n"),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::IssueRule;

    #[test]
    fn validates_regex_and_issue_requirements() {
        let mut cfg = Config::default();
        cfg.commit_validation_enabled = true;
        cfg.commit_validation_regex = r"^(feat|fix|chore|docs|refactor)(\(.+\))?: .+".into();
        cfg.commit_validation_require_issue = true;
        cfg.issue_rules = vec![IssueRule {
            pattern: r"PROJ-\d+".into(),
            url_template: "https://jira.example.com/$0".into(),
        }];

        let bad_draft = CommitDraft {
            revision: 1,
            message: "update something".into(),
            amend: false,
            changes: Vec::new(),
        };
        assert_eq!(validate_commit_draft(&bad_draft, &cfg, false).len(), 2);

        let ok_draft = CommitDraft {
            revision: 2,
            message: "feat(auth): resolve PROJ-99 login bug".into(),
            amend: false,
            changes: Vec::new(),
        };
        assert!(validate_commit_draft(&ok_draft, &cfg, false).is_empty());
    }

    #[test]
    fn extracts_branch_reference_candidates() {
        let mut cfg = Config::default();
        cfg.issue_rules = vec![IssueRule {
            pattern: r"JIRA-\d+".into(),
            url_template: "https://jira.example.com/$0".into(),
        }];
        let items = build_reference_candidates("feature/JIRA-404-not-found", &cfg, false);
        assert_eq!(items[0].key, "JIRA-404");
        assert_eq!(items[1].key, "JIRA-404-not-found");
        assert_eq!(items[2].key, "feature/JIRA-404-not-found");
    }
}
