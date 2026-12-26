//! IDE 内置远程预览模态弹框（`[[contributes.dialogs]]`）及在线 Issue 拉取。

use std::collections::HashSet;

use openidea_plugin::views::ViewEvent;
use openidea_plugin::{
    host, BlameLine, CommitInfo, Error, HttpRequest, Invocation, NotificationLevel, Project,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::blame::{
    BlameCache, effective_issue_rules, is_uncommitted, read_commit_changes, show_change_diff,
};
use crate::config::{compile_issue_rules, extract_issues_compiled, tr, Config};
use crate::git_cli::GitCliError;
use crate::remote::{resolve_file_remote_target, RemoteRepo};
use crate::time_fmt::{format_datetime, format_relative, now_unix_secs};

pub const PREVIEW_DIALOG_ID: &str = "remote-preview";
const CONTEXT_RADIUS_LINES: usize = 8;
const MAX_CODE_LINE_CHARS: usize = 240;
const MAX_ISSUE_BODY_CHARS: usize = 1200;

/// 缓存当前弹框展示的数据与仓库上下文，供页面消息回调使用。
#[derive(Default)]
pub struct PreviewState {
    pub payload: Option<PreviewPayload>,
    last_preview_id: u64,
    repo_root: String,
    file_path: String,
    line0: u32,
    remotes: Vec<(String, RemoteRepo)>,
    zh: bool,
}

/// 预览页的初始化数据。空文件和目录都可能没有代码或提交，必须显式区分目标类型。
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewPayload {
    pub preview_id: u64,
    pub mode: String,
    pub zh: bool,
    pub file_path: String,
    pub is_directory: bool,
    pub branch: String,
    /// 文件使用从 1 开始的行号，目录没有行号。
    pub line1_based: Option<u32>,
    pub code_lines: Vec<CodeLineItem>,
    pub remotes: Vec<RemoteOption>,
    pub commit: Option<CommitPreview>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeLineItem {
    pub line: u32,
    pub text: String,
    pub active: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteOption {
    pub name: String,
    pub platform: String,
    pub base_web_url: String,
    pub line_url: String,
    pub commit_url: String,
    pub issue_url_template: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitPreview {
    pub hash: String,
    pub short_hash: String,
    pub author: String,
    pub email: String,
    pub relative_time: String,
    pub absolute_time: String,
    pub subject: String,
    pub body: String,
    pub issues: Vec<IssueLinkItem>,
    pub changed_files: Vec<ChangedFileItem>,
    pub diff_requires_git_permission: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueLinkItem {
    pub text: String,
    pub url: String,
    pub number: Option<u64>,
}

pub use crate::blame::CommitFileChange as ChangedFileItem;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum IncomingMessage {
    Ready,
    OpenUrl {
        url: String,
    },
    CopyText {
        text: String,
    },
    OpenDiff {
        commit: String,
        path: String,
    },
    FetchIssue {
        number: u64,
        remote_index: usize,
        preview_id: Option<u64>,
        request_id: Option<u64>,
    },
}

/// 在 IDE 内置弹框中预览当前代码行或项目树选中的文件、目录及其远程链接。
pub fn open_line_preview(
    state: &mut PreviewState,
    cache: &mut BlameCache,
    ctx: &Invocation,
    cfg: &Config,
    zh: bool,
) -> Result<(), Error> {
    build_and_reveal_preview(state, cache, ctx, cfg, zh, "line", false)
}

/// 在 IDE 内置弹框中预览当前行所属 Commit 详情与变更文件。
pub fn open_commit_preview(
    state: &mut PreviewState,
    cache: &mut BlameCache,
    ctx: &Invocation,
    cfg: &Config,
    zh: bool,
) -> Result<(), Error> {
    build_and_reveal_preview(state, cache, ctx, cfg, zh, "commit", true)
}

/// 按同一远程目标组装预览。提交模式要求有效的行提交，宿主解析或展示失败时返回错误。
fn build_and_reveal_preview(
    state: &mut PreviewState,
    cache: &mut BlameCache,
    ctx: &Invocation,
    cfg: &Config,
    zh: bool,
    mode: &str,
    require_committed: bool,
) -> Result<(), Error> {
    let Some(target) = resolve_file_remote_target(ctx, cfg, cache.last_active_location(), zh)?
    else {
        return Ok(());
    };
    let Some(project) = ctx.project() else {
        return Ok(());
    };

    // 项目树选中文件时从首行开始预览，链接本身仍指向整个文件。
    let abs_path = &target.absolute_path;
    let line0 = target
        .line_range
        .map_or(0, |(start, _)| start.saturating_sub(1));
    let blame_opt = if target.is_directory {
        None
    } else {
        cache
            .line_for_command(ctx, &project, abs_path, line0)
            .ok()
            .flatten()
    };
    if require_committed {
        match blame_opt.as_ref() {
            None => {
                host::notify(
                    NotificationLevel::Info,
                    "OiGitToolBox",
                    tr(zh, "当前行暂无 Blame 记录", "No blame information for current line"),
                );
                return Ok(());
            }
            Some(b) if is_uncommitted(&b.commit) => {
                host::notify(
                    NotificationLevel::Info,
                    "OiGitToolBox",
                    tr(zh, "当前行为尚未提交的本地修改", "Current line has uncommitted local changes"),
                );
                return Ok(());
            }
            _ => {}
        }
    }

    let issue_remote = target
        .remotes
        .iter()
        .map(|(_, r)| r)
        .find(|repo| repo.issue_url_template().is_some());
    let commit_preview = blame_opt
        .as_ref()
        .filter(|b| !is_uncommitted(&b.commit))
        .map(|blame| {
            build_commit_preview(
                &project,
                cache,
                cfg,
                &target.repo_root,
                abs_path,
                blame,
                issue_remote,
                zh,
            )
        });

    let commit_hash_for_url = commit_preview
        .as_ref()
        .map(|c| c.hash.as_str())
        .unwrap_or(target.git_ref.as_str());

    let remotes: Vec<RemoteOption> = target
        .remotes
        .iter()
        .map(|(name, repo)| RemoteOption {
            name: name.clone(),
            platform: repo.platform_label().to_string(),
            base_web_url: repo.base_web_url.clone(),
            line_url: target.file_url(repo),
            commit_url: repo.commit_url(commit_hash_for_url),
            issue_url_template: repo.issue_url_template(),
        })
        .collect();

    let display_path = if target.relative_path.is_empty() {
        abs_path.rsplit('/').next().unwrap_or(abs_path).to_string()
    } else {
        target.relative_path.clone()
    };

    let code_lines = if target.is_directory {
        Vec::new()
    } else {
        read_context_lines(ctx, &project, abs_path, line0)
    };
    // 同一弹框复用时也要区分预览，ready 只重发本次数据，不产生新编号。
    state.last_preview_id = state.last_preview_id.wrapping_add(1);
    let payload = PreviewPayload {
        preview_id: state.last_preview_id,
        mode: mode.to_string(),
        zh,
        file_path: display_path,
        is_directory: target.is_directory,
        branch: target.git_ref,
        line1_based: (!target.is_directory).then_some(line0 + 1),
        code_lines,
        remotes,
        commit: commit_preview,
    };

    state.payload = Some(payload.clone());
    state.repo_root = target.repo_root;
    state.file_path = target.absolute_path;
    state.line0 = line0;
    state.remotes = target.remotes;
    state.zh = zh;

    host::reveal_view(PREVIEW_DIALOG_ID)?;
    if let Ok(json) = serde_json::to_string(&serde_json::json!({
        "type": "init",
        "payload": payload,
    })) {
        let _ = host::post_view_message(PREVIEW_DIALOG_ID, &json);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_commit_preview(
    project: &Project,
    cache: &mut BlameCache,
    cfg: &Config,
    repo_root: &str,
    abs_path: &str,
    blame: &BlameLine,
    issue_remote: Option<&RemoteRepo>,
    zh: bool,
) -> CommitPreview {
    let commit_detail: Option<CommitInfo> =
        cache.fetch_or_cached_commit(project, abs_path, &blame.commit);
    let subject = commit_detail
        .as_ref()
        .map(|c| c.subject.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(blame.summary.as_str())
        .to_string();
    let body = commit_detail
        .as_ref()
        .map(|c| c.body.trim().to_string())
        .unwrap_or_default();
    let email = commit_detail
        .as_ref()
        .map(|c| c.author_email.clone())
        .unwrap_or_default();
    let author = commit_detail
        .as_ref()
        .map(|c| c.author.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(blame.author.as_str())
        .to_string();

    let now = now_unix_secs();
    let custom_rules = compile_issue_rules(&cfg.issue_rules);
    let rules = effective_issue_rules(&custom_rules, issue_remote);
    let auto_template = issue_remote.and_then(RemoteRepo::issue_url_template);
    let mut issues = Vec::new();
    let mut seen_issues = HashSet::new();
    for text_part in [subject.as_str(), body.as_str()] {
        for m in extract_issues_compiled(text_part, &rules) {
            if seen_issues.insert(m.text.clone()) {
                // 自定义规则可能也匹配 #数字，外部工单链接不能改写为当前 Git 远端。
                let number = parse_issue_number(&m.text).filter(|_| {
                    auto_template.as_ref().is_some_and(|template| {
                        template.replace("$1", m.text.trim_start_matches('#')) == m.url
                    })
                });
                issues.push(IssueLinkItem {
                    text: m.text,
                    url: m.url,
                    number,
                });
            }
        }
    }

    let (changed_files, diff_requires_git_permission) =
        match read_commit_changes(project, repo_root, &blame.commit) {
            Ok(files) => (files, false),
            Err(GitCliError::PermissionDenied) => (Vec::new(), true),
            Err(GitCliError::Failed(_)) => (Vec::new(), false),
        };

    CommitPreview {
        hash: blame.commit.clone(),
        short_hash: blame.commit.chars().take(8).collect(),
        author,
        email,
        relative_time: format_relative(blame.date, now, zh),
        absolute_time: format_datetime(blame.date),
        subject,
        body,
        issues,
        changed_files,
        diff_requires_git_permission,
    }
}

fn parse_issue_number(text: &str) -> Option<u64> {
    let trimmed = text.trim();
    if let Some(num) = trimmed.strip_prefix('#') {
        return num.parse::<u64>().ok();
    }
    None
}

fn read_context_lines(
    ctx: &Invocation,
    project: &Project,
    path: &str,
    line0: u32,
) -> Vec<CodeLineItem> {
    let text = ctx
        .editor()
        .filter(|e| e.path() == path)
        .and_then(|e| e.document().ok())
        .map(|d| d.text)
        .or_else(|| project.read_file(path).ok())
        .unwrap_or_default();
    if text.is_empty() {
        return Vec::new();
    }

    let all: Vec<&str> = text.lines().collect();
    let center = line0 as usize;
    let start = center.saturating_sub(CONTEXT_RADIUS_LINES);
    let end = (center + CONTEXT_RADIUS_LINES + 1).min(all.len());
    (start..end)
        .map(|idx| CodeLineItem {
            line: (idx + 1) as u32,
            text: truncate_chars(all[idx], MAX_CODE_LINE_CHARS),
            active: idx == center,
        })
        .collect()
}

/// 处理来自内置模态预览弹框的消息与关闭事件。
pub fn handle_view_event(
    state: &mut PreviewState,
    view: &str,
    event: ViewEvent,
    ctx: &Invocation,
) -> Result<(), Error> {
    if view != PREVIEW_DIALOG_ID {
        return Ok(());
    }
    if event.closed() {
        state.payload = None;
        return Ok(());
    }
    let ViewEvent::Message(raw) = event else {
        return Ok(());
    };
    let Ok(msg) = serde_json::from_str::<IncomingMessage>(&raw) else {
        return Ok(());
    };

    match msg {
        IncomingMessage::Ready => {
            if let Some(payload) = state.payload.as_ref()
                && let Ok(json) = serde_json::to_string(&serde_json::json!({
                    "type": "init",
                    "payload": payload,
                }))
            {
                let _ = host::post_view_message(PREVIEW_DIALOG_ID, &json);
            }
        }
        IncomingMessage::OpenUrl { url } => {
            if url.starts_with("https://") || url.starts_with("http://") {
                host::open_url(&url)?;
            }
        }
        IncomingMessage::CopyText { text } => {
            let reply = match host::copy_to_clipboard(&text) {
                Ok(()) => serde_json::json!({ "type": "copied", "ok": true }),
                Err(Error::Denied(_)) => serde_json::json!({
                    "type": "copied",
                    "ok": false,
                    "hint": tr(state.zh, "未授予 clipboard 权限，请选中地址手动复制", "clipboard permission denied")
                }),
                Err(err) => return Err(err),
            };
            let _ = host::post_view_message(PREVIEW_DIALOG_ID, &reply.to_string());
        }
        IncomingMessage::OpenDiff { commit, path } => {
            if let Some(project) = ctx.project()
                && let Some(current) = state.payload.as_ref().and_then(|p| p.commit.as_ref())
                && current.hash == commit
                && let Some(file) = current.changed_files.iter().find(|f| f.path == path)
            {
                show_change_diff(&project, &state.repo_root, &commit, file, state.zh)?;
            }
        }
        IncomingMessage::FetchIssue {
            number,
            remote_index,
            preview_id,
            request_id,
        } => {
            let Some(payload) = state.payload.as_ref() else {
                return Ok(());
            };
            if preview_id.is_some_and(|id| id != payload.preview_id)
                || !payload.commit.as_ref().is_some_and(|commit| {
                    commit
                        .issues
                        .iter()
                        .any(|issue| issue.number == Some(number))
                })
            {
                return Ok(());
            }
            let Some((_, repo)) = state.remotes.get(remote_index) else {
                return Ok(());
            };
            // 以本次预览的仓库为准，兼容旧页面请求，但不沿用页面提交的旧远端链接。
            let fallback_url = repo
                .issue_url_template()
                .map(|url| url.replace("$1", &number.to_string()))
                .unwrap_or_else(|| repo.repo_url());
            let mut reply = fetch_issue_reply(repo, number, &fallback_url, state.zh);
            reply["previewId"] = payload.preview_id.into();
            reply["requestId"] = request_id.into();
            reply["remoteIndex"] = remote_index.into();
            host::post_view_message(PREVIEW_DIALOG_ID, &reply.to_string())?;
        }
    }
    Ok(())
}

/// 仅请求已选远端。接口不支持、拒绝访问或响应无效时，返回该远端的浏览器入口。
fn fetch_issue_reply(repo: &RemoteRepo, number: u64, fallback_url: &str, zh: bool) -> Value {
    let Some(api_url) = repo.issue_api_url(number) else {
        return serde_json::json!({
            "type": "issue-error",
            "number": number,
            "reason": tr(zh, "该平台暂不支持内置接口拉取，请在浏览器中查看", "Inline API fetch unsupported on this platform"),
            "fallbackUrl": fallback_url,
        });
    };

    let mut req = HttpRequest::get(&api_url)
        .header(
            "User-Agent",
            concat!("OiGitToolBox/", env!("CARGO_PKG_VERSION")),
        )
        .header("Accept", "application/json");
    req.timeout_ms = Some(8_000);

    match host::fetch(&req) {
        Ok(resp) if (200..300).contains(&resp.status) => {
            let raw_text = resp.text();
            if let Ok(v) = serde_json::from_str::<Value>(&raw_text) {
                parse_issue_json(&v, number, fallback_url)
            } else {
                serde_json::json!({
                    "type": "issue-error",
                    "number": number,
                    "reason": tr(zh, "Issue 接口返回格式异常", "Invalid Issue API response"),
                    "fallbackUrl": fallback_url,
                })
            }
        }
        Ok(resp) if resp.status == 401 || resp.status == 403 || resp.status == 404 => {
            serde_json::json!({
                "type": "issue-error",
                "number": number,
                "reason": tr(
                    zh,
                    "私有仓库或需要鉴权（公开接口未返回数据），请点击在浏览器打开",
                    "Repository may be private or require authentication; open in browser instead",
                ),
                "fallbackUrl": fallback_url,
            })
        }
        Ok(resp) => serde_json::json!({
            "type": "issue-error",
            "number": number,
            "reason": format!(
                "{} (HTTP {})",
                tr(zh, "拉取 Issue 详情失败", "Failed to fetch issue"),
                resp.status
            ),
            "fallbackUrl": fallback_url,
        }),
        Err(Error::Denied(_)) => serde_json::json!({
            "type": "issue-error",
            "number": number,
            "reason": tr(
                zh,
                "未授予网络访问权限（可在弹窗确认授权 `net:ask`，或直接在浏览器中打开）",
                "Network permission was not granted (`net:ask`); open in browser instead",
            ),
            "fallbackUrl": fallback_url,
        }),
        Err(err) => serde_json::json!({
            "type": "issue-error",
            "number": number,
            "reason": format!(
                "{}: {err}",
                tr(zh, "请求 Issue 接口失败", "Issue API request failed")
            ),
            "fallbackUrl": fallback_url,
        }),
    }
}

/// 兼容 GitHub / Gitee / GitCode / GitLab 的 Issue JSON 响应字段。
pub fn parse_issue_json(v: &Value, number: u64, fallback_url: &str) -> Value {
    let title = v
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let state_str = v
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("open")
        .to_string();
    let raw_body = v
        .get("body")
        .or_else(|| v.get("description"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let body = truncate_chars(raw_body, MAX_ISSUE_BODY_CHARS);
    let author = v
        .pointer("/user/login")
        .or_else(|| v.pointer("/user/name"))
        .or_else(|| v.pointer("/author/username"))
        .or_else(|| v.pointer("/author/name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let web_url = v
        .get("html_url")
        .or_else(|| v.get("web_url"))
        .and_then(Value::as_str)
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
        .unwrap_or(fallback_url)
        .to_string();

    let labels: Vec<String> = v
        .get("labels")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    item.as_str()
                        .map(str::to_string)
                        .or_else(|| item.get("name").and_then(Value::as_str).map(str::to_string))
                })
                .take(8)
                .collect()
        })
        .unwrap_or_default();

    serde_json::json!({
        "type": "issue-detail",
        "number": number,
        "title": title,
        "state": state_str,
        "author": author,
        "body": body,
        "labels": labels,
        "webUrl": web_url,
    })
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

    #[test]
    fn parses_github_and_gitlab_issue_payloads() {
        let gh: Value = serde_json::from_str(
            r#"{
              "title": "Fix concurrent pay lock",
              "state": "open",
              "body": "Ensure idempotency on callback",
              "html_url": "https://github.com/suncall/app/issues/128",
              "user": { "login": "demo-dev" },
              "labels": [{ "name": "bug" }, { "name": "P0" }]
            }"#,
        )
        .unwrap();
        let parsed = parse_issue_json(&gh, 128, "https://fallback");
        assert_eq!(parsed["title"], "Fix concurrent pay lock");
        assert_eq!(parsed["author"], "demo-dev");
        assert_eq!(parsed["labels"][1], "P0");

        let gl: Value = serde_json::from_str(
            r#"{
              "title": "MR link support",
              "state": "closed",
              "description": "Self-hosted GitLab description",
              "web_url": "https://git.corp/a/b/-/issues/9",
              "author": { "username": "lily" },
              "labels": ["enhancement"]
            }"#,
        )
        .unwrap();
        let parsed_gl = parse_issue_json(&gl, 9, "https://fallback");
        assert_eq!(parsed_gl["state"], "closed");
        assert_eq!(parsed_gl["author"], "lily");
        assert_eq!(parsed_gl["labels"][0], "enhancement");
    }
}
