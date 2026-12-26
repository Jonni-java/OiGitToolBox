//! OiGitToolBox: OpenIDEA 的 Git 效率增强插件（对标 IDEA GitToolBox 全量功能）。

use openidea_plugin::commit::{CommitChecks, CommitProblem};
use openidea_plugin::inlay_hints::{Document as InlayDocument, InlayHint, InlayHints};
use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{
    host, register_plugin, BlameLine, CommitDraft, Context, Error, Event, EventKind, Invocation,
    NotificationLevel, PickItem, Plugin, Range,
};
use serde::Deserialize;

pub mod autofetch;
pub mod blame;
pub mod branches;
pub mod commit;
pub mod config;
pub mod git_cli;
pub mod preview;
pub mod remote;
pub mod status;
pub mod time_fmt;

use autofetch::AutoFetchState;
use blame::{BlameCache, BlameUpdate};
use config::{is_zh_locale, tr, Config, InlineBlameDisplayMode};
use remote::PrTracker;
use status::StatusTracker;

#[derive(Default)]
pub struct OiGitToolBox {
    blame_cache: BlameCache,
    status_tracker: StatusTracker,
    autofetch: AutoFetchState,
    pr_tracker: PrTracker,
    preview: preview::PreviewState,
    last_line_blame: Option<BlameLine>,
    cached_config: Option<Config>,
    cached_zh: Option<bool>,
}

#[derive(Deserialize)]
struct CaretMovedPayload {
    path: String,
    line: u32,
    #[serde(default)]
    settled: bool,
}

impl OiGitToolBox {
    fn get_config(&mut self) -> (Config, bool) {
        if self.cached_config.is_none() {
            return self.reload_config();
        }
        let cfg = self.cached_config.clone().unwrap_or_default();
        let zh = *self.cached_zh.get_or_insert_with(is_zh_locale);
        (cfg, zh)
    }

    fn reload_config(&mut self) -> (Config, bool) {
        let cfg = Config::load();
        let zh = is_zh_locale();
        self.blame_cache.set_issue_rules(&cfg.issue_rules);
        self.cached_config = Some(cfg.clone());
        self.cached_zh = Some(zh);
        (cfg, zh)
    }

    fn current_blame_status(&self, cfg: &Config) -> status::BlameStatusSummary {
        status::BlameStatusSummary {
            mode: self.blame_cache.effective_mode(cfg),
            inline_enabled: self.blame_cache.is_inline_effectively_enabled(cfg),
        }
    }

    fn refresh_current_window(&mut self, ctx: &Invocation, cfg: &Config, zh: bool) {
        let Some(project) = ctx.project() else {
            return;
        };
        if let Ok(Some(st)) = project.vcs_status() {
            if let Some(ref branch) = st.branch {
                branches::record_recent_branch(&st.root, branch, cfg.recent_branches_limit);
            }
            self.autofetch.check_behind(&project, &st, cfg, zh);
        }
        self.pr_tracker.observe_status(&project, cfg, zh);

        self.refresh_editor_blame_only(ctx, cfg, zh, true);

        let blame_status = self.current_blame_status(cfg);
        status::refresh_project_status_ui(
            &mut self.status_tracker,
            &project,
            cfg,
            self.autofetch.runtime_paused,
            blame_status,
            self.last_line_blame.as_ref(),
            zh,
        );
    }

    /// 切换 Blame 模式或开关后，同步刷新行内装饰与底部 `line-blame` 衍生菜单。
    fn refresh_blame_ui_and_menu(&mut self, ctx: &Invocation, cfg: &Config, zh: bool) {
        self.refresh_editor_blame_only(ctx, cfg, zh, true);
        status::update_status_bar_blame(
            self.last_line_blame.as_ref(),
            self.current_blame_status(cfg),
            cfg,
            zh,
        );
    }

    /// 直接设置并持久化行尾 Inline Blame 模式；无参数时弹出单选面板供用户选择。
    fn handle_set_inline_blame_mode(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
        cfg: &Config,
        zh: bool,
    ) -> Result<(), Error> {
        let current = self.current_blame_status(cfg);
        let chosen = match arg.map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => raw.to_string(),
            None => {
                let options = [
                    (
                        current.inline_enabled && current.mode == InlineBlameDisplayMode::CurrentLine,
                        InlineBlameDisplayMode::CurrentLine.as_str(),
                        InlineBlameDisplayMode::CurrentLine.short_label(zh),
                        tr(zh, "随光标移动更新单行", "Active line only"),
                    ),
                    (
                        current.inline_enabled && current.mode == InlineBlameDisplayMode::CommitBlocks,
                        InlineBlameDisplayMode::CommitBlocks.as_str(),
                        InlineBlameDisplayMode::CommitBlocks.short_label(zh),
                        tr(zh, "打开即铺每段首行，切行零延迟", "Pre-rendered block headers"),
                    ),
                    (
                        current.inline_enabled && current.mode == InlineBlameDisplayMode::AllLines,
                        InlineBlameDisplayMode::AllLines.as_str(),
                        InlineBlameDisplayMode::AllLines.short_label(zh),
                        tr(zh, "打开即铺全文件行尾，切行零延迟", "Pre-rendered on all lines"),
                    ),
                    (
                        !current.inline_enabled,
                        "off",
                        tr(zh, "关闭行尾 Inline Blame", "Off (Hide Inline Blame)"),
                        tr(zh, "隐藏行尾注释（保留状态栏）", "Hide editor inline annotations"),
                    ),
                ];
                let items: Vec<PickItem> = options
                    .iter()
                    .map(|(selected, id, label, desc)| {
                        let prefix = if *selected { "●" } else { "○" };
                        PickItem::new(*id, &format!("{prefix} {label}")).description(*desc)
                    })
                    .collect();
                let title = if zh {
                    format!("选择 Inline Blame 模式（当前：{}）", current.label(true))
                } else {
                    format!("Select Inline Blame Mode (Current: {})", current.label(false))
                };
                let Some(picked) = host::pick(&title, &items)? else {
                    return Ok(());
                };
                picked
            }
        };

        if chosen == "off" {
            self.blame_cache.set_inline_hidden(true);
        } else if let Some(mode) = InlineBlameDisplayMode::parse(&chosen) {
            self.blame_cache.set_display_mode(mode);
        } else {
            return Ok(());
        }

        self.refresh_blame_ui_and_menu(ctx, cfg, zh);
        let updated = self.current_blame_status(cfg);
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            &format!(
                "{}: {}",
                tr(zh, "已保存 Inline Blame 模式", "Inline Blame mode saved"),
                updated.badge(zh)
            ),
        );
        Ok(())
    }

    /// 仅刷新当前编辑器行尾 Blame 与状态栏 Blame 项，不触发仓库状态与外部 git 进程。
    fn refresh_editor_blame_only(
        &mut self,
        ctx: &Invocation,
        cfg: &Config,
        zh: bool,
        allow_fetch: bool,
    ) {
        let Some(project) = ctx.project() else {
            return;
        };
        let Some(editor) = ctx.editor() else {
            return;
        };
        let Ok(doc) = editor.document() else {
            return;
        };
        let line0 = editor
            .selections()
            .ok()
            .and_then(|s| s.first().map(|r| r.start.line))
            .unwrap_or(0);
        if let BlameUpdate::Updated(blame) = blame::update_editor_blame(
            &mut self.blame_cache,
            &project,
            &editor.path(),
            &doc.text,
            doc.version,
            line0,
            allow_fetch,
            cfg,
            zh,
        ) {
            self.last_line_blame = blame;
            status::update_status_bar_blame(
                self.last_line_blame.as_ref(),
                self.current_blame_status(cfg),
                cfg,
                zh,
            );
        }
    }

    fn handle_caret_moved(
        &mut self,
        ctx: &Invocation,
        path: &str,
        line0: u32,
        settled: bool,
        cfg: &Config,
        zh: bool,
    ) {
        let Some(project) = ctx.project() else {
            return;
        };
        let editor = ctx.editor();
        if let Some(ref ed) = editor
            && ed.path() != path
        {
            return;
        }
        match blame::update_caret_blame_fast(
            &mut self.blame_cache,
            &project,
            editor.as_ref(),
            path,
            line0,
            settled,
            cfg,
            zh,
        ) {
            BlameUpdate::Updated(blame) => {
                self.last_line_blame = blame;
                status::update_status_bar_blame(
                    self.last_line_blame.as_ref(),
                    self.current_blame_status(cfg),
                    cfg,
                    zh,
                );
            }
            BlameUpdate::CaretRenderedOnly | BlameUpdate::Unchanged => {}
        }
    }
}

impl Plugin for OiGitToolBox {
    fn activate(&mut self, ctx: &Context) -> Result<(), Error> {
        self.autofetch.mark_activated(ctx);
        for kind in [
            EventKind::VcsChanged,
            EventKind::CaretMoved,
            EventKind::EditorFocused,
            EventKind::FileOpened,
            EventKind::FileSaved,
            EventKind::SettingsChanged,
            EventKind::ProjectClosed,
            EventKind::Scheduled,
        ] {
            let _ = host::subscribe(kind);
        }

        let (cfg, zh) = self.reload_config();
        self.blame_cache.load_persisted_preferences();
        let blame_status = self.current_blame_status(&cfg);
        if let Ok(projects) = host::projects() {
            for project in projects {
                if let Ok(Some(st)) = project.vcs_status() {
                    if let Some(ref branch) = st.branch {
                        branches::record_recent_branch(&st.root, branch, cfg.recent_branches_limit);
                    }
                    self.pr_tracker.observe_status(&project, &cfg, zh);
                }
                status::refresh_project_status_ui(
                    &mut self.status_tracker,
                    &project,
                    &cfg,
                    self.autofetch.runtime_paused,
                    blame_status,
                    None,
                    zh,
                );
            }
        }
        Ok(())
    }

    fn deactivate(&mut self) {
        let _ = host::clear_decorations(blame::INLINE_BLAME_SET_ID);
        let _ = host::clear_file_decorations(status::PROJECT_TREE_SET_ID);
    }

    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let (cfg, zh) = self.reload_config();

        if !cfg.enabled && id != "refresh-status" {
            host::notify(
                NotificationLevel::Info,
                "OiGitToolBox",
                tr(
                    zh,
                    "OiGitToolBox 当前已在设置中被禁用",
                    "OiGitToolBox is currently disabled in Settings",
                ),
            );
            return Ok(None);
        }

        match id {
            "fetch-now" => {
                self.autofetch.fetch_now_command(ctx, &cfg, zh);
                self.refresh_current_window(ctx, &cfg, zh);
            }
            "toggle-autofetch" => {
                self.autofetch.runtime_paused = !self.autofetch.runtime_paused;
                let msg = if self.autofetch.runtime_paused {
                    tr(zh, "已暂停后台自动 Fetch", "Paused background Auto Fetch")
                } else {
                    tr(zh, "已恢复后台自动 Fetch", "Resumed background Auto Fetch")
                };
                host::notify(NotificationLevel::Info, "OiGitToolBox", msg);
                self.refresh_current_window(ctx, &cfg, zh);
            }
            "toggle-inline-blame" => {
                let next_hidden = !self.blame_cache.runtime_inline_hidden;
                self.blame_cache.set_inline_hidden(next_hidden);
                self.refresh_blame_ui_and_menu(ctx, &cfg, zh);
            }
            "cycle-inline-blame-mode" => {
                let next_mode = self.blame_cache.effective_mode(&cfg).next();
                self.blame_cache.set_display_mode(next_mode);
                self.refresh_blame_ui_and_menu(ctx, &cfg, zh);
                host::notify(
                    NotificationLevel::Info,
                    "OiGitToolBox",
                    &format!(
                        "{}: {}",
                        tr(zh, "已保存 Inline Blame 模式", "Inline Blame mode saved"),
                        next_mode.label(zh)
                    ),
                );
            }
            "set-inline-blame-mode" => {
                self.handle_set_inline_blame_mode(ctx, arg, &cfg, zh)?;
            }
            "show-blame-details" => {
                let prev_hidden = self.blame_cache.runtime_inline_hidden;
                blame::show_blame_details(&mut self.blame_cache, ctx, &cfg, zh)?;
                if self.blame_cache.runtime_inline_hidden != prev_hidden {
                    self.refresh_blame_ui_and_menu(ctx, &cfg, zh);
                }
            }
            "copy-line-commit-hash" => {
                blame::copy_line_commit_hash(&mut self.blame_cache, ctx, zh)?;
            }
            "show-commit-diff" => {
                blame::show_commit_diff_command(&mut self.blame_cache, ctx, zh)?;
            }
            "recent-branches" => {
                branches::switch_recent_branch_command(ctx, &cfg, zh)?;
                self.blame_cache.invalidate_all();
                self.refresh_current_window(ctx, &cfg, zh);
            }
            "branch-cleanup" => {
                branches::branch_cleanup_command(ctx, &cfg, zh)?;
            }
            "push-selected-tags" => {
                branches::push_selected_tags_command(ctx, zh)?;
            }
            "commit-insert-gitmoji" => {
                commit::insert_gitmoji_command(&cfg, zh)?;
            }
            "commit-insert-reference" => {
                commit::insert_reference_command(ctx, &cfg, zh)?;
            }
            "open-in-remote" => {
                if cfg.remote_preview_in_ide {
                    preview::open_line_preview(
                        &mut self.preview,
                        &mut self.blame_cache,
                        ctx,
                        &cfg,
                        zh,
                    )?;
                } else {
                    remote::handle_file_remote_command(
                        ctx,
                        &cfg,
                        false,
                        zh,
                        self.blame_cache.last_active_location(),
                    )?;
                }
            }
            "copy-remote-link" => {
                remote::handle_file_remote_command(
                    ctx,
                    &cfg,
                    true,
                    zh,
                    self.blame_cache.last_active_location(),
                )?;
            }
            "open-commit-in-remote" => {
                if cfg.remote_preview_in_ide {
                    preview::open_commit_preview(
                        &mut self.preview,
                        &mut self.blame_cache,
                        ctx,
                        &cfg,
                        zh,
                    )?;
                } else {
                    blame::open_current_line_commit_in_remote(
                        &mut self.blame_cache,
                        ctx,
                        &cfg,
                        zh,
                    )?;
                }
            }
            "open-pr-url" => {
                if let Some(url) = arg
                    && (url.starts_with("https://") || url.starts_with("http://"))
                {
                    host::open_url(url)?;
                }
            }
            "navigate-from-clipboard" => {
                remote::navigate_from_clipboard(ctx, &cfg, zh)?;
            }
            "check-pending-changes" => {
                status::check_pending_changes_command(ctx, zh);
            }
            "test-issue-rules" => {
                commit::test_issue_rules_command(&cfg, zh)?;
            }
            "refresh-status" => {
                self.blame_cache.invalidate_all();
                self.refresh_current_window(ctx, &cfg, zh);
            }
            _ => return Err(Error::NotFound(format!("unknown command {id}"))),
        }

        Ok(None)
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        let (mut cfg, mut zh) = self.get_config();
        let mut pending_caret: Option<(String, u32, bool)> = None;

        for event in events {
            match event {
                Event::Other { kind, data } if kind == EventKind::CaretMoved.name() => {
                    if let Ok(payload) = serde_json::from_str::<CaretMovedPayload>(data) {
                        let settled = match &pending_caret {
                            Some((prev_path, _, prev_settled)) if prev_path == &payload.path => {
                                *prev_settled || payload.settled
                            }
                            _ => payload.settled,
                        };
                        pending_caret = Some((payload.path, payload.line, settled));
                    }
                    continue;
                }
                _ => {
                    if let Some((path, line, settled)) = pending_caret.take() {
                        self.handle_caret_moved(ctx, &path, line, settled, &cfg, zh);
                    }
                }
            }

            match event {
                Event::VcsChanged(_) => {
                    self.blame_cache.invalidate_all();
                    self.refresh_current_window(ctx, &cfg, zh);
                }
                Event::FileSaved(path) => {
                    self.blame_cache.invalidate_file(path);
                    self.refresh_editor_blame_only(ctx, &cfg, zh, true);
                }
                Event::FileOpened(_) | Event::EditorFocused(_) => {
                    if let Some(project) = ctx.project()
                        && let Ok(root) = project.root()
                        && !self.status_tracker.last_status_by_project_root.contains_key(&root)
                    {
                        self.refresh_current_window(ctx, &cfg, zh);
                    } else {
                        self.refresh_editor_blame_only(ctx, &cfg, zh, true);
                    }
                }
                Event::ProjectClosed(root) => {
                    status::on_project_closed(&mut self.status_tracker, root, &cfg, zh);
                }
                Event::Scheduled => {
                    self.autofetch.on_scheduled(&cfg, zh);
                }
                Event::Other { kind, data } if kind == EventKind::SettingsChanged.name() => {
                    // 仅当 Settings 中显式修改了 Blame 模式或总开关时，才清除菜单持久化覆盖，
                    // 避免调整其他配置项时冲掉用户在状态栏菜单保存的模式。
                    if let Ok(changed_keys) = serde_json::from_str::<Vec<String>>(data) {
                        if changed_keys.iter().any(|k| k == "inlineBlameDisplayMode") {
                            self.blame_cache.clear_persisted_mode_override();
                        }
                        if changed_keys.iter().any(|k| k == "inlineBlameEnabled") {
                            self.blame_cache.clear_persisted_hidden_override();
                        }
                    }
                    (cfg, zh) = self.reload_config();
                    self.blame_cache.invalidate_all();
                    self.refresh_current_window(ctx, &cfg, zh);
                }
                _ => {}
            }
        }

        if let Some((path, line, settled)) = pending_caret {
            self.handle_caret_moved(ctx, &path, line, settled, &cfg, zh);
        }
    }
}

impl CommitChecks for OiGitToolBox {
    fn check(
        &mut self,
        check: &str,
        draft: &CommitDraft,
        _ctx: &Invocation,
    ) -> Result<Vec<CommitProblem>, Error> {
        let (cfg, zh) = self.reload_config();
        match check {
            "commit-message" => Ok(commit::validate_commit_draft(draft, &cfg, zh)),
            _ => Ok(Vec::new()),
        }
    }
}

impl InlayHints for OiGitToolBox {
    fn inlay_hints(&mut self, doc: &InlayDocument, range: Range) -> Vec<InlayHint> {
        let (cfg, zh) = self.get_config();
        blame::compute_code_vision_hints(
            &self.blame_cache,
            doc,
            range,
            &cfg,
            time_fmt::now_unix_secs(),
            zh,
        )
    }
}

impl Views for OiGitToolBox {
    fn render(
        &mut self,
        _view: &str,
        _viewport: Option<Viewport>,
        _ctx: &Invocation,
    ) -> Result<View, Error> {
        Ok(View::message(""))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        preview::handle_view_event(&mut self.preview, view, event, ctx)
    }
}

register_plugin!(OiGitToolBox, commit_checks, inlay_hints, views);
