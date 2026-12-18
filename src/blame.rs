//! 行级 Inline Blame 装饰、Markdown Hover 详情、Commit 变更对比与 Code Vision。

use std::collections::{HashMap, VecDeque};

use openidea_plugin::inlay_hints::{Document as InlayDocument, InlayHint, InlayKind};
use openidea_plugin::{
    host, BlameLine, CommitInfo, DecorationColors, Error, FileDiff, Invocation, NotificationLevel,
    PickItem, Position, Project, Range, StyledDecoration,
};

use crate::config::{
    linkify_issues_markdown, tr, AuthorFormat, Config, DateFormat, extract_issues,
};
use crate::git_cli::{notify_git_cli_error, run_git_in_repo};
use crate::remote::{resolve_primary_remote, RemoteRepo};
use crate::time_fmt::{format_datetime, format_iso_date, format_relative, now_unix_secs};

pub const INLINE_BLAME_SET_ID: &str = "oigittoolbox.inline-blame";
const MAX_CACHED_FILES: usize = 64;
const UNCOMMITTED_HASH_PREFIX: &str = "00000000";

#[derive(Clone, Debug)]
struct CachedFileBlame {
    epoch: u64,
    lines: Vec<BlameLine>,
}

/// 文件级 Blame 内存缓存（带容量上限以防止长会话内存持续增长）。
#[derive(Default)]
pub struct BlameCache {
    epoch: u64,
    order: VecDeque<String>,
    entries: HashMap<String, CachedFileBlame>,
    pub runtime_inline_hidden: bool,
    pub last_caret_line_by_file: HashMap<String, u32>,
}

impl BlameCache {
    pub fn invalidate_all(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }

    pub fn invalidate_file(&mut self, path: &str) {
        self.entries.remove(path);
    }

    pub fn get_cached(&self, path: &str) -> Option<&[BlameLine]> {
        let entry = self.entries.get(path)?;
        if entry.epoch == self.epoch {
            Some(&entry.lines)
        } else {
            None
        }
    }

    pub fn get_or_fetch(&mut self, project: &Project, path: &str) -> Result<Vec<BlameLine>, Error> {
        if let Some(lines) = self.get_cached(path) {
            return Ok(lines.to_vec());
        }
        let lines = project.vcs_blame(path)?;
        self.insert(path.to_string(), lines.clone());
        Ok(lines)
    }

    pub fn insert(&mut self, path: String, lines: Vec<BlameLine>) {
        if !self.entries.contains_key(&path) {
            while self.order.len() >= MAX_CACHED_FILES {
                if let Some(oldest) = self.order.pop_front() {
                    self.entries.remove(&oldest);
                }
            }
            self.order.push_back(path.clone());
        }
        self.entries.insert(path, CachedFileBlame { epoch: self.epoch, lines });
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

/// 构建悬停 Markdown 详情卡片。
pub fn build_markdown_hover(
    line: &BlameLine,
    commit_detail: Option<&CommitInfo>,
    remote: Option<&RemoteRepo>,
    cfg: &Config,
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
    let linked_subject = linkify_issues_markdown(raw_subject, &cfg.issue_rules);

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
        let linked_body = linkify_issues_markdown(c.body.trim(), &cfg.issue_rules);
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

/// 刷新指定文件当前光标行的 Inline Blame 装饰，并返回该行对应的 BlameLine（用于同步状态栏）。
pub fn update_editor_blame(
    cache: &mut BlameCache,
    project: &Project,
    path: &str,
    text: &str,
    line0: u32,
    cfg: &Config,
    zh: bool,
) -> Option<BlameLine> {
    cache.last_caret_line_by_file.insert(path.to_string(), line0);

    if !cfg.enabled || !cfg.inline_blame_enabled || cache.runtime_inline_hidden {
        let _ = host::clear_decorations(INLINE_BLAME_SET_ID);
        return fetch_line_blame_quiet(cache, project, path, line0);
    }

    let line_count = text.lines().count().max(1);
    if line_count > cfg.inline_blame_max_lines {
        let _ = host::clear_decorations(INLINE_BLAME_SET_ID);
        return None;
    }

    let current_line_text = text.lines().nth(line0 as usize).unwrap_or("");
    if cfg.inline_blame_hide_on_blank_line && current_line_text.trim().is_empty() {
        let _ = host::clear_decorations(INLINE_BLAME_SET_ID);
        return fetch_line_blame_quiet(cache, project, path, line0);
    }

    let lines = match cache.get_or_fetch(project, path) {
        Ok(l) => l,
        Err(_) => {
            let _ = host::clear_decorations(INLINE_BLAME_SET_ID);
            return None;
        }
    };
    let Some(blame) = lines.iter().find(|b| b.line == line0).cloned() else {
        let _ = host::clear_decorations(INLINE_BLAME_SET_ID);
        return None;
    };

    let now = now_unix_secs();
    let after_label = format_inline_label(&blame, cfg, now, zh);
    let commit_detail = if !is_uncommitted(&blame.commit) {
        project
            .vcs_log(Some(path), 32)
            .ok()
            .and_then(|list| list.into_iter().find(|c| c.id == blame.commit))
    } else {
        None
    };
    let remote = project
        .vcs_remotes()
        .ok()
        .and_then(|r| resolve_primary_remote(&r, &cfg.custom_hosting_mappings));
    let md_hover = build_markdown_hover(
        &blame,
        commit_detail.as_ref(),
        remote.as_ref(),
        cfg,
        now,
        zh,
    );

    let line_utf16_len: u32 = current_line_text.encode_utf16().count() as u32;
    let range = Range::new(
        Position::new(line0, line_utf16_len),
        Position::new(line0, line_utf16_len),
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

    let deco = StyledDecoration {
        range,
        style,
        hover: Some(after_label.trim().to_string()),
        after: Some(after_label),
        markdown_hover: Some(md_hover),
        colors,
    };
    let _ = host::set_styled_decorations(path, INLINE_BLAME_SET_ID, &[deco]);
    Some(blame)
}

fn fetch_line_blame_quiet(
    cache: &mut BlameCache,
    project: &Project,
    path: &str,
    line0: u32,
) -> Option<BlameLine> {
    let lines = cache.get_or_fetch(project, path).ok()?;
    lines.iter().find(|b| b.line == line0).cloned()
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
    let Some(editor) = ctx.editor() else {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "请先聚焦一个文本编辑器", "Focus a text editor first"),
        );
        return Ok(());
    };
    let path = editor.path();
    let line0 = editor
        .selections()?
        .first()
        .map(|r| r.start.line)
        .unwrap_or(0);

    let lines = cache.get_or_fetch(&project, &path)?;
    let Some(blame) = lines.into_iter().find(|b| b.line == line0) else {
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
        "open-line" => crate::remote::handle_file_remote_command(ctx, cfg, false, zh),
        "toggle-inline" => {
            cache.runtime_inline_hidden = !cache.runtime_inline_hidden;
            if let Ok(doc) = editor.document() {
                let _ = update_editor_blame(cache, &project, &path, &doc.text, line0, cfg, zh);
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// 命令：`copy-line-commit-hash`。
pub fn copy_line_commit_hash(cache: &mut BlameCache, ctx: &Invocation, zh: bool) -> Result<(), Error> {
    let (Some(project), Some(editor)) = (ctx.project(), ctx.editor()) else {
        return Ok(());
    };
    let path = editor.path();
    let line0 = editor.selections()?.first().map(|r| r.start.line).unwrap_or(0);
    let lines = cache.get_or_fetch(&project, &path)?;
    let Some(blame) = lines.into_iter().find(|b| b.line == line0) else {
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

/// 命令：`open-commit-in-remote`。
pub fn open_current_line_commit_in_remote(
    cache: &mut BlameCache,
    ctx: &Invocation,
    cfg: &Config,
    zh: bool,
) -> Result<(), Error> {
    let (Some(project), Some(editor)) = (ctx.project(), ctx.editor()) else {
        return Ok(());
    };
    let path = editor.path();
    let line0 = editor.selections()?.first().map(|r| r.start.line).unwrap_or(0);
    let lines = cache.get_or_fetch(&project, &path)?;
    let Some(blame) = lines.into_iter().find(|b| b.line == line0) else {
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
    let Some(remote) = resolve_primary_remote(&remotes, &cfg.custom_hosting_mappings) else {
        host::notify(
            NotificationLevel::Warning,
            "OiGitToolBox",
            tr(zh, "未找到受支持的远程仓库链接", "No supported remote repository found"),
        );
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
    let (Some(project), Some(editor)) = (ctx.project(), ctx.editor()) else {
        return Ok(());
    };
    let path = editor.path();
    let line0 = editor.selections()?.first().map(|r| r.start.line).unwrap_or(0);
    let lines = cache.get_or_fetch(&project, &path)?;
    let Some(blame) = lines.into_iter().find(|b| b.line == line0) else {
        return Ok(());
    };
    if is_uncommitted(&blame.commit) {
        // 未提交行直接打开工作区相对 HEAD 的 Diff
        if let Ok(Some(diff)) = project.vcs_diff(Some(&path), None) {
            let current = editor.document().map(|d| d.text).unwrap_or_default();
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
        }
        return Ok(());
    }
    show_commit_diff_for_hash(&project, &path, &blame.commit, zh)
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

    let output = match run_git_in_repo(
        project,
        &repo_root,
        &["diff-tree", "--no-commit-id", "--name-status", "-r", commit],
    ) {
        Ok(out) => out,
        Err(err) => {
            notify_git_cli_error(&err, zh);
            return Ok(());
        }
    };

    let mut items = Vec::new();
    for line in output.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let mut parts = line.splitn(2, '\t');
        let status = parts.next().unwrap_or("M").trim();
        let rel = parts.next().unwrap_or("").trim();
        if !rel.is_empty() {
            items.push(PickItem::new(rel, rel).description(status));
        }
    }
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

    let before = run_git_in_repo(project, &repo_root, &["show", &format!("{commit}^:{chosen_rel}")]).ok();
    let after = run_git_in_repo(project, &repo_root, &["show", &format!("{commit}:{chosen_rel}")]).ok();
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
            title: Some(chosen_rel.clone()),
        },
        Some(&chosen_rel),
    )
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
    let Some(blame_lines) = cache.get_cached(&doc.path) else {
        return Vec::new();
    };
    let by_line: HashMap<u32, &BlameLine> =
        blame_lines.iter().map(|b| (b.line, b)).collect();

    let mut hints = Vec::new();
    for (idx, raw_line) in doc.text.lines().enumerate() {
        let line0 = idx as u32;
        if line0 < range.start.line || line0 > range.end.line {
            continue;
        }
        if !is_declaration_line(raw_line, &doc.language) {
            continue;
        }
        let Some(blame) = by_line.get(&line0) else {
            continue;
        };
        if is_uncommitted(&blame.commit) {
            continue;
        }
        let rel_time = format_relative(blame.date, now_secs, zh);
        let issues = extract_issues(&blame.summary, &cfg.issue_rules);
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
