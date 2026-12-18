//! 插件配置读取、枚举解析、Issue 规则提取与颜色校验。

use openidea_plugin::host;
use regex::Regex;
use serde::Deserialize;

/// 判断当前 IDE 界面语言是否为中文，用于运行时动态提示文案切换。
pub fn is_zh_locale() -> bool {
    let loc = host::locale();
    loc.to_ascii_lowercase().starts_with("zh")
}

/// 按当前语言返回中英文双语文本。
pub fn tr<'a>(zh: bool, zh_text: &'a str, en_text: &'a str) -> &'a str {
    if zh { zh_text } else { en_text }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectViewStyle {
    Arrows,
    Compact,
    Verbose,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthorFormat {
    Full,
    First,
    Last,
    Initials,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateFormat {
    Relative,
    Iso,
    Datetime,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitmojiFormat {
    Unicode,
    Markdown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InlineBlameDisplayMode {
    CurrentLine,
    CommitBlocks,
    AllLines,
}

impl InlineBlameDisplayMode {
    pub fn from_str(s: &str) -> Self {
        Self::parse(s).unwrap_or(Self::CurrentLine)
    }

    /// 精确解析配置或命令参数中的显示模式字符串，无法识别时返回 `None`。
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "current-line" => Some(Self::CurrentLine),
            "commit-blocks" => Some(Self::CommitBlocks),
            "all-lines" => Some(Self::AllLines),
            _ => None,
        }
    }

    /// 返回与 Settings schema 及持久化存储对齐的模式标识字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CurrentLine => "current-line",
            Self::CommitBlocks => "commit-blocks",
            Self::AllLines => "all-lines",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::CurrentLine => Self::CommitBlocks,
            Self::CommitBlocks => Self::AllLines,
            Self::AllLines => Self::CurrentLine,
        }
    }

    pub fn label(self, zh: bool) -> &'static str {
        match self {
            Self::CurrentLine => tr(zh, "仅当前行 (Current Line)", "Current Line"),
            Self::CommitBlocks => tr(zh, "提交块首行 0ms (Commit Blocks)", "Commit Blocks (0ms)"),
            Self::AllLines => tr(zh, "全行预铺 0ms (All Lines)", "All Lines (0ms)"),
        }
    }

    /// 用于状态栏菜单标题与 tooltip 展示的紧凑模式名称。
    pub fn short_label(self, zh: bool) -> &'static str {
        match self {
            Self::CurrentLine => tr(zh, "仅当前行", "Current Line"),
            Self::CommitBlocks => tr(zh, "提交块首行 0ms", "Commit Blocks (0ms)"),
            Self::AllLines => tr(zh, "全行预铺 0ms", "All Lines (0ms)"),
        }
    }

    /// 用于底部状态栏按钮内联拼接的超短模式徽标。
    pub fn badge_label(self, zh: bool) -> &'static str {
        match self {
            Self::CurrentLine => tr(zh, "仅当前行", "Current Line"),
            Self::CommitBlocks => tr(zh, "提交块 0ms", "Blocks 0ms"),
            Self::AllLines => tr(zh, "全行 0ms", "All Lines 0ms"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostingPlatform {
    GitHub,
    GitLab,
    Bitbucket,
    BitbucketServer,
    Gitee,
    GitCode,
    Azure,
    CodeCommit,
}

impl HostingPlatform {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "github" => Some(Self::GitHub),
            "gitlab" => Some(Self::GitLab),
            "bitbucket" => Some(Self::Bitbucket),
            "bitbucket-server" => Some(Self::BitbucketServer),
            "gitee" => Some(Self::Gitee),
            "gitcode" => Some(Self::GitCode),
            "azure" => Some(Self::Azure),
            "codecommit" => Some(Self::CodeCommit),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueRule {
    #[serde(default)]
    pub pattern: String,
    #[serde(default)]
    pub url_template: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomHostingMapping {
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub platform: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueMatch {
    pub text: String,
    pub url: String,
    pub start: usize,
    pub end: usize,
}

/// 插件全量运行配置（读取自 `[contributes.settings]`，支持项目覆盖全局）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub enabled: bool,
    pub project_view_enabled: bool,
    pub project_view_show_branch: bool,
    pub project_view_show_ahead_behind: bool,
    pub project_view_show_changes: bool,
    pub project_view_show_tags: bool,
    pub project_view_style: ProjectViewStyle,
    pub status_bar_enabled: bool,
    pub status_bar_blame_enabled: bool,
    pub pending_changes_on_close: bool,

    pub inline_blame_enabled: bool,
    pub inline_blame_display_mode: InlineBlameDisplayMode,
    pub inline_blame_hide_on_blank_line: bool,
    pub inline_blame_show_subject: bool,
    pub inline_blame_max_lines: usize,
    pub blame_author_format: AuthorFormat,
    pub blame_date_format: DateFormat,
    pub inline_blame_foreground: Option<String>,
    pub inline_blame_background: Option<String>,
    pub code_vision_enabled: bool,

    pub auto_fetch_enabled: bool,
    pub auto_fetch_interval_minutes: u64,
    pub auto_fetch_grace_seconds: u64,
    pub auto_fetch_exclude_repos: Vec<String>,
    pub auto_fetch_exclude_remotes: Vec<String>,
    pub behind_tracker_enabled: bool,

    pub commit_validation_enabled: bool,
    pub commit_validation_regex: String,
    pub commit_validation_message: String,
    pub commit_validation_require_issue: bool,
    pub gitmoji_format: GitmojiFormat,
    pub issue_rules: Vec<IssueRule>,

    pub recent_branches_limit: usize,
    pub branch_cleanup_stale_days: u64,
    pub branch_cleanup_base_branch: String,
    pub branch_cleanup_exclusions: Vec<String>,
    pub create_pr_notification_enabled: bool,
    pub custom_hosting_mappings: Vec<CustomHostingMapping>,
    /// 点击「在远程仓库打开」时是否先在 IDE 内置弹框中预览（关闭则直接跳转浏览器）。
    pub remote_preview_in_ide: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            project_view_enabled: true,
            project_view_show_branch: true,
            project_view_show_ahead_behind: true,
            project_view_show_changes: true,
            project_view_show_tags: true,
            project_view_style: ProjectViewStyle::Arrows,
            status_bar_enabled: true,
            status_bar_blame_enabled: true,
            pending_changes_on_close: true,

            inline_blame_enabled: true,
            inline_blame_display_mode: InlineBlameDisplayMode::CurrentLine,
            inline_blame_hide_on_blank_line: false,
            inline_blame_show_subject: true,
            inline_blame_max_lines: 5000,
            blame_author_format: AuthorFormat::Full,
            blame_date_format: DateFormat::Relative,
            inline_blame_foreground: None,
            inline_blame_background: None,
            code_vision_enabled: false,

            auto_fetch_enabled: true,
            auto_fetch_interval_minutes: 15,
            auto_fetch_grace_seconds: 30,
            auto_fetch_exclude_repos: Vec::new(),
            auto_fetch_exclude_remotes: Vec::new(),
            behind_tracker_enabled: true,

            commit_validation_enabled: false,
            commit_validation_regex: String::new(),
            commit_validation_message: "Commit message does not match required format".into(),
            commit_validation_require_issue: false,
            gitmoji_format: GitmojiFormat::Unicode,
            issue_rules: Vec::new(),

            recent_branches_limit: 5,
            branch_cleanup_stale_days: 30,
            branch_cleanup_base_branch: String::new(),
            branch_cleanup_exclusions: vec![
                "^main$".into(),
                "^master$".into(),
                "^develop$".into(),
                "^release/.*".into(),
            ],
            create_pr_notification_enabled: true,
            custom_hosting_mappings: Vec::new(),
            remote_preview_in_ide: true,
        }
    }
}

impl Config {
    /// 从 OpenIDEA 宿主配置中加载全量设置；单个字段缺失或类型不合法时回落至默认值。
    pub fn load() -> Self {
        let mut cfg = Self::default();

        cfg.enabled = get_bool("enabled", cfg.enabled);
        cfg.project_view_enabled = get_bool("projectViewEnabled", cfg.project_view_enabled);
        cfg.project_view_show_branch = get_bool("projectViewShowBranch", cfg.project_view_show_branch);
        cfg.project_view_show_ahead_behind =
            get_bool("projectViewShowAheadBehind", cfg.project_view_show_ahead_behind);
        cfg.project_view_show_changes = get_bool("projectViewShowChanges", cfg.project_view_show_changes);
        cfg.project_view_show_tags = get_bool("projectViewShowTags", cfg.project_view_show_tags);
        cfg.project_view_style = match get_string("projectViewStyle").as_deref() {
            Some("compact") => ProjectViewStyle::Compact,
            Some("verbose") => ProjectViewStyle::Verbose,
            _ => ProjectViewStyle::Arrows,
        };
        cfg.status_bar_enabled = get_bool("statusBarEnabled", cfg.status_bar_enabled);
        cfg.status_bar_blame_enabled = get_bool("statusBarBlameEnabled", cfg.status_bar_blame_enabled);
        cfg.pending_changes_on_close = get_bool("pendingChangesOnClose", cfg.pending_changes_on_close);

        cfg.inline_blame_enabled = get_bool("inlineBlameEnabled", cfg.inline_blame_enabled);
        cfg.inline_blame_display_mode = get_string("inlineBlameDisplayMode")
            .map(|s| InlineBlameDisplayMode::from_str(&s))
            .unwrap_or(cfg.inline_blame_display_mode);
        cfg.inline_blame_hide_on_blank_line =
            get_bool("inlineBlameHideOnBlankLine", cfg.inline_blame_hide_on_blank_line);
        cfg.inline_blame_show_subject = get_bool("inlineBlameShowSubject", cfg.inline_blame_show_subject);
        cfg.inline_blame_max_lines =
            get_u64("inlineBlameMaxLines", cfg.inline_blame_max_lines as u64).clamp(100, 200_000) as usize;
        cfg.blame_author_format = match get_string("blameAuthorFormat").as_deref() {
            Some("first") => AuthorFormat::First,
            Some("last") => AuthorFormat::Last,
            Some("initials") => AuthorFormat::Initials,
            _ => AuthorFormat::Full,
        };
        cfg.blame_date_format = match get_string("blameDateFormat").as_deref() {
            Some("iso") => DateFormat::Iso,
            Some("datetime") => DateFormat::Datetime,
            Some("hidden") => DateFormat::Hidden,
            _ => DateFormat::Relative,
        };
        cfg.inline_blame_foreground =
            get_string("inlineBlameForeground").and_then(|s| validate_hex_color(&s));
        cfg.inline_blame_background =
            get_string("inlineBlameBackground").and_then(|s| validate_hex_color(&s));
        cfg.code_vision_enabled = get_bool("codeVisionEnabled", cfg.code_vision_enabled);

        cfg.auto_fetch_enabled = get_bool("autoFetchEnabled", cfg.auto_fetch_enabled);
        cfg.auto_fetch_interval_minutes =
            get_u64("autoFetchIntervalMinutes", cfg.auto_fetch_interval_minutes).clamp(1, 480);
        cfg.auto_fetch_grace_seconds =
            get_u64("autoFetchGraceSeconds", cfg.auto_fetch_grace_seconds).clamp(0, 600);
        if let Some(v) = get_json_array::<String>("autoFetchExcludeRepos") {
            cfg.auto_fetch_exclude_repos = v;
        }
        if let Some(v) = get_json_array::<String>("autoFetchExcludeRemotes") {
            cfg.auto_fetch_exclude_remotes = v;
        }
        cfg.behind_tracker_enabled = get_bool("behindTrackerEnabled", cfg.behind_tracker_enabled);

        cfg.commit_validation_enabled = get_bool("commitValidationEnabled", cfg.commit_validation_enabled);
        if let Some(s) = get_string("commitValidationRegex") {
            cfg.commit_validation_regex = s;
        }
        if let Some(s) = get_string("commitValidationMessage")
            && !s.trim().is_empty()
        {
            cfg.commit_validation_message = s;
        }
        cfg.commit_validation_require_issue =
            get_bool("commitValidationRequireIssue", cfg.commit_validation_require_issue);
        cfg.gitmoji_format = match get_string("gitmojiFormat").as_deref() {
            Some("markdown") => GitmojiFormat::Markdown,
            _ => GitmojiFormat::Unicode,
        };
        if let Some(rules) = get_json_array::<IssueRule>("issueRules") {
            cfg.issue_rules = rules;
        }

        cfg.recent_branches_limit =
            get_u64("recentBranchesLimit", cfg.recent_branches_limit as u64).clamp(1, 50) as usize;
        cfg.branch_cleanup_stale_days =
            get_u64("branchCleanupStaleDays", cfg.branch_cleanup_stale_days).clamp(1, 3650);
        if let Some(s) = get_string("branchCleanupBaseBranch") {
            cfg.branch_cleanup_base_branch = s.trim().to_string();
        }
        if let Some(excl) = get_json_array::<String>("branchCleanupExclusions") {
            cfg.branch_cleanup_exclusions = excl;
        }
        cfg.create_pr_notification_enabled =
            get_bool("createPrNotificationEnabled", cfg.create_pr_notification_enabled);
        if let Some(mappings) = get_json_array::<CustomHostingMapping>("customHostingMappings") {
            cfg.custom_hosting_mappings = mappings;
        }
        cfg.remote_preview_in_ide = get_bool("remotePreviewInIde", cfg.remote_preview_in_ide);

        cfg
    }
}

fn get_bool(key: &str, default: bool) -> bool {
    host::setting_bool(key).unwrap_or(default)
}

fn get_string(key: &str) -> Option<String> {
    host::setting_string(key)
}

fn get_u64(key: &str, default: u64) -> u64 {
    host::setting(key)
        .and_then(|raw| raw.trim().parse::<i64>().ok())
        .filter(|&v| v >= 0)
        .map(|v| v as u64)
        .unwrap_or(default)
}

fn get_json_array<T: serde::de::DeserializeOwned>(key: &str) -> Option<Vec<T>> {
    let raw = host::setting(key)?;
    serde_json::from_str::<Vec<T>>(&raw).ok()
}

/// 校验颜色字符串是否符合 OpenIDEA `DecorationColors` 要求（`#rrggbb` 或 `#rrggbbaa`）。
pub fn validate_hex_color(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let hex = trimmed.strip_prefix('#')?;
    if (hex.len() == 6 || hex.len() == 8) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(format!("#{hex}"))
    } else {
        None
    }
}

#[derive(Clone, Debug)]
pub struct CompiledIssueRule {
    pub regex: Regex,
    pub url_template: String,
}

/// 预编译 Issue 匹配规则，避免热路径反复解析正则表达式。
pub fn compile_issue_rules(rules: &[IssueRule]) -> Vec<CompiledIssueRule> {
    rules
        .iter()
        .filter_map(|r| {
            let pattern = r.pattern.trim();
            if pattern.is_empty() {
                return None;
            }
            let regex = Regex::new(pattern).ok()?;
            Some(CompiledIssueRule {
                regex,
                url_template: r.url_template.trim().to_string(),
            })
        })
        .collect()
}

/// 使用预编译规则提取文本中的不重叠 Issue 引用。
pub fn extract_issues_compiled(text: &str, rules: &[CompiledIssueRule]) -> Vec<IssueMatch> {
    let mut matches = Vec::new();
    for rule in rules {
        for caps in rule.regex.captures_iter(text) {
            let Some(full) = caps.get(0) else {
                continue;
            };
            if matches.iter().any(|m: &IssueMatch| full.start() < m.end && full.end() > m.start) {
                continue;
            }
            let mut url = rule.url_template.clone();
            url = url.replace("$0", full.as_str());
            for idx in 1..caps.len() {
                if let Some(sub) = caps.get(idx) {
                    url = url.replace(&format!("${idx}"), sub.as_str());
                }
            }
            matches.push(IssueMatch {
                text: full.as_str().to_string(),
                url,
                start: full.start(),
                end: full.end(),
            });
        }
    }
    matches.sort_by_key(|m| m.start);
    matches
}

/// 根据配置的 Issue 规则从文本中提取所有不重叠的 Issue 引用及目标链接。
pub fn extract_issues(text: &str, rules: &[IssueRule]) -> Vec<IssueMatch> {
    let compiled = compile_issue_rules(rules);
    extract_issues_compiled(text, &compiled)
}

/// 使用预编译规则将纯文本中的 Issue Key 转为 Markdown 链接。
pub fn linkify_issues_markdown_compiled(text: &str, rules: &[CompiledIssueRule]) -> String {
    if rules.is_empty() {
        return text.to_string();
    }
    let matches = extract_issues_compiled(text, rules);
    format_linkified_matches(text, matches)
}

/// 将纯文本中的 Issue Key 转换为 Markdown 链接，用于 Hover 弹窗展示。
pub fn linkify_issues_markdown(text: &str, rules: &[IssueRule]) -> String {
    let matches = extract_issues(text, rules);
    format_linkified_matches(text, matches)
}

fn format_linkified_matches(text: &str, matches: Vec<IssueMatch>) -> String {
    if matches.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + matches.len() * 24);
    let mut cursor = 0;
    for m in matches {
        if m.start > cursor {
            out.push_str(&text[cursor..m.start]);
        }
        if m.url.starts_with("http://") || m.url.starts_with("https://") {
            out.push_str(&format!("[{}]({})", m.text, m.url));
        } else {
            out.push_str(&m.text);
        }
        cursor = m.end;
    }
    if cursor < text.len() {
        out.push_str(&text[cursor..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_hex_colors_strictly() {
        assert_eq!(validate_hex_color("#3574F0"), Some("#3574F0".into()));
        assert_eq!(validate_hex_color(" #6ba6ff80 "), Some("#6ba6ff80".into()));
        assert_eq!(validate_hex_color(""), None);
        assert_eq!(validate_hex_color("#fff"), None);
        assert_eq!(validate_hex_color("red"), None);
        assert_eq!(validate_hex_color("#zzzzzz"), None);
    }

    #[test]
    fn extracts_and_linkifies_issues() {
        let rules = vec![IssueRule {
            pattern: r"PROJ-\d+".into(),
            url_template: "https://jira.example.com/browse/$0".into(),
        }];
        let md = linkify_issues_markdown("fix: resolve PROJ-101 and PROJ-202", &rules);
        assert_eq!(
            md,
            "fix: resolve [PROJ-101](https://jira.example.com/browse/PROJ-101) and [PROJ-202](https://jira.example.com/browse/PROJ-202)"
        );
    }
}
