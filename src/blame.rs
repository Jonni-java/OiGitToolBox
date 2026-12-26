//! 行级 Inline Blame 装饰、Markdown Hover 详情、Commit 变更对比与 Code Vision。

use std::collections::{HashMap, VecDeque};
use std::sync::LazyLock;

use openidea_plugin::inlay_hints::{Document as InlayDocument, InlayHint, InlayKind};
use openidea_plugin::{
    host, BlameLine, CommitInfo, DecorationColors, Error, FileDiff, Invocation, NotificationLevel,
    PickItem, Position, Project, Range, StyledDecoration,
};
use regex::Regex;

use crate::config::{
    compile_issue_rules, extract_issues, extract_issues_compiled, linkify_issues_markdown_compiled,
    tr, AuthorFormat, CompiledIssueRule, Config, DateFormat, InlineBlameDisplayMode, IssueRule,
};
use crate::git_cli::{GitCliError, notify_git_cli_error, run_git_in_repo};
use crate::remote::{choose_remote, resolve_all_remotes, resolve_primary_remote, RemoteRepo};
use crate::time_fmt::{format_datetime, format_iso_date, format_relative, now_unix_secs};

pub const INLINE_BLAME_SET_ID: &str = "oigittoolbox.inline-blame";
pub const STORAGE_BLAME_MODE_KEY: &str = "inline_blame.display_mode";
pub const STORAGE_BLAME_HIDDEN_KEY: &str = "inline_blame.hidden";
const MAX_CACHED_FILES: usize = 64;
const MAX_PREPOPULATED_DECORATIONS: usize = 10_000;
const UNCOMMITTED_HASH_PREFIX: &str = "00000000";
// 仅保留当前文件的热点提交，最多约 1 MiB Markdown。长正文照常展示，不截断。
const MAX_CACHED_HOVERS: usize = 128;
const MAX_CACHED_HOVER_BYTES: usize = 8 * 1024;
static ISSUE_NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"#(\d+)\b").expect("内置 Issue 编号正则必须有效"));

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineMeta {
    pub utf16_len: u32,
    pub is_blank: bool,
}

#[derive(Clone, Debug)]
struct CachedFileBlame {
    epoch: u64,
    by_line: HashMap<u32, BlameLine>,
    sorted_lines: Vec<BlameLine>,
    commits: HashMap<String, CommitInfo>,
    commits_loaded: bool,
    doc_version: Option<u64>,
    line_meta: Vec<LineMeta>,
}

/// 同一文件中同一次提交可跨行复用详情，行尾的列位置和格式仍按当前行计算。
struct CachedHover {
    age_minutes: i64,
    detailed: bool,
    zh: bool,
    markdown: String,
}

/// 当前文件的远程链接、已合并的 Issue 规则和悬停正文，切换文件或失效时整组释放。
struct HoverCache {
    remote: Option<RemoteRepo>,
    rules: Vec<CompiledIssueRule>,
    by_commit: HashMap<String, CachedHover>,
}

impl HoverCache {
    /// 根据提交及本次可用的日志信息返回完整 Markdown。相对时间按提交时间跨分钟刷新。
    fn markdown(
        &mut self,
        line: &BlameLine,
        detail: Option<&CommitInfo>,
        now: i64,
        zh: bool,
    ) -> String {
        let age_minutes = now.saturating_sub(line.date).max(0) / 60;
        let detailed = detail.is_some();
        if let Some(hit) = self.by_commit.get(&line.commit)
            && hit.age_minutes == age_minutes
            && hit.detailed == detailed
            && hit.zh == zh
        {
            return hit.markdown.clone();
        }

        let markdown =
            format_markdown_hover(line, detail, self.remote.as_ref(), &self.rules, now, zh);
        if markdown.len() <= MAX_CACHED_HOVER_BYTES && !is_uncommitted(&line.commit) {
            if self.by_commit.len() >= MAX_CACHED_HOVERS {
                self.by_commit.clear();
            }
            self.by_commit.insert(
                line.commit.clone(),
                CachedHover {
                    age_minutes,
                    detailed,
                    zh,
                    markdown: markdown.clone(),
                },
            );
        }
        markdown
    }
}

/// 编辑器 Blame 刷新结果，用于区分全量刷新（含状态栏）、仅行内热更新及无变化短路。
#[derive(Clone, Debug)]
pub enum BlameUpdate {
    Updated(Option<BlameLine>),
    CaretRenderedOnly,
    Unchanged,
}

/// 文件级 Blame、行元数据、Commit 详情与远程仓库元信息的多级内存缓存。
#[derive(Default)]
pub struct BlameCache {
    epoch: u64,
    order: VecDeque<String>,
    entries: HashMap<String, CachedFileBlame>,
    remote_by_project: HashMap<String, (u64, Option<RemoteRepo>)>,
    compiled_issues: Vec<CompiledIssueRule>,
    // 只属于当前文件的同一份快照。换文件、替换快照或修改配置时统一失效。
    active_hover: Option<HoverCache>,
    last_rendered_line: Option<u32>,
    last_prepopulated: Option<InlineBlameDisplayMode>,
    inline_cleared: bool,
    pub runtime_inline_hidden: bool,
    pub runtime_mode_override: Option<InlineBlameDisplayMode>,
    pub last_caret_line_by_file: HashMap<String, u32>,
    pub last_active_path: Option<String>,
}

impl BlameCache {
    /// 记录光标位置供状态栏命令回退使用。同文件切行只更新行号，避免重复分配路径。
    fn remember_caret(&mut self, path: &str, line0: u32) {
        if self.last_active_path.as_deref() != Some(path) {
            self.clear_rendered_state();
            self.last_active_path = Some(path.to_owned());
        }
        if let Some(line) = self.last_caret_line_by_file.get_mut(path) {
            *line = line0;
        } else {
            self.last_caret_line_by_file.insert(path.to_owned(), line0);
        }
    }

    /// 宿主清空装饰时会广播整组快照。隐藏期间只清理一次，失败时保留重试机会。
    fn clear_inline_once(&mut self) {
        if !self.inline_cleared {
            self.inline_cleared = host::clear_decorations(INLINE_BLAME_SET_ID).is_ok();
        }
    }

    /// 更新自定义 Issue 规则，并丢弃基于旧规则生成的悬停链接。
    pub fn set_issue_rules(&mut self, rules: &[IssueRule]) {
        self.compiled_issues = compile_issue_rules(rules);
        self.clear_rendered_state();
    }

    /// 返回最近一次活跃编辑器的 `(文件路径, 0-based 行号)`，用于底部状态栏失焦时回退定位。
    pub fn last_active_location(&self) -> Option<(String, u32)> {
        let path = self.last_active_path.as_ref()?;
        let line0 = self.last_caret_line_by_file.get(path).copied().unwrap_or(0);
        Some((path.clone(), line0))
    }

    /// 从当前文件缓存获取完整 `CommitInfo`。
    pub fn get_cached_commit(&self, path: &str, commit: &str) -> Option<CommitInfo> {
        self.get_cached_entry(path)
            .and_then(|e| e.commits.get(commit).cloned())
    }

    /// 确保加载过该文件提交日志后返回完整 `CommitInfo`。
    pub fn fetch_or_cached_commit(
        &mut self,
        project: &Project,
        path: &str,
        commit: &str,
    ) -> Option<CommitInfo> {
        let _ = self.ensure_file_cached(project, path);
        self.ensure_commits_loaded(project, path);
        self.get_cached_commit(path, commit)
    }

    /// 对外暴露当前文件所属仓库的受支持远程列表。
    pub fn remotes_for_file(
        &self,
        project: &Project,
        path: &str,
        cfg: &Config,
    ) -> Vec<(String, RemoteRepo)> {
        let remotes = project
            .vcs_repository_at(path)
            .ok()
            .flatten()
            .map(|r| r.remotes)
            .unwrap_or_else(|| project.vcs_remotes().unwrap_or_default());
        resolve_all_remotes(&remotes, &cfg.custom_hosting_mappings)
    }

    pub fn effective_mode(&self, cfg: &Config) -> InlineBlameDisplayMode {
        self.runtime_mode_override
            .unwrap_or(cfg.inline_blame_display_mode)
    }

    /// 判断当前行尾 Inline Blame 在结合全局配置与持久化隐藏开关后是否实际处于启用状态。
    pub fn is_inline_effectively_enabled(&self, cfg: &Config) -> bool {
        cfg.enabled && cfg.inline_blame_enabled && !self.runtime_inline_hidden
    }

    /// 判断指定文件在当前缓存版本与显示模式下是否已完成预铺渲染。
    pub fn is_prepopulated_for(&self, path: &str, mode: InlineBlameDisplayMode) -> bool {
        self.last_active_path.as_deref() == Some(path) && self.last_prepopulated == Some(mode)
    }

    /// 从 `host::storage` 加载上次持久化的显示模式与行尾开关状态，避免重启后重新设置。
    pub fn load_persisted_preferences(&mut self) {
        if let Ok(Some(raw)) = host::storage::get(STORAGE_BLAME_MODE_KEY)
            && let Some(mode) = InlineBlameDisplayMode::parse(&raw)
        {
            self.runtime_mode_override = Some(mode);
        }
        if let Ok(Some(raw)) = host::storage::get(STORAGE_BLAME_HIDDEN_KEY) {
            match raw.trim() {
                "true" => self.runtime_inline_hidden = true,
                "false" => self.runtime_inline_hidden = false,
                _ => {}
            }
        }
    }

    /// 切换并持久化 Inline Blame 显示模式，同时自动开启行尾展示。
    pub fn set_display_mode(&mut self, mode: InlineBlameDisplayMode) {
        self.runtime_mode_override = Some(mode);
        self.runtime_inline_hidden = false;
        let _ = host::storage::set(STORAGE_BLAME_MODE_KEY, mode.as_str());
        let _ = host::storage::set(STORAGE_BLAME_HIDDEN_KEY, "false");
        self.clear_rendered_state();
    }

    /// 设置并持久化行尾 Inline Blame 的显示/隐藏状态。
    pub fn set_inline_hidden(&mut self, hidden: bool) {
        self.runtime_inline_hidden = hidden;
        let _ = host::storage::set(STORAGE_BLAME_HIDDEN_KEY, if hidden { "true" } else { "false" });
        self.clear_rendered_state();
    }

    /// 清除持久化的模式覆盖，使 Settings 页修改的默认显示模式立即生效。
    pub fn clear_persisted_mode_override(&mut self) {
        self.runtime_mode_override = None;
        let _ = host::storage::delete(STORAGE_BLAME_MODE_KEY);
    }

    /// 清除持久化的隐藏开关覆盖，使 Settings 页修改的启用开关立即生效。
    pub fn clear_persisted_hidden_override(&mut self) {
        self.runtime_inline_hidden = false;
        let _ = host::storage::delete(STORAGE_BLAME_HIDDEN_KEY);
    }

    /// 仓库或设置变更后，旧版本的行记录、远程地址和悬停卡都不能再用于渲染。
    pub fn invalidate_all(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.clear_rendered_state();
    }

    /// 移除指定文件的记录及其渲染标记，不影响其他文件。
    pub fn invalidate_file(&mut self, path: &str) {
        if self.last_active_path.as_deref() == Some(path) {
            self.clear_rendered_state();
        }
        // 保存后重新加载同一路径时，旧的队列项不能提前淘汰这次刚加载的缓存。
        if self.entries.remove(path).is_some() {
            self.order.retain(|p| p != path);
        }
    }

    /// 丢弃当前快照的渲染记录和悬停内容，保留各文件的 Blame 原始数据。
    pub fn clear_rendered_state(&mut self) {
        self.active_hover = None;
        self.last_rendered_line = None;
        self.last_prepopulated = None;
    }

    pub fn is_file_cached(&self, path: &str) -> bool {
        self.entries
            .get(path)
            .is_some_and(|e| e.epoch == self.epoch)
    }

    pub fn has_line_meta(&self, path: &str) -> bool {
        self.entries
            .get(path)
            .is_some_and(|e| e.epoch == self.epoch && !e.line_meta.is_empty())
    }

    pub fn get_cached_line(&self, path: &str, line0: u32) -> Option<&BlameLine> {
        let entry = self.entries.get(path)?;
        if entry.epoch == self.epoch {
            entry.by_line.get(&line0)
        } else {
            None
        }
    }

    fn get_cached_entry(&self, path: &str) -> Option<&CachedFileBlame> {
        let entry = self.entries.get(path)?;
        if entry.epoch == self.epoch {
            Some(entry)
        } else {
            None
        }
    }

    /// 命令可能早于光标停稳到达。仅核对目标编辑器的版本，失焦时重新获取归属，避免返回旧提交。
    pub(crate) fn line_for_command(
        &mut self,
        ctx: &Invocation,
        project: &Project,
        path: &str,
        line0: u32,
    ) -> Result<Option<BlameLine>, Error> {
        let version = ctx
            .editor()
            .filter(|editor| editor.path() == path)
            .map(|editor| editor.document().map(|doc| doc.version))
            .transpose()?;
        if self
            .get_cached_entry(path)
            .is_some_and(|entry| version.is_none() || entry.doc_version != version)
        {
            self.invalidate_file(path);
        }
        let blame = self.get_or_fetch_line(project, path, line0)?;
        if let Some(entry) = self.entries.get_mut(path) {
            entry.doc_version = version;
        }
        Ok(blame)
    }

    /// 从已校验的缓存或宿主读取指定行，未找到返回空值，宿主错误原样上报。
    pub fn get_or_fetch_line(
        &mut self,
        project: &Project,
        path: &str,
        line0: u32,
    ) -> Result<Option<BlameLine>, Error> {
        self.ensure_file_cached(project, path)?;
        Ok(self.get_cached_line(path, line0).cloned())
    }

    /// 首次加载仅调用 `vcs_blame`，避免同步执行 `vcs_log` 拖慢首屏响应。
    fn ensure_file_cached(&mut self, project: &Project, path: &str) -> Result<(), Error> {
        if self.is_file_cached(path) {
            return Ok(());
        }
        let lines = project.vcs_blame(path)?;
        self.insert(path.to_string(), lines);
        Ok(())
    }

    /// 在光标停稳或打开预览时按文件加载日志。仅当可见的单行装饰获得新详情时返回 true。
    fn ensure_commits_loaded(&mut self, project: &Project, path: &str) -> bool {
        let needs_load = self
            .entries
            .get(path)
            .is_some_and(|e| e.epoch == self.epoch && !e.commits_loaded);
        if !needs_load {
            return false;
        }
        let commits_vec = project.vcs_log(Some(path), 64).unwrap_or_default();
        if let Some(entry) = self.entries.get_mut(path)
            && entry.epoch == self.epoch
        {
            entry.commits = commits_vec.into_iter().map(|c| (c.id.clone(), c)).collect();
            entry.commits_loaded = true;
            // 预览也会先于停稳事件读到日志。只让对应行的绘制标记失效，保留已加载的正文。
            if self.last_active_path.as_deref() == Some(path)
                && !self.inline_cleared
                && let Some(line) = self.last_rendered_line.and_then(|n| entry.by_line.get(&n))
                && entry.commits.contains_key(&line.commit)
            {
                self.last_rendered_line = None;
                return true;
            }
        }
        false
    }

    /// 缓存文件的逐行记录，新快照不能沿用旧正文或相同行号的渲染标记。
    pub fn insert(&mut self, path: String, mut lines: Vec<BlameLine>) {
        if self.last_active_path.as_ref() == Some(&path) {
            self.clear_rendered_state();
        }
        if !self.entries.contains_key(&path) {
            while self.order.len() >= MAX_CACHED_FILES {
                if let Some(oldest) = self.order.pop_front() {
                    self.entries.remove(&oldest);
                }
            }
            self.order.push_back(path.clone());
        }
        lines.sort_by_key(|b| b.line);
        let by_line = lines.iter().map(|b| (b.line, b.clone())).collect();
        self.entries.insert(
            path,
            CachedFileBlame {
                epoch: self.epoch,
                by_line,
                sorted_lines: lines,
                commits: HashMap::new(),
                commits_loaded: false,
                doc_version: None,
                line_meta: Vec::new(),
            },
        );
    }

    fn sync_line_meta(&mut self, path: &str, text: &str, doc_version: u64) {
        if let Some(entry) = self.entries.get_mut(path)
            && entry.epoch == self.epoch
        {
            if !entry.line_meta.is_empty() && entry.doc_version == Some(doc_version) {
                return;
            }
            entry.line_meta = compute_line_meta(text);
            entry.doc_version = Some(doc_version);
        }
    }

    /// 为当前文件取得同一版本的行数据及悬停缓存。连续切行无需再向宿主查询项目根路径。
    fn render_sources(
        &mut self,
        project: &Project,
        path: &str,
        cfg: &Config,
    ) -> Option<(&CachedFileBlame, &mut HoverCache)> {
        if self.active_hover.is_none() {
            let remote = self.get_or_fetch_remote(project, cfg);
            self.active_hover = Some(HoverCache {
                rules: effective_issue_rules(&self.compiled_issues, remote.as_ref()),
                remote,
                by_commit: HashMap::new(),
            });
        }
        let entry = self
            .entries
            .get(path)
            .filter(|entry| entry.epoch == self.epoch)?;
        Some((entry, self.active_hover.as_mut()?))
    }

    fn get_or_fetch_remote(&mut self, project: &Project, cfg: &Config) -> Option<RemoteRepo> {
        let key = project.root().unwrap_or_default();
        if let Some((ep, cached)) = self.remote_by_project.get(&key)
            && *ep == self.epoch
        {
            return cached.clone();
        }
        let remote = project
            .vcs_remotes()
            .ok()
            .and_then(|r| resolve_primary_remote(&r, &cfg.custom_hosting_mappings));
        self.remote_by_project
            .insert(key, (self.epoch, remote.clone()));
        remote
    }
}

/// 判断是否为未提交修改行。
pub fn is_uncommitted(commit: &str) -> bool {
    let trimmed = commit.trim();
    trimmed.is_empty() || trimmed.starts_with(UNCOMMITTED_HASH_PREFIX)
}

/// 按配置格式化作者名称。
pub fn format_author(name: &str, fmt: AuthorFormat) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return "Unknown".into();
    }
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    match fmt {
        AuthorFormat::Full => trimmed.to_string(),
        AuthorFormat::First => parts.first().copied().unwrap_or(trimmed).to_string(),
        AuthorFormat::Last => parts.last().copied().unwrap_or(trimmed).to_string(),
        AuthorFormat::Initials => {
            if parts.len() == 1 {
                parts[0].chars().take(2).collect()
            } else {
                parts
                    .iter()
                    .filter_map(|p| p.chars().next())
                    .map(|c| c.to_ascii_uppercase())
                    .collect()
            }
        }
    }
}

/// 按配置格式化提交时间。
pub fn format_blame_date(unix_secs: i64, now_secs: i64, fmt: DateFormat, zh: bool) -> String {
    match fmt {
        DateFormat::Relative => format_relative(unix_secs, now_secs, zh),
        DateFormat::Iso => format_iso_date(unix_secs),
        DateFormat::Datetime => format_datetime(unix_secs),
        DateFormat::Hidden => String::new(),
    }
}

/// 组装编辑器行尾展示文案。
pub fn format_inline_label(line: &BlameLine, cfg: &Config, now_secs: i64, zh: bool) -> String {
    if is_uncommitted(&line.commit) {
        return tr(zh, "  尚未提交的修改", "  Not Committed Yet").to_string();
    }
    let author = format_author(&line.author, cfg.blame_author_format);
    let date = format_blame_date(line.date, now_secs, cfg.blame_date_format, zh);
    let mut text = if date.is_empty() {
        format!("  {author}")
    } else {
        format!("  {author}, {date}")
    };
    if cfg.inline_blame_show_subject && !line.summary.trim().is_empty() {
        let summary = truncate_chars(line.summary.trim(), 72);
        text.push_str(&format!(" · {summary}"));
    }
    text
}

/// 组装状态栏简短 Blame 文案。
pub fn format_status_blame(line: &BlameLine, cfg: &Config, now_secs: i64, zh: bool) -> String {
    if is_uncommitted(&line.commit) {
        return tr(zh, "👤 未提交", "👤 Uncommitted").to_string();
    }
    let author = format_author(&line.author, cfg.blame_author_format);
    let date = format_blame_date(line.date, now_secs, cfg.blame_date_format, zh);
    if date.is_empty() {
        format!("👤 {author}")
    } else {
        format!("👤 {author} · {date}")
    }
}

/// 合并用户配置的 `issueRules` 与托管平台内置 `#123` Issue 自动识别规则。
/// 当用户未手动配置时，仍可自动把提交标题/正文中的 `#128` 变成可点击 Issue 链接。
pub fn effective_issue_rules(
    custom: &[CompiledIssueRule],
    remote: Option<&RemoteRepo>,
) -> Vec<CompiledIssueRule> {
    let mut rules = custom.to_vec();
    if let Some(tpl) = remote.and_then(RemoteRepo::issue_url_template) {
        rules.push(CompiledIssueRule {
            regex: ISSUE_NUMBER.clone(),
            url_template: tpl,
        });
    }
    rules
}

/// 构建单条悬停 Markdown，传入的自定义规则优先于托管平台的默认规则。
pub fn build_markdown_hover(
    line: &BlameLine,
    commit_detail: Option<&CommitInfo>,
    remote: Option<&RemoteRepo>,
    compiled_issues: &[CompiledIssueRule],
    now_secs: i64,
    zh: bool,
) -> String {
    let rules = effective_issue_rules(compiled_issues, remote);
    format_markdown_hover(line, commit_detail, remote, &rules, now_secs, zh)
}

/// 使用已合并的规则生成悬停正文，批量渲染时共享正则与远程地址。
fn format_markdown_hover(
    line: &BlameLine,
    commit_detail: Option<&CommitInfo>,
    remote: Option<&RemoteRepo>,
    rules: &[CompiledIssueRule],
    now_secs: i64,
    zh: bool,
) -> String {
    if is_uncommitted(&line.commit) {
        return tr(
            zh,
            "**尚未提交的本地修改**\n\n此行尚未提交至 Git 历史。",
            "**Not Committed Yet**\n\nThis line contains uncommitted local changes.",
        )
        .to_string();
    }

    let short_hash: String = line.commit.chars().take(8).collect();
    let raw_subject = commit_detail
        .map(|c| c.subject.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(line.summary.as_str());
    let linked_subject = linkify_issues_markdown_compiled(raw_subject, rules);

    let author_line = match commit_detail {
        Some(c) if !c.author_email.is_empty() => format!("{} <{}>", c.author, c.author_email),
        _ => line.author.clone(),
    };
    let abs_time = format_datetime(line.date);
    let rel_time = format_relative(line.date, now_secs, zh);

    let mut md = format!("**{linked_subject}**\n\n");
    md.push_str(&format!("`{short_hash}` · {author_line} · {rel_time} ({abs_time})"));

    if let Some(c) = commit_detail
        && !c.body.trim().is_empty()
    {
        let linked_body = linkify_issues_markdown_compiled(c.body.trim(), rules);
        md.push_str("\n\n---\n\n");
        md.push_str(&linked_body);
    }

    if let Some(repo) = remote {
        let url = repo.commit_url(&line.commit);
        let label = tr(zh, "在远程仓库查看此 Commit", "View Commit in Remote");
        md.push_str(&format!("\n\n[{label}]({url})"));
    }

    md
}

/// 按当前行 UTF-16 长度放置行尾文字。仅当前行模式需要区分跨行移动，预铺模式保持原提示。
fn build_styled_decoration(
    utf16_len: u32,
    blame: &BlameLine,
    md_hover: String,
    mode: InlineBlameDisplayMode,
    cfg: &Config,
    now: i64,
    zh: bool,
) -> StyledDecoration {
    let line0 = blame.line;
    let after_label = format_inline_label(blame, cfg, now, zh);
    // OpenIDEA 的 AfterText.eq 比较提示内容却不比较行号，同提交切行可能沿用上一行的注释宽度。
    // 只在纯文本备用提示中标出行号，让宿主重新测量。行尾文字和按提交缓存的 Markdown 不受影响。
    let label = after_label.trim();
    let plain_hover = if mode == InlineBlameDisplayMode::CurrentLine {
        let number = u64::from(line0) + 1;
        if zh {
            format!("{label} · 第 {number} 行")
        } else {
            format!("{label} · Line {number}")
        }
    } else {
        label.to_owned()
    };
    let range = Range::new(
        Position::new(line0, utf16_len),
        Position::new(line0, utf16_len),
    );
    let colors = if cfg.inline_blame_foreground.is_some() || cfg.inline_blame_background.is_some() {
        Some(DecorationColors {
            foreground: cfg.inline_blame_foreground.clone(),
            background: cfg.inline_blame_background.clone(),
        })
    } else {
        None
    };
    let style = if colors.is_some() { String::new() } else { "muted".to_string() };

    StyledDecoration {
        range,
        style,
        hover: Some(plain_hover),
        after: Some(after_label),
        markdown_hover: Some(md_hover),
        colors,
    }
}

/// 用文档版本校验缓存并刷新行尾，返回状态栏是否需要同步。仅在 `allow_fetch` 时读取缺失的 Blame。
pub fn update_editor_blame(
    cache: &mut BlameCache,
    project: &Project,
    path: &str,
    text: &str,
    doc_version: u64,
    line0: u32,
    allow_fetch: bool,
    cfg: &Config,
    zh: bool,
) -> BlameUpdate {
    cache.remember_caret(path, line0);
    let mode = cache.effective_mode(cfg);

    // 隐藏行尾后状态栏仍然跟随编辑；必须先判断版本，否则重新显示时也可能读到旧行。
    if let Some(version) = cache
        .get_cached_entry(path)
        .and_then(|entry| entry.doc_version)
        && version != doc_version
    {
        cache.invalidate_file(path);
    }

    if !cache.is_inline_effectively_enabled(cfg) {
        cache.clear_inline_once();
        cache.clear_rendered_state();
        if !cfg.enabled || (!cfg.status_bar_blame_enabled && !cfg.code_vision_enabled) {
            return BlameUpdate::Updated(None);
        }
        let line = if allow_fetch {
            fetch_line_blame_quiet(cache, project, path, line0)
        } else {
            cache.get_cached_line(path, line0).cloned()
        };
        if let Some(entry) = cache.entries.get_mut(path)
            && entry.epoch == cache.epoch
        {
            entry.doc_version = Some(doc_version);
        }
        return BlameUpdate::Updated(line);
    }

    // 同一版本的行元数据包含末尾空行，停稳时可直接检查行数，避免每次遍历整个文件。
    let too_large = match cache.get_cached_entry(path) {
        Some(entry) if !entry.line_meta.is_empty() => {
            entry.line_meta.len() > cfg.inline_blame_max_lines
        }
        _ => exceeds_max_lines(text, cfg.inline_blame_max_lines),
    };
    if too_large {
        cache.clear_inline_once();
        cache.clear_rendered_state();
        return BlameUpdate::Updated(None);
    }

    if !cache.is_file_cached(path) {
        if !allow_fetch {
            return BlameUpdate::Unchanged;
        }
        if cache.ensure_file_cached(project, path).is_err() {
            cache.clear_inline_once();
            cache.clear_rendered_state();
            return BlameUpdate::Updated(None);
        }
    }
    cache.sync_line_meta(path, text, doc_version);

    match mode {
        InlineBlameDisplayMode::CurrentLine => render_single_line_from_cache(
            cache,
            project,
            path,
            line0,
            cfg,
            zh,
            RenderReason::Refresh,
        ),
        InlineBlameDisplayMode::CommitBlocks | InlineBlameDisplayMode::AllLines => {
            render_prepopulated_blame(cache, project, path, line0, mode, cfg, zh)
        }
    }
}

/// 处理宿主发来的光标事件，返回行尾及状态栏的刷新结果。
/// 单行模式在移动时直接读缓存，停稳后校验文档版本并补齐可见行的悬停详情。
/// 预铺模式仅在装饰缺失或文档版本变化时重绘。隐藏时只在停稳后更新已启用的状态栏。
pub fn update_caret_blame_fast(
    cache: &mut BlameCache,
    project: &Project,
    editor: Option<&openidea_plugin::TextEditor>,
    path: &str,
    line0: u32,
    settled: bool,
    cfg: &Config,
    zh: bool,
) -> BlameUpdate {
    cache.remember_caret(path, line0);
    let mode = cache.effective_mode(cfg);

    if !cache.is_inline_effectively_enabled(cfg) {
        // 关闭行尾时没有需要跟随光标绘制的内容。停稳后只同步启用的状态栏。
        if !settled || !cfg.enabled || !cfg.status_bar_blame_enabled {
            return BlameUpdate::Unchanged;
        }
    } else if mode != InlineBlameDisplayMode::CurrentLine {
        // 移动中复用预铺结果。停稳时复查未保存的编辑，同版本仍会命中整份装饰缓存。
        if !settled && cache.is_prepopulated_for(path, mode) {
            return BlameUpdate::Unchanged;
        }
        let Some(doc) = editor.and_then(|ed| ed.document().ok()) else {
            return BlameUpdate::Unchanged;
        };
        return update_editor_blame(
            cache,
            project,
            path,
            &doc.text,
            doc.version,
            line0,
            true,
            cfg,
            zh,
        );
    } else if !settled {
        // 没有 Blame 时本次移动不能拉取数据，避免对大文件反复跨宿主读取全文。
        let Some(entry) = cache.get_cached_entry(path) else {
            return BlameUpdate::Unchanged;
        };
        if !entry.line_meta.is_empty() {
            return render_single_line_from_cache(
                cache,
                project,
                path,
                line0,
                cfg,
                zh,
                RenderReason::Moving,
            );
        }
    }

    let Some(ed) = editor else {
        return BlameUpdate::Unchanged;
    };
    let Ok(doc) = ed.document() else {
        return BlameUpdate::Unchanged;
    };

    let res = update_editor_blame(
        cache,
        project,
        path,
        &doc.text,
        doc.version,
        line0,
        settled,
        cfg,
        zh,
    );

    // 只有实际展示的已提交行需要完整悬停详情。未提交、隐藏和空白行都不抢占日志读取。
    if settled
        && cache.is_inline_effectively_enabled(cfg)
        && !cache.inline_cleared
        && cache
            .get_cached_line(path, line0)
            .is_some_and(|b| !is_uncommitted(&b.commit))
        && cache.ensure_commits_loaded(project, path)
    {
        return render_single_line_from_cache(
            cache,
            project,
            path,
            line0,
            cfg,
            zh,
            RenderReason::Refresh,
        );
    }

    // 移动阶段已绘制行尾时，停稳仍需把当前行返回给状态栏及其菜单。
    if settled && matches!(res, BlameUpdate::Unchanged) {
        return BlameUpdate::Updated(cache.get_cached_line(path, line0).cloned());
    }

    res
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RenderReason {
    Moving,
    Refresh,
}

/// 从已同步的文件快照绘制当前行，移动时不复制仅供状态栏使用的记录。
fn render_single_line_from_cache(
    cache: &mut BlameCache,
    project: &Project,
    path: &str,
    line0: u32,
    cfg: &Config,
    zh: bool,
    reason: RenderReason,
) -> BlameUpdate {
    if cache.last_rendered_line == Some(line0) {
        return BlameUpdate::Unchanged;
    }

    let Some((entry, hover)) = cache.render_sources(project, path, cfg) else {
        return BlameUpdate::Unchanged;
    };
    let blame = entry.by_line.get(&line0);
    let result = if reason == RenderReason::Moving {
        BlameUpdate::CaretRenderedOnly
    } else {
        BlameUpdate::Updated(blame.cloned())
    };
    let applied = if let (Some(line), Some(meta)) = (blame, entry.line_meta.get(line0 as usize))
        && entry.line_meta.len() <= cfg.inline_blame_max_lines
        && !(cfg.inline_blame_hide_on_blank_line && meta.is_blank)
    {
        let now = now_unix_secs();
        let deco = build_styled_decoration(
            meta.utf16_len,
            line,
            hover.markdown(line, entry.commits.get(&line.commit), now, zh),
            InlineBlameDisplayMode::CurrentLine,
            cfg,
            now,
            zh,
        );
        let sent = host::set_styled_decorations(path, INLINE_BLAME_SET_ID, &[deco]).is_ok();
        cache.inline_cleared = false;
        sent
    } else {
        cache.clear_inline_once();
        cache.inline_cleared
    };
    // 宿主拒绝装饰时不记录已完成，下一次刷新仍能重试。
    cache.last_rendered_line = applied.then_some(line0);
    cache.last_prepopulated = None;
    result
}

/// 0ms 预铺渲染：按 `CommitBlocks` 或 `AllLines` 一次性设置整文件装饰。
fn render_prepopulated_blame(
    cache: &mut BlameCache,
    project: &Project,
    path: &str,
    line0: u32,
    mode: InlineBlameDisplayMode,
    cfg: &Config,
    zh: bool,
) -> BlameUpdate {
    if cache.is_prepopulated_for(path, mode) {
        return BlameUpdate::Updated(cache.get_cached_line(path, line0).cloned());
    }

    let Some((entry, hover)) = cache.render_sources(project, path, cfg) else {
        return BlameUpdate::Unchanged;
    };
    let decorations =
        collect_prepopulated_decorations(entry, hover, mode, cfg, now_unix_secs(), zh);
    let sent = host::set_styled_decorations(path, INLINE_BLAME_SET_ID, &decorations).is_ok();
    cache.inline_cleared = false;
    cache.last_prepopulated = sent.then_some(mode);
    cache.last_rendered_line = None;
    BlameUpdate::Updated(cache.get_cached_line(path, line0).cloned())
}

/// 为提交块首行或所有可见行构建装饰，同一批预铺复用提交详情和统一的当前时间。
fn collect_prepopulated_decorations(
    entry: &CachedFileBlame,
    hover: &mut HoverCache,
    mode: InlineBlameDisplayMode,
    cfg: &Config,
    now: i64,
    zh: bool,
) -> Vec<StyledDecoration> {
    let mut decos = Vec::new();
    let mut last_commit: Option<&str> = None;

    for blame in &entry.sorted_lines {
        let meta = entry
            .line_meta
            .get(blame.line as usize)
            .copied()
            .unwrap_or_default();
        if cfg.inline_blame_hide_on_blank_line && meta.is_blank {
            continue;
        }
        if mode == InlineBlameDisplayMode::CommitBlocks {
            if last_commit == Some(blame.commit.as_str()) {
                continue;
            }
            last_commit = Some(blame.commit.as_str());
        }
        decos.push(build_styled_decoration(
            meta.utf16_len,
            blame,
            hover.markdown(blame, entry.commits.get(&blame.commit), now, zh),
            mode,
            cfg,
            now,
            zh,
        ));
        if decos.len() >= MAX_PREPOPULATED_DECORATIONS {
            break;
        }
    }
    decos
}

/// 单遍扫描文档每行的 UTF-16 长度与是否为空白行，供光标快速定位和预铺复用。
pub fn compute_line_meta(text: &str) -> Vec<LineMeta> {
    let mut meta = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0usize;

    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            let end = if idx > start && bytes[idx - 1] == b'\r' {
                idx - 1
            } else {
                idx
            };
            meta.push(slice_line_meta(&text[start..end]));
            start = idx + 1;
        }
    }
    if start < bytes.len() || text.ends_with('\n') {
        let mut end = bytes.len();
        if end > start && bytes[end - 1] == b'\r' {
            end -= 1;
        }
        meta.push(slice_line_meta(&text[start..end]));
    }
    meta
}

fn slice_line_meta(line: &str) -> LineMeta {
    let utf16_len = if line.is_ascii() {
        line.len() as u32
    } else {
        line.encode_utf16().count() as u32
    };
    LineMeta {
        utf16_len,
        is_blank: line.trim().is_empty(),
    }
}

fn exceeds_max_lines(text: &str, max_lines: usize) -> bool {
    if text.is_empty() {
        return false;
    }
    let mut lines = 1usize;
    for &b in text.as_bytes() {
        if b == b'\n' {
            lines += 1;
            if lines > max_lines {
                return true;
            }
        }
    }
    false
}

fn fetch_line_blame_quiet(
    cache: &mut BlameCache,
    project: &Project,
    path: &str,
    line0: u32,
) -> Option<BlameLine> {
    // 调用处已核对当前文档版本，不重复跨宿主读取全文。
    cache.ensure_file_cached(project, path).ok()?;
    cache.get_cached_line(path, line0).cloned()
}

/// 从本次调用的文本编辑器获取路径和 0-based 行号；没有编辑器时返回 `None`。
fn editor_line_location(ctx: &Invocation) -> Option<(String, u32)> {
    let editor = ctx.editor()?;
    let line0 = editor
        .selections()
        .ok()
        .and_then(|s| s.first().map(|r| r.start.line))
        .unwrap_or(0);
    Some((editor.path(), line0))
}

/// 优先读取当前聚焦编辑器的路径与行号；状态栏失焦触发命令时回退到最近记录的活跃行。
pub fn resolve_active_line_location(
    cache: &BlameCache,
    ctx: &Invocation,
) -> Option<(String, u32)> {
    editor_line_location(ctx).or_else(|| cache.last_active_location())
}

/// 命令：`show-blame-details`（弹出当前行提交摘要与操作面板）。
pub fn show_blame_details(
    cache: &mut BlameCache,
    ctx: &Invocation,
    cfg: &Config,
    zh: bool,
) -> Result<(), Error> {
    let Some(project) = ctx.project() else {
        return Ok(());
    };
    // 直接调用命令可能绕过清单的 when 条件，不能展示已关闭文件的历史位置。
    let Some((path, line0)) = editor_line_location(ctx) else {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "请先聚焦一个文本编辑器", "Focus a text editor first"),
        );
        return Ok(());
    };

    let Some(blame) = cache.line_for_command(ctx, &project, &path, line0)? else {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "当前行暂无 Blame 记录", "No blame information for current line"),
        );
        return Ok(());
    };

    if is_uncommitted(&blame.commit) {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "当前行为尚未提交的本地修改", "Current line has uncommitted local changes"),
        );
        return Ok(());
    }

    let now = now_unix_secs();
    let short: String = blame.commit.chars().take(8).collect();
    let title = format!(
        "{} · {} ({})",
        short,
        blame.author,
        format_relative(blame.date, now, zh)
    );
    let items = vec![
        PickItem::new("copy-hash", tr(zh, "复制 Commit Hash", "Copy Commit Hash"))
            .description(&blame.commit),
        PickItem::new(
            "show-diff",
            tr(zh, "查看此 Commit 修改的文件", "Show Files Changed in Commit"),
        )
        .description(&blame.summary),
        PickItem::new(
            "open-commit",
            tr(zh, "在远程仓库打开此 Commit", "Open Commit in Remote Repository"),
        ),
        PickItem::new(
            "open-line",
            tr(zh, "在远程仓库打开当前行", "Open Current Line in Remote Repository"),
        ),
        PickItem::new(
            "toggle-inline",
            tr(zh, "切换行尾 Inline Blame 显示", "Toggle Inline Blame Display"),
        ),
    ];

    let Some(choice) = host::pick(&title, &items)? else {
        return Ok(());
    };

    match choice.as_str() {
        "copy-hash" => copy_hash_or_prompt(&blame.commit, zh),
        "show-diff" => show_commit_diff_for_hash(&project, &path, &blame.commit, zh),
        "open-commit" => open_commit_remote(&project, &path, &blame.commit, cfg, zh),
        "open-line" => crate::remote::handle_file_remote_command(
            ctx,
            cfg,
            false,
            zh,
            cache.last_active_location(),
        ),
        "toggle-inline" => {
            cache.set_inline_hidden(!cache.runtime_inline_hidden);
            if let Some(editor) = ctx.editor()
                && let Ok(doc) = editor.document()
            {
                let _ = update_editor_blame(
                    cache,
                    &project,
                    &path,
                    &doc.text,
                    doc.version,
                    line0,
                    true,
                    cfg,
                    zh,
                );
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// 命令：`copy-line-commit-hash`。
pub fn copy_line_commit_hash(cache: &mut BlameCache, ctx: &Invocation, zh: bool) -> Result<(), Error> {
    let Some(project) = ctx.project() else {
        return Ok(());
    };
    let Some((path, line0)) = resolve_active_line_location(cache, ctx) else {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "请先打开或聚焦代码文件", "Open or focus a file first"),
        );
        return Ok(());
    };
    let Some(blame) = cache.line_for_command(ctx, &project, &path, line0)? else {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "当前行暂无 Blame 记录", "No blame information for current line"),
        );
        return Ok(());
    };
    if is_uncommitted(&blame.commit) {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "当前行尚未提交", "Current line is not committed yet"),
        );
        return Ok(());
    }
    copy_hash_or_prompt(&blame.commit, zh)
}

fn copy_hash_or_prompt(hash: &str, zh: bool) -> Result<(), Error> {
    match host::copy_to_clipboard(hash) {
        Ok(()) => {
            host::notify(
                NotificationLevel::Info,
                "OiGitToolBox",
                &format!("{}: {hash}", tr(zh, "已复制 Commit Hash", "Copied Commit Hash")),
            );
            Ok(())
        }
        Err(Error::Denied(_)) => {
            let _ = host::input(
                tr(
                    zh,
                    "未授予 `clipboard` 权限，请手动复制 Hash：",
                    "Optional capability `clipboard` not granted; copy hash manually:",
                ),
                Some(hash),
            );
            Ok(())
        }
        Err(e) => Err(e),
    }
}

/// 命令：`open-commit-in-remote`（直接跳浏览器模式）。
pub fn open_current_line_commit_in_remote(
    cache: &mut BlameCache,
    ctx: &Invocation,
    cfg: &Config,
    zh: bool,
) -> Result<(), Error> {
    let Some(project) = ctx.project() else {
        return Ok(());
    };
    let Some((path, line0)) = resolve_active_line_location(cache, ctx) else {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "请先打开或聚焦代码文件", "Open or focus a file first"),
        );
        return Ok(());
    };
    let Some(blame) = cache.line_for_command(ctx, &project, &path, line0)? else {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "当前行暂无 Blame 记录", "No blame information for current line"),
        );
        return Ok(());
    };
    if is_uncommitted(&blame.commit) {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "当前行尚未提交", "Current line is not committed yet"),
        );
        return Ok(());
    }
    open_commit_remote(&project, &path, &blame.commit, cfg, zh)
}

fn open_commit_remote(
    project: &Project,
    path: &str,
    commit: &str,
    cfg: &Config,
    zh: bool,
) -> Result<(), Error> {
    let remotes = match project.vcs_repository_at(path)? {
        Some(info) => info.remotes,
        None => project.vcs_remotes().unwrap_or_default(),
    };
    let resolved = resolve_all_remotes(&remotes, &cfg.custom_hosting_mappings);
    if resolved.is_empty() {
        host::notify(
            NotificationLevel::Warning,
            "OiGitToolBox",
            tr(
                zh,
                "未识别到受支持的远程仓库平台，可在设置中配置自定义域名映射",
                "Unsupported remote hosting platform. You can add a custom domain mapping in Settings.",
            ),
        );
        return Ok(());
    }
    let Some(remote) = choose_remote(resolved, zh)? else {
        return Ok(());
    };
    host::open_url(&remote.commit_url(commit))
}

/// 命令：`show-commit-diff`（查看当前行所属 Commit 修改的文件并对比 Diff）。
pub fn show_commit_diff_command(
    cache: &mut BlameCache,
    ctx: &Invocation,
    zh: bool,
) -> Result<(), Error> {
    let Some(project) = ctx.project() else {
        return Ok(());
    };
    let Some((path, line0)) = resolve_active_line_location(cache, ctx) else {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "请先打开或聚焦代码文件", "Open or focus a file first"),
        );
        return Ok(());
    };
    let Some(blame) = cache.line_for_command(ctx, &project, &path, line0)? else {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "当前行暂无 Blame 记录", "No blame information for current line"),
        );
        return Ok(());
    };
    if is_uncommitted(&blame.commit) {
        // 未提交行直接打开工作区相对 HEAD 的 Diff
        if let Ok(Some(diff)) = project.vcs_diff(Some(&path), None) {
            let current = ctx
                .editor()
                .and_then(|ed| ed.document().ok())
                .map(|d| d.text)
                .or_else(|| project.read_file(&path).ok())
                .unwrap_or_default();
            host::open_file_diff(
                &FileDiff {
                    left: None,
                    right: Some(format!("Working tree vs HEAD\n\n{diff}\n\n---\n{current}")),
                    left_label: Some("HEAD".into()),
                    right_label: Some("Working Tree".into()),
                    title: Some(format!("Uncommitted changes: {path}")),
                },
                Some(&path),
            )?;
        } else {
            host::notify(
                NotificationLevel::Info,
                "OiGitToolBox",
                tr(zh, "当前文件没有未提交的工作区改动", "No uncommitted working tree changes"),
            );
        }
        return Ok(());
    }
    show_commit_diff_for_hash(&project, &path, &blame.commit, zh)
}

/// 预览与文件选择器共用一次 Git 扫描。改名的旧路径仅供本地读取父提交。
#[derive(Clone, Debug, serde::Serialize)]
pub struct CommitFileChange {
    pub status: String,
    pub path: String,
    #[serde(skip)]
    previous_path: Option<String>,
}

/// 读取提交相对父版本的文件变更。首次提交按空树比较，命令失败或记录不完整时返回错误。
pub(crate) fn read_commit_changes(
    project: &Project,
    repo_root: &str,
    commit: &str,
) -> Result<Vec<CommitFileChange>, GitCliError> {
    let output = run_git_in_repo(
        project,
        repo_root,
        &[
            "diff-tree",
            "--root",
            "--no-commit-id",
            "--name-status",
            "--find-renames",
            "-r",
            "-z",
            commit,
            "--",
        ],
    )?;
    parse_commit_changes(&output)
}

/// Git 允许文件名含换行、制表符和首尾空格。只用 NUL 划分字段，拒绝截断的路径。
fn parse_commit_changes(output: &str) -> Result<Vec<CommitFileChange>, GitCliError> {
    let malformed =
        || GitCliError::Failed("Incomplete git diff-tree --name-status -z output".into());
    if !output.is_empty() && !output.ends_with('\0') {
        return Err(malformed());
    }
    let mut fields = output.split_terminator('\0');
    let mut files = Vec::new();
    while let Some(status) = fields.next() {
        if status.is_empty() {
            return Err(malformed());
        }
        let mut read_path = || {
            fields
                .next()
                .filter(|path| !path.is_empty())
                .map(str::to_owned)
                .ok_or_else(malformed)
        };
        let previous_path = if status.starts_with(['R', 'C']) {
            Some(read_path()?)
        } else {
            None
        };
        files.push(CommitFileChange {
            status: status.to_string(),
            path: read_path()?,
            previous_path,
        });
    }
    Ok(files)
}

/// 兼容原有调用方，返回状态与相对路径。改名时使用新路径，读取错误原样返回。
pub fn list_commit_changed_files(
    project: &Project,
    repo_root: &str,
    commit: &str,
) -> Result<Vec<(String, String)>, GitCliError> {
    Ok(read_commit_changes(project, repo_root, commit)?
        .into_iter()
        .map(|file| (file.status, file.path))
        .collect())
}

/// 按提交清单查找指定文件并打开双栏 Diff，保留原有的路径调用接口。
pub fn show_commit_diff_for_file(
    project: &Project,
    repo_root: &str,
    commit: &str,
    chosen_rel: &str,
    zh: bool,
) -> Result<(), Error> {
    match read_commit_changes(project, repo_root, commit) {
        Ok(files) => {
            if let Some(file) = files.iter().find(|file| file.path == chosen_rel) {
                return show_change_diff(project, repo_root, commit, file, zh);
            }
            host::notify(
                NotificationLevel::Warning,
                "OiGitToolBox",
                tr(
                    zh,
                    "该提交中未找到此文件变更",
                    "File change not found in this commit",
                ),
            );
        }
        Err(err) => notify_git_cli_error(&err, zh),
    }
    Ok(())
}

/// 按实际状态读取两侧内容。仅新增和删除允许缺少一侧，读取失败时提示并停止展示。
pub(crate) fn show_change_diff(
    project: &Project,
    repo_root: &str,
    commit: &str,
    file: &CommitFileChange,
    zh: bool,
) -> Result<(), Error> {
    let short: String = commit.chars().take(8).collect();
    let old_path = file.previous_path.as_ref().unwrap_or(&file.path);
    let load_sides = || -> Result<_, GitCliError> {
        let left = (file.status != "A")
            .then(|| {
                run_git_in_repo(
                    project,
                    repo_root,
                    &["show", &format!("{commit}^:{old_path}")],
                )
            })
            .transpose()?;
        let right = (file.status != "D")
            .then(|| {
                run_git_in_repo(
                    project,
                    repo_root,
                    &["show", &format!("{commit}:{}", file.path)],
                )
            })
            .transpose()?;
        Ok((left, right))
    };
    let (left, right) = match load_sides() {
        Ok(sides) => sides,
        Err(err) => {
            notify_git_cli_error(&err, zh);
            return Ok(());
        }
    };
    host::open_file_diff(
        &FileDiff {
            left,
            right,
            left_label: Some(format!("{short}^")),
            right_label: Some(short),
            title: Some(file.path.clone()),
        },
        Some(&file.path),
    )
}

fn show_commit_diff_for_hash(
    project: &Project,
    file_path: &str,
    commit: &str,
    zh: bool,
) -> Result<(), Error> {
    let repo_root = project
        .vcs_repository_at(file_path)?
        .map(|r| r.root)
        .or_else(|| project.root().ok())
        .unwrap_or_default();

    let files = match read_commit_changes(project, &repo_root, commit) {
        Ok(f) => f,
        Err(err) => {
            notify_git_cli_error(&err, zh);
            return Ok(());
        }
    };
    let items: Vec<PickItem> = files
        .iter()
        .map(|file| PickItem::new(&file.path, &file.path).description(&file.status))
        .collect();
    if items.is_empty() {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "该提交没有文件变更", "No changed files in this commit"),
        );
        return Ok(());
    }

    let short: String = commit.chars().take(8).collect();
    let title = format!("{} ({short})", tr(zh, "选择要对比的文件", "Select file to diff"));
    let Some(chosen_rel) = host::pick(&title, &items)? else {
        return Ok(());
    };
    let Some(file) = files.iter().find(|file| file.path == chosen_rel) else {
        return Ok(());
    };
    show_change_diff(project, &repo_root, commit, file, zh)
}

/// Code Vision（Inlay Hints）：仅读取已缓存的 Blame 数据，绝对不阻塞编辑器编辑路径。
pub fn compute_code_vision_hints(
    cache: &BlameCache,
    doc: &InlayDocument,
    range: Range,
    cfg: &Config,
    now_secs: i64,
    zh: bool,
) -> Vec<InlayHint> {
    if !cfg.enabled || !cfg.code_vision_enabled {
        return Vec::new();
    }
    let Some(entry) = cache.get_cached_entry(&doc.path) else {
        return Vec::new();
    };

    let mut hints = Vec::new();
    for (idx, raw_line) in doc.text.lines().enumerate() {
        let line0 = idx as u32;
        if line0 < range.start.line || line0 > range.end.line {
            continue;
        }
        if !is_declaration_line(raw_line, &doc.language) {
            continue;
        }
        let Some(blame) = entry.by_line.get(&line0) else {
            continue;
        };
        if is_uncommitted(&blame.commit) {
            continue;
        }
        let rel_time = format_relative(blame.date, now_secs, zh);
        let issues = if cache.compiled_issues.is_empty() {
            extract_issues(&blame.summary, &cfg.issue_rules)
        } else {
            extract_issues_compiled(&blame.summary, &cache.compiled_issues)
        };
        let mut label = format!("🕒 {rel_time}");
        if let Some(first_issue) = issues.first() {
            label.push_str(&format!(" · {}", first_issue.text));
        }

        let indent = raw_line
            .chars()
            .take_while(|c| c.is_whitespace())
            .map(|c| c.len_utf16() as u32)
            .sum();
        let tooltip = format!(
            "{} · {} ({})\n{}",
            blame.commit.chars().take(8).collect::<String>(),
            blame.author,
            format_datetime(blame.date),
            blame.summary
        );
        hints.push(
            InlayHint::new(Position::new(line0, indent), label)
                .kind(InlayKind::Other)
                .tooltip(tooltip)
                .padding_right(),
        );
        if hints.len() >= 40 {
            break;
        }
    }
    hints
}

fn is_declaration_line(line: &str, language: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.is_empty()
        || trimmed.starts_with("//")
        || trimmed.starts_with('#')
        || trimmed.starts_with("/*")
        || trimmed.starts_with('*')
    {
        return false;
    }
    let _ = language;
    const PREFIXES: &[&str] = &[
        "pub fn ",
        "pub async fn ",
        "fn ",
        "async fn ",
        "pub struct ",
        "struct ",
        "pub enum ",
        "enum ",
        "pub trait ",
        "trait ",
        "impl ",
        "public class ",
        "public interface ",
        "public enum ",
        "class ",
        "interface ",
        "fun ",
        "suspend fun ",
        "func ",
        "export function ",
        "export async function ",
        "export class ",
        "function ",
        "async function ",
        "def ",
        "async def ",
    ];
    PREFIXES.iter().any(|p| trimmed.starts_with(p))
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::IssueRule;

    /// 不把进程的半条记录当成另一个文件名。
    #[test]
    fn diff_tree_requires_complete_nul_records() {
        assert!(parse_commit_changes("").unwrap().is_empty());
        for output in ["M\0file", "D\0", "R098\0old\0", "A\0\0", "\0bad\0"] {
            assert!(parse_commit_changes(output).is_err(), "{output:?}");
        }
    }

    #[test]
    fn hover_cache_tracks_relative_time_language_and_size_limits() {
        let mut hover = HoverCache {
            remote: None,
            rules: Vec::new(),
            by_commit: HashMap::new(),
        };
        let mut line = BlameLine {
            line: 1,
            commit: "a1234567".into(),
            author: "Alice".into(),
            date: 1_700_000_017,
            summary: "test".into(),
        };
        let first = hover.markdown(&line, None, line.date + 59, true);
        assert!(first.contains("刚刚"));
        line.line = 2;
        assert_eq!(hover.markdown(&line, None, line.date + 59, true), first);
        assert_eq!(hover.by_commit.len(), 1);
        assert!(
            hover
                .markdown(&line, None, line.date + 60, true)
                .contains("1 分钟前")
        );
        assert!(
            hover
                .markdown(&line, None, line.date + 60, false)
                .contains("1 minute ago")
        );

        for number in 0..=MAX_CACHED_HOVERS {
            line.commit = format!("b{number:07x}");
            let markdown = hover.markdown(&line, None, line.date, false);
            assert!(markdown.contains(&line.commit));
            assert!(hover.by_commit.len() <= MAX_CACHED_HOVERS);
        }
        line.commit = "feedface".into();
        line.summary = "长正文".repeat(MAX_CACHED_HOVER_BYTES / 3);
        let markdown = hover.markdown(&line, None, line.date, true);
        assert!(markdown.contains(&line.summary));
        assert!(!hover.by_commit.contains_key(&line.commit));
    }

    #[test]
    fn repeated_saves_do_not_evict_the_current_file_early() {
        let mut cache = BlameCache::default();
        let path = "/repo/src/active.rs";
        for _ in 0..MAX_CACHED_FILES {
            cache.invalidate_file(path);
            cache.insert(path.into(), vec![]);
        }
        for number in 1..MAX_CACHED_FILES {
            cache.insert(format!("/repo/src/other{number}.rs"), vec![]);
        }
        assert!(cache.is_file_cached(path));
        assert_eq!(cache.entries.len(), MAX_CACHED_FILES);
        cache.insert("/repo/src/next.rs".into(), vec![]);
        assert!(!cache.is_file_cached(path));
        assert_eq!(cache.entries.len(), MAX_CACHED_FILES);
    }

    #[test]
    fn formats_authors_and_inline_labels() {
        assert_eq!(format_author("Jonni Yang", AuthorFormat::Full), "Jonni Yang");
        assert_eq!(format_author("Jonni Yang", AuthorFormat::First), "Jonni");
        assert_eq!(format_author("Jonni Yang", AuthorFormat::Last), "Yang");
        assert_eq!(format_author("Jonni Yang", AuthorFormat::Initials), "JY");

        let cfg = Config::default();
        let line = BlameLine {
            line: 0,
            commit: "1234567890abcdef".into(),
            author: "Jonni Yang".into(),
            date: 1_700_000_000 - 172_800,
            summary: "feat(blame): add inline blame".into(),
        };
        let label = format_inline_label(&line, &cfg, 1_700_000_000, false);
        assert!(label.contains("Jonni Yang, 2 days ago · feat(blame): add inline blame"));

        let uncomm = BlameLine {
            line: 1,
            commit: "0000000000000000".into(),
            author: "You".into(),
            date: 0,
            summary: String::new(),
        };
        assert_eq!(
            format_inline_label(&uncomm, &cfg, 1_700_000_000, true),
            "  尚未提交的修改"
        );
    }

    #[test]
    fn computes_code_vision_only_from_cached_lines() {
        let mut cache = BlameCache::default();
        let mut cfg = Config::default();
        cfg.code_vision_enabled = true;
        cfg.issue_rules = vec![IssueRule {
            pattern: r"PROJ-\d+".into(),
            url_template: "https://jira.example.com/browse/$0".into(),
        }];

        let doc = InlayDocument {
            path: "/repo/src/lib.rs".into(),
            language: "rust".into(),
            version: 1,
            text: "// comment\npub fn hello() {\n    println!(\"hi\");\n}\n".into(),
        };
        // 未命中缓存返回空
        assert!(
            compute_code_vision_hints(
                &cache,
                &doc,
                Range::new(Position::new(0, 0), Position::new(10, 0)),
                &cfg,
                1_700_000_000,
                false
            )
            .is_empty()
        );

        cache.insert(
            "/repo/src/lib.rs".into(),
            vec![BlameLine {
                line: 1,
                commit: "abcdef123456".into(),
                author: "Alice".into(),
                date: 1_700_000_000 - 86_400 * 3,
                summary: "feat: PROJ-42 hello".into(),
            }],
        );
        let hints = compute_code_vision_hints(
            &cache,
            &doc,
            Range::new(Position::new(0, 0), Position::new(10, 0)),
            &cfg,
            1_700_000_000,
            false,
        );
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].position, Position::new(1, 0));
        assert!(hints[0].label.contains("3 days ago"));
        assert!(hints[0].label.contains("PROJ-42"));
    }
}
