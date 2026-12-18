//! OiGitToolBox: OpenIDEA 的 Git 效率增强插件（对标 IDEA GitToolBox 全量功能）。

use openidea_plugin::commit::{CommitChecks, CommitProblem};
use openidea_plugin::inlay_hints::{Document as InlayDocument, InlayHint, InlayHints};
use openidea_plugin::{
    host, register_plugin, BlameLine, CommitDraft, Context, Error, Event, EventKind, Invocation,
    NotificationLevel, Plugin, Range,
};
use serde::Deserialize;

pub mod autofetch;
pub mod blame;
pub mod branches;
pub mod commit;
pub mod config;
pub mod git_cli;
pub mod remote;
pub mod status;
pub mod time_fmt;

use autofetch::AutoFetchState;
use blame::BlameCache;
use config::{is_zh_locale, tr, Config};
use remote::PrTracker;
use status::StatusTracker;

#[derive(Default)]
pub struct OiGitToolBox {
    blame_cache: BlameCache,
    status_tracker: StatusTracker,
    autofetch: AutoFetchState,
    pr_tracker: PrTracker,
    last_line_blame: Option<BlameLine>,
}

#[derive(Deserialize)]
struct CaretMovedPayload {
    path: String,
    line: u32,
    #[serde(default)]
    settled: bool,
}

impl OiGitToolBox {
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

        if let Some(editor) = ctx.editor()
            && let Ok(doc) = editor.document()
        {
            let line0 = editor
                .selections()
                .ok()
                .and_then(|s| s.first().map(|r| r.start.line))
                .unwrap_or(0);
            self.last_line_blame = blame::update_editor_blame(
                &mut self.blame_cache,
                &project,
                &editor.path(),
                &doc.text,
                line0,
                cfg,
                zh,
            );
        }

        status::refresh_project_status_ui(
            &mut self.status_tracker,
            &project,
            cfg,
            self.autofetch.runtime_paused,
            self.last_line_blame.as_ref(),
            zh,
        );
    }

    fn handle_caret_moved(&mut self, ctx: &Invocation, data: &str, cfg: &Config, zh: bool) {
        let Ok(payload) = serde_json::from_str::<CaretMovedPayload>(data) else {
            return;
        };
        if !payload.settled {
            return;
        }
        let Some(project) = ctx.project() else {
            return;
        };
        let Some(editor) = ctx.editor() else {
            return;
        };
        if editor.path() != payload.path {
            return;
        }
        if let Ok(doc) = editor.document() {
            self.last_line_blame = blame::update_editor_blame(
                &mut self.blame_cache,
                &project,
                &payload.path,
                &doc.text,
                payload.line,
                cfg,
                zh,
            );
            status::refresh_project_status_ui(
                &mut self.status_tracker,
                &project,
                cfg,
                self.autofetch.runtime_paused,
                self.last_line_blame.as_ref(),
                zh,
            );
        }
    }
}

impl Plugin for OiGitToolBox {
    fn activate(&mut self, _ctx: &Context) -> Result<(), Error> {
        self.autofetch.mark_activated();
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

        let cfg = Config::load();
        let zh = is_zh_locale();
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
        let cfg = Config::load();
        let zh = is_zh_locale();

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
                self.blame_cache.runtime_inline_hidden = !self.blame_cache.runtime_inline_hidden;
                self.refresh_current_window(ctx, &cfg, zh);
            }
            "show-blame-details" => {
                blame::show_blame_details(&mut self.blame_cache, ctx, &cfg, zh)?;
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
                remote::handle_file_remote_command(ctx, &cfg, false, zh)?;
            }
            "copy-remote-link" => {
                remote::handle_file_remote_command(ctx, &cfg, true, zh)?;
            }
            "open-commit-in-remote" => {
                blame::open_current_line_commit_in_remote(&mut self.blame_cache, ctx, &cfg, zh)?;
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
        let cfg = Config::load();
        let zh = is_zh_locale();

        for event in events {
            match event {
                Event::VcsChanged(_) => {
                    self.blame_cache.invalidate_all();
                    self.refresh_current_window(ctx, &cfg, zh);
                }
                Event::FileSaved(path) => {
                    self.blame_cache.invalidate_file(path);
                    self.refresh_current_window(ctx, &cfg, zh);
                }
                Event::FileOpened(_) | Event::EditorFocused(_) => {
                    self.refresh_current_window(ctx, &cfg, zh);
                }
                Event::ProjectClosed(root) => {
                    status::on_project_closed(&mut self.status_tracker, root, &cfg, zh);
                }
                Event::Scheduled => {
                    self.autofetch.on_scheduled(&cfg, zh);
                }
                Event::Other { kind, data } if kind == EventKind::CaretMoved.name() => {
                    self.handle_caret_moved(ctx, data, &cfg, zh);
                }
                Event::Other { kind, .. } if kind == EventKind::SettingsChanged.name() => {
                    self.blame_cache.invalidate_all();
                    self.refresh_current_window(ctx, &cfg, zh);
                }
                _ => {}
            }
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
        let cfg = Config::load();
        let zh = is_zh_locale();
        match check {
            "commit-message" => Ok(commit::validate_commit_draft(draft, &cfg, zh)),
            _ => Ok(Vec::new()),
        }
    }
}

impl InlayHints for OiGitToolBox {
    fn inlay_hints(&mut self, doc: &InlayDocument, range: Range) -> Vec<InlayHint> {
        let cfg = Config::load();
        let zh = is_zh_locale();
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

register_plugin!(OiGitToolBox, commit_checks, inlay_hints);
