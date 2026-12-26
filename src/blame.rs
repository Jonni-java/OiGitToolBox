//! 行级 Inline Blame 装饰、Markdown Hover 详情、Commit 变更对比与 Code Vision。

use std::collections::{HashMap, VecDeque};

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
use crate::git_cli::{notify_git_cli_error, run_git_in_repo};
use crate::remote::{choose_remote, resolve_all_remotes, resolve_primary_remote, RemoteRepo};
use crate::time_fmt::{format_datetime, format_iso_date, format_relative, now_unix_secs};

pub const INLINE_BLAME_SET_ID: &str = "oigittoolbox.inline-blame";
pub const STORAGE_BLAME_MODE_KEY: &str = "inline_blame.display_mode";
pub const STORAGE_BLAME_HIDDEN_KEY: &str = "inline_blame.hidden";
const MAX_CACHED_FILES: usize = 64;
const MAX_PREPOPULATED_DECORATIONS: usize = 10_000;
const UNCOMMITTED_HASH_PREFIX: &str = "00000000";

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
    doc_version: u64,
    line_meta: Vec<LineMeta>,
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
    last_rendered: Option<(String, u32, u64, u64, InlineBlameDisplayMode)>,
    last_prepopulated: Option<(String, u64, u64, InlineBlameDisplayMode)>,
    pub runtime_inline_hidden: bool,
    pub runtime_mode_override: Option<InlineBlameDisplayMode>,
    pub last_caret_line_by_file: HashMap<String, u32>,
    pub last_active_path: Option<String>,
}

impl BlameCache {
    pub fn set_issue_rules(&mut self, rules: &[IssueRule]) {
        self.compiled_issues = compile_issue_rules(rules);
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
        self.last_prepopulated
            .as_ref()
            .is_some_and(|(p, _, ep, m)| p == path && *ep == self.epoch && *m == mode)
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

    pub fn invalidate_all(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.last_rendered = None;
        self.last_prepopulated = None;
    }

    pub fn invalidate_file(&mut self, path: &str) {
        self.entries.remove(path);
        if self
            .last_rendered
            .as_ref()
            .is_some_and(|(p, _, _, _, _)| p == path)
        {
            self.last_rendered = None;
        }
        if self
            .last_prepopulated
            .as_ref()
            .is_some_and(|(p, _, _, _)| p == path)
        {
            self.last_prepopulated = None;
        }
    }

    pub fn clear_rendered_state(&mut self) {
        self.last_rendered = None;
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

    pub fn get_or_fetch_line(
        &mut self,
        project: &Project,
        path: &str,
        line0: u32,
    ) -> Result<Option<BlameLine>, Error> {
        if let Some(line) = self.get_cached_line(path, line0) {
            return Ok(Some(line.clone()));
        }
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

    /// 光标停稳 (`settled = true`) 后惰性加载提交完整信息，用于补齐 Hover 正文与作者邮箱。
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
            return !entry.commits.is_empty();
        }
        false
    }

    pub fn insert(&mut self, path: String, mut lines: Vec<BlameLine>) {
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
                doc_version: 0,
                line_meta: Vec::new(),
            },
        );
    }

    fn sync_line_meta(&mut self, path: &str, text: &str, doc_version: u64) {
        if let Some(entry) = self.entries.get_mut(path)
            && entry.epoch == self.epoch
        {
            if !entry.line_meta.is_empty() && entry.doc_version == doc_version {
                return;
            }
            entry.line_meta = compute_line_meta(text);
            entry.doc_version = doc_version;
        }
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
    if let Some(tpl) = remote.and_then(RemoteRepo::issue_url_template)
        && let Ok(re) = Regex::new(r"#(\d+)\b")
    {
        rules.push(CompiledIssueRule {
            regex: re,
            url_template: tpl,
        });
    }
    rules
}

/// 构建悬停 Markdown 详情卡片。
pub fn build_markdown_hover(
    line: &BlameLine,
    commit_detail: Option<&CommitInfo>,
    remote: Option<&RemoteRepo>,
    compiled_issues: &[CompiledIssueRule],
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

    let rules = effective_issue_rules(compiled_issues, remote);
    let short_hash: String = line.commit.chars().take(8).collect();
    let raw_subject = commit_detail
        .map(|c| c.subject.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(line.summary.as_str());
    let linked_subject = linkify_issues_markdown_compiled(raw_subject, &rules);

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
        let linked_body = linkify_issues_markdown_compiled(c.body.trim(), &rules);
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

fn build_styled_decoration(
    line0: u32,
    utf16_len: u32,
    blame: &BlameLine,
    commit_detail: Option<&CommitInfo>,
    remote: Option<&RemoteRepo>,
    compiled_issues: &[CompiledIssueRule],
    cfg: &Config,
    now: i64,
    zh: bool,
) -> StyledDecoration {
    let after_label = format_inline_label(blame, cfg, now, zh);
    let md_hover = build_markdown_hover(
        blame,
        commit_detail,
        remote,
        compiled_issues,
        now,
        zh,
    );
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
        hover: Some(after_label.trim().to_string()),
        after: Some(after_label),
        markdown_hover: Some(md_hover),
        colors,
    }
}

/// 切换/打开文件或全量刷新时调用：根据当前显示模式（单行 / 0ms 提交块 / 0ms 全行）更新装饰。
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
    cache.last_active_path = Some(path.to_string());
    cache.last_caret_line_by_file.insert(path.to_string(), line0);
    let mode = cache.effective_mode(cfg);

    if !cfg.enabled || !cfg.inline_blame_enabled || cache.runtime_inline_hidden {
        let render_key = (path.to_string(), line0, doc_version, cache.epoch, mode);
        if cache.last_rendered.as_ref() == Some(&render_key) {
            return BlameUpdate::Unchanged;
        }
        let _ = host::clear_decorations(INLINE_BLAME_SET_ID);
        cache.last_rendered = Some(render_key);
        cache.last_prepopulated = None;
        let quiet = if allow_fetch || cache.is_file_cached(path) {
            fetch_line_blame_quiet(cache, project, path, line0)
        } else {
            None
        };
        return BlameUpdate::Updated(quiet);
    }

    if exceeds_max_lines(text, cfg.inline_blame_max_lines) {
        let _ = host::clear_decorations(INLINE_BLAME_SET_ID);
        cache.last_rendered = Some((path.to_string(), line0, doc_version, cache.epoch, mode));
        cache.last_prepopulated = None;
        return BlameUpdate::Updated(None);
    }

    // 文档版本变化（用户在编辑器中新增/修改/撤销行）且允许拉取时，失效旧缓存以获取含未保存行的新 Blame
    if allow_fetch
        && let Some(entry) = cache.get_cached_entry(path)
        && entry.doc_version != 0
        && entry.doc_version != doc_version
    {
        cache.invalidate_file(path);
    }

    if !cache.is_file_cached(path) {
        if !allow_fetch {
            return BlameUpdate::Unchanged;
        }
        if cache.ensure_file_cached(project, path).is_err() {
            let _ = host::clear_decorations(INLINE_BLAME_SET_ID);
            cache.last_rendered = Some((path.to_string(), line0, doc_version, cache.epoch, mode));
            cache.last_prepopulated = None;
            return BlameUpdate::Updated(None);
        }
    }
    cache.sync_line_meta(path, text, doc_version);

    match mode {
        InlineBlameDisplayMode::CurrentLine => {
            render_single_line_from_cache(cache, project, path, doc_version, line0, cfg, zh, false)
        }
        InlineBlameDisplayMode::CommitBlocks | InlineBlameDisplayMode::AllLines => {
            render_prepopulated_blame(cache, project, path, doc_version, line0, mode, cfg, zh)
        }
    }
}

/// 高频 `CaretMoved` 专用极速入口：
/// - `CommitBlocks` / `AllLines` 模式下，若当前文件尚未预铺（例如 IDE 重启后直接点击恢复的已打开标签页），
///   首次收到 `CaretMoved` 时补齐整文件预铺；此后移动均不重绘编辑器装饰（真正 0ms 响应），仅在 `settled == true` 时刷新状态栏。
/// - `CurrentLine` 模式下，命中缓存时在 `settled == false` 阶段免 `editor.document()`、免 `vcs_log()` O(1) 秒出装饰；
///   在 `settled == true` 时再同步文档版本与惰性拉取完整 Commit Hover 信息。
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
    cache.last_active_path = Some(path.to_string());
    cache.last_caret_line_by_file.insert(path.to_string(), line0);
    let mode = cache.effective_mode(cfg);

    if mode != InlineBlameDisplayMode::CurrentLine {
        // IDE 重启恢复已打开标签页时可能未重发 FileOpened；首次收到 CaretMoved 时补齐整文件预铺，
        // 预铺完成后后续移动全部走 0ms 短路。
        if cache.is_inline_effectively_enabled(cfg)
            && !cache.is_prepopulated_for(path, mode)
            && let Some(ed) = editor
            && let Ok(doc) = ed.document()
        {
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
        }
        if !settled {
            return BlameUpdate::Unchanged;
        }
        let line_blame = cache
            .get_cached_line(path, line0)
            .cloned()
            .or_else(|| fetch_line_blame_quiet(cache, project, path, line0));
        return BlameUpdate::Updated(line_blame);
    }

    if !settled && cache.is_file_cached(path) && cache.has_line_meta(path) {
        let doc_version = cache
            .get_cached_entry(path)
            .map(|e| e.doc_version)
            .unwrap_or(0);
        if !cfg.enabled || !cfg.inline_blame_enabled || cache.runtime_inline_hidden {
            return BlameUpdate::Unchanged;
        }
        return match render_single_line_from_cache(
            cache,
            project,
            path,
            doc_version,
            line0,
            cfg,
            zh,
            false,
        ) {
            BlameUpdate::Updated(_) => BlameUpdate::CaretRenderedOnly,
            other => other,
        };
    }

    let Some(ed) = editor else {
        return BlameUpdate::Unchanged;
    };
    let Ok(doc) = ed.document() else {
        return BlameUpdate::Unchanged;
    };

    let was_cached = cache.is_file_cached(path);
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

    if settled && (was_cached || cache.is_file_cached(path)) && cache.ensure_commits_loaded(project, path) {
        return render_single_line_from_cache(
            cache,
            project,
            path,
            doc.version,
            line0,
            cfg,
            zh,
            true,
        );
    }

    // settled=false 阶段可能已先写入 last_rendered 并将状态吞为 CaretRenderedOnly，
    // 光标停稳时若装饰未变（Unchanged），仍需把当前行 Blame 返回给状态栏与底部衍生菜单，避免卡在旧行/未提交行状态。
    if settled && matches!(res, BlameUpdate::Unchanged) {
        let line_blame = cache
            .get_cached_line(path, line0)
            .cloned()
            .or_else(|| fetch_line_blame_quiet(cache, project, path, line0));
        return BlameUpdate::Updated(line_blame);
    }

    res
}

fn render_single_line_from_cache(
    cache: &mut BlameCache,
    project: &Project,
    path: &str,
    doc_version: u64,
    line0: u32,
    cfg: &Config,
    zh: bool,
    force_refresh_hover: bool,
) -> BlameUpdate {
    let mode = InlineBlameDisplayMode::CurrentLine;
    let render_key = (path.to_string(), line0, doc_version, cache.epoch, mode);
    if !force_refresh_hover && cache.last_rendered.as_ref() == Some(&render_key) {
        return BlameUpdate::Unchanged;
    }

    if !cfg.enabled || !cfg.inline_blame_enabled || cache.runtime_inline_hidden {
        let _ = host::clear_decorations(INLINE_BLAME_SET_ID);
        cache.last_rendered = Some(render_key);
        return BlameUpdate::Updated(cache.get_cached_line(path, line0).cloned());
    }

    let (utf16_len, is_blank, blame_opt, commit_detail) = {
        let Some(entry) = cache.get_cached_entry(path) else {
            return BlameUpdate::Unchanged;
        };
        if entry.line_meta.len() > cfg.inline_blame_max_lines {
            let _ = host::clear_decorations(INLINE_BLAME_SET_ID);
            cache.last_rendered = Some(render_key);
            return BlameUpdate::Updated(None);
        }
        let meta = entry.line_meta.get(line0 as usize).copied().unwrap_or_default();
        let blame_opt = entry.by_line.get(&line0).cloned();
        let commit_detail = blame_opt
            .as_ref()
            .filter(|b| !is_uncommitted(&b.commit))
            .and_then(|b| entry.commits.get(&b.commit))
            .cloned();
        (meta.utf16_len, meta.is_blank, blame_opt, commit_detail)
    };

    if cfg.inline_blame_hide_on_blank_line && is_blank {
        let _ = host::clear_decorations(INLINE_BLAME_SET_ID);
        cache.last_rendered = Some(render_key);
        return BlameUpdate::Updated(blame_opt);
    }

    let Some(blame) = blame_opt else {
        let _ = host::clear_decorations(INLINE_BLAME_SET_ID);
        cache.last_rendered = Some(render_key);
        return BlameUpdate::Updated(None);
    };

    let now = now_unix_secs();
    let remote = cache.get_or_fetch_remote(project, cfg);
    let deco = build_styled_decoration(
        line0,
        utf16_len,
        &blame,
        commit_detail.as_ref(),
        remote.as_ref(),
        &cache.compiled_issues,
        cfg,
        now,
        zh,
    );
    let _ = host::set_styled_decorations(path, INLINE_BLAME_SET_ID, &[deco]);
    cache.last_rendered = Some(render_key);
    cache.last_prepopulated = None;
    BlameUpdate::Updated(Some(blame))
}

/// 0ms 预铺渲染：按 `CommitBlocks` 或 `AllLines` 一次性设置整文件装饰。
fn render_prepopulated_blame(
    cache: &mut BlameCache,
    project: &Project,
    path: &str,
    doc_version: u64,
    line0: u32,
    mode: InlineBlameDisplayMode,
    cfg: &Config,
    zh: bool,
) -> BlameUpdate {
    let prepop_key = (path.to_string(), doc_version, cache.epoch, mode);
    if cache.last_prepopulated.as_ref() == Some(&prepop_key) {
        return BlameUpdate::Updated(cache.get_cached_line(path, line0).cloned());
    }

    let remote = cache.get_or_fetch_remote(project, cfg);
    let now = now_unix_secs();

    let decorations = {
        let Some(entry) = cache.get_cached_entry(path) else {
            return BlameUpdate::Unchanged;
        };
        if entry.line_meta.len() > cfg.inline_blame_max_lines {
            let _ = host::clear_decorations(INLINE_BLAME_SET_ID);
            cache.last_prepopulated = Some(prepop_key);
            return BlameUpdate::Updated(None);
        }
        collect_prepopulated_decorations(
            entry,
            remote.as_ref(),
            &cache.compiled_issues,
            mode,
            cfg,
            now,
            zh,
        )
    };

    let _ = host::set_styled_decorations(path, INLINE_BLAME_SET_ID, &decorations);
    cache.last_prepopulated = Some(prepop_key);
    cache.last_rendered = None;
    BlameUpdate::Updated(cache.get_cached_line(path, line0).cloned())
}

fn collect_prepopulated_decorations(
    entry: &CachedFileBlame,
    remote: Option<&RemoteRepo>,
    compiled_issues: &[CompiledIssueRule],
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
        let commit_detail = if !is_uncommitted(&blame.commit) {
            entry.commits.get(&blame.commit)
        } else {
            None
        };
        decos.push(build_styled_decoration(
            blame.line,
            meta.utf16_len,
            blame,
            commit_detail,
            remote,
            compiled_issues,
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
    cache.get_or_fetch_line(project, path, line0).ok().flatten()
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

    let Some(blame) = cache.get_or_fetch_line(&project, &path, line0)? else {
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
    let Some(blame) = cache.get_or_fetch_line(&project, &path, line0)? else {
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
    let Some(blame) = cache.get_or_fetch_line(&project, &path, line0)? else {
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
    let Some(blame) = cache.get_or_fetch_line(&project, &path, line0)? else {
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

/// 列出指定 Commit 修改的文件清单 `(状态, 相对路径)`。
pub fn list_commit_changed_files(
    project: &Project,
    repo_root: &str,
    commit: &str,
) -> Result<Vec<(String, String)>, crate::git_cli::GitCliError> {
    let output = run_git_in_repo(
        project,
        repo_root,
        &["diff-tree", "--no-commit-id", "--name-status", "-r", commit],
    )?;
    let mut files = Vec::new();
    for line in output.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let mut parts = line.splitn(2, '\t');
        let status = parts.next().unwrap_or("M").trim();
        let rel = parts.next().unwrap_or("").trim();
        if !rel.is_empty() {
            files.push((status.to_string(), rel.to_string()));
        }
    }
    Ok(files)
}

/// 打开指定 Commit 中单个变更文件的原生双栏 Diff。
pub fn show_commit_diff_for_file(
    project: &Project,
    repo_root: &str,
    commit: &str,
    chosen_rel: &str,
    zh: bool,
) -> Result<(), Error> {
    let short: String = commit.chars().take(8).collect();
    let before = run_git_in_repo(project, repo_root, &["show", &format!("{commit}^:{chosen_rel}")]).ok();
    let after = run_git_in_repo(project, repo_root, &["show", &format!("{commit}:{chosen_rel}")]).ok();
    if before.is_none() && after.is_none() {
        host::notify(
            NotificationLevel::Warning,
            "OiGitToolBox",
            tr(zh, "无法读取该文件的提交内容（可能为二进制文件）", "Could not load file contents for diff"),
        );
        return Ok(());
    }
    host::open_file_diff(
        &FileDiff {
            left: before,
            right: after,
            left_label: Some(format!("{short}^")),
            right_label: Some(short),
            title: Some(chosen_rel.to_string()),
        },
        Some(chosen_rel),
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

    let files = match list_commit_changed_files(project, &repo_root, commit) {
        Ok(f) => f,
        Err(err) => {
            notify_git_cli_error(&err, zh);
            return Ok(());
        }
    };
    let items: Vec<PickItem> = files
        .into_iter()
        .map(|(status, rel)| PickItem::new(&rel, &rel).description(&status))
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
    show_commit_diff_for_file(project, &repo_root, commit, &chosen_rel, zh)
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
