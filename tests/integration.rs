use openidea_plugin::commit::CommitChecks;
use openidea_plugin::inlay_hints::{Document as InlayDocument, InlayHints};
use openidea_plugin::mock::MockHost;
use openidea_plugin::views::{ViewEvent, Views};
use openidea_plugin::{
    BlameLine, CommitDraft, CommitInfo, Error, Event, HttpResponse, Plugin, Position,
    ProcessOutput, Range, RepositoryInfo, RepositoryStatus, StatusMenuEntry,
};

use openidea_plugin_oi_gittoolbox::blame::INLINE_BLAME_SET_ID;
use openidea_plugin_oi_gittoolbox::status::{
    PROJECT_TREE_SET_ID, STATUS_BAR_BLAME_ID, STATUS_BAR_GIT_ID,
};
use openidea_plugin_oi_gittoolbox::OiGitToolBox;

fn sample_status(branch: &str, ahead: u32, behind: u32, changed: u32) -> RepositoryStatus {
    RepositoryStatus {
        root: "/project".into(),
        branch: Some(branch.into()),
        commit: Some("a1b2c3d4e5f6".into()),
        upstream: Some(format!("origin/{branch}")),
        ahead,
        behind,
        operation: None,
        changed_files: changed,
    }
}

#[test]
fn renders_inline_blame_project_view_and_status_bar() {
    let host = MockHost::install().with_capabilities(&[
        "project.read",
        "editor.read",
        "vcs.read",
        "events",
        "storage",
    ]);
    host.set_vcs_status(Some(sample_status("main", 2, 1, 3)));
    host.set_vcs_remotes(&[("origin", "git@github.com:suncall/app.git")]);
    host.set_vcs_reads(
        vec![CommitInfo {
            id: "a1b2c3d4e5f6".into(),
            short_id: "a1b2c3d".into(),
            author: "Alice Chen".into(),
            author_email: "alice@example.com".into(),
            date: 1_700_000_000,
            subject: "feat: PROJ-101 init".into(),
            body: "Detailed body".into(),
            parents: vec![],
        }],
        "/project/src/Main.java",
        vec![BlameLine {
            line: 0,
            commit: "a1b2c3d4e5f6".into(),
            author: "Alice Chen".into(),
            date: 1_700_000_000,
            summary: "feat: PROJ-101 init".into(),
        }],
        None,
    );
    host.open_editor("/project/src/Main.java", "java", "public class Main {}", &[(0, 0, 0, 0)]);

    let mut plugin = OiGitToolBox::default();
    plugin.activate(&host.context("suncall.oi.gittoolbox")).unwrap();
    plugin
        .run_command("refresh-status", &host.invocation(), None)
        .unwrap();

    // 验证 Project View 装饰
    let notes = host.file_notes();
    let (note, _) = notes
        .get(&(PROJECT_TREE_SET_ID.into(), "/project/".into()))
        .or_else(|| notes.get(&(PROJECT_TREE_SET_ID.into(), "/project".into())))
        .expect("project view note should exist");
    assert!(note.contains("main"));
    assert!(note.contains("↑2 ↓1"));
    assert!(note.contains("3 Δ"));

    // 验证状态栏菜单
    let menu = host.status_menu(STATUS_BAR_GIT_ID);
    assert!(!menu.is_empty());

    // 验证 Inline Blame 装饰与 Hover
    let decos = host.styled_decorations();
    let items = decos
        .get(&(INLINE_BLAME_SET_ID.into(), "/project/src/Main.java".into()))
        .expect("inline blame decoration should exist");
    assert_eq!(items.len(), 1);
    assert!(items[0].after.as_deref().unwrap().contains("Alice Chen"));
    assert!(items[0]
        .markdown_hover
        .as_deref()
        .unwrap()
        .contains("github.com/suncall/app/commit/a1b2c3d4e5f6"));

    // 切换隐藏 Inline Blame
    plugin
        .run_command("toggle-inline-blame", &host.invocation(), None)
        .unwrap();
    assert!(!host
        .styled_decorations()
        .contains_key(&(INLINE_BLAME_SET_ID.into(), "/project/src/Main.java".into())));
}

#[test]
fn skips_inline_blame_on_blank_line_and_large_file() {
    let host = MockHost::install().with_capabilities(&[
        "project.read",
        "editor.read",
        "vcs.read",
        "events",
        "storage",
    ]);
    host.set_setting("inlineBlameHideOnBlankLine", "true");
    host.set_setting("inlineBlameMaxLines", "120");
    host.set_vcs_reads(
        vec![],
        "/project/a.rs",
        vec![
            BlameLine {
                line: 0,
                commit: "11111111".into(),
                author: "Alice".into(),
                date: 1_700_000_000,
                summary: "init".into(),
            },
            BlameLine {
                line: 1,
                commit: "11111111".into(),
                author: "Alice".into(),
                date: 1_700_000_000,
                summary: "init".into(),
            },
        ],
        None,
    );
    host.open_editor("/project/a.rs", "rust", "fn a() {}\n   \n", &[(1, 0, 1, 0)]);

    let mut plugin = OiGitToolBox::default();
    plugin
        .run_command("refresh-status", &host.invocation(), None)
        .unwrap();
    assert!(!host
        .styled_decorations()
        .contains_key(&(INLINE_BLAME_SET_ID.into(), "/project/a.rs".into())));

    // 超大文件不生成装饰
    let big_text = "line\n".repeat(150);
    host.open_editor("/project/a.rs", "rust", &big_text, &[(0, 0, 0, 0)]);
    plugin
        .run_command("refresh-status", &host.invocation(), None)
        .unwrap();
    assert!(!host
        .styled_decorations()
        .contains_key(&(INLINE_BLAME_SET_ID.into(), "/project/a.rs".into())));
}

#[test]
fn triggers_behind_tracker_auto_fetch_and_project_close_warning() {
    let host = MockHost::install().with_capabilities(&[
        "project.read",
        "editor.read",
        "vcs.read",
        "vcs.write",
        "events",
        "storage",
    ]);
    host.set_setting("autoFetchGraceSeconds", "0");
    host.set_setting("autoFetchIntervalMinutes", "1");
    host.set_vcs_status(Some(sample_status("main", 1, 0, 2)));

    let mut plugin = OiGitToolBox::default();
    plugin.activate(&host.context("suncall.oi.gittoolbox")).unwrap();

    // 模拟 Scheduled 触发 Auto Fetch
    plugin.handle_events(&[Event::Scheduled], &host.invocation());
    assert_eq!(host.fetches(), 1);

    // 模拟远端落后增加 -> Behind Tracker 通知
    host.set_vcs_status(Some(sample_status("main", 1, 4, 2)));
    plugin.handle_events(&[Event::VcsChanged("/project".into())], &host.invocation());
    assert!(host
        .project_notifications()
        .iter()
        .any(|(_, n)| n.notification.title.contains("Behind")));

    // 模拟关闭项目 -> 提醒未提交与未推送
    plugin.handle_events(&[Event::ProjectClosed("/project".into())], &host.invocation());
    assert!(host
        .notifications()
        .iter()
        .any(|n| n.body.contains("2 uncommitted") && n.body.contains("1 unpushed")));
}

/// 模拟多远端授权组合，检查定时任务和手动入口都不会越过排除项。
#[test]
fn filtered_fetch_respects_both_grants_and_never_falls_back_to_all() {
    for (write, process, exclude_all) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (true, true, true),
        (true, true, false),
    ] {
        let mut caps = vec![
            "project.read",
            "vcs.read",
            "storage",
            "events",
            "editor.read",
        ];
        if write {
            caps.push("vcs.write");
        }
        if process {
            caps.push("process:git");
        }
        let host = MockHost::install().with_capabilities(&caps);
        host.set_setting("autoFetchGraceSeconds", "0");
        host.set_setting(
            "autoFetchExcludeRemotes",
            if exclude_all {
                r#"["origin","backup"]"#
            } else {
                r#"["origin"]"#
            },
        );
        host.set_vcs_status(Some(sample_status("main", 0, 0, 0)));
        host.set_vcs_remotes(&[
            ("origin", "git@github.com:demo/a.git"),
            ("backup", "git@gitlab.com:demo/a.git"),
        ]);
        host.on_process("git", |_, _| Ok(git_success("")));
        let mut plugin = OiGitToolBox::default();
        plugin
            .activate(&host.context("suncall.oi.gittoolbox"))
            .unwrap();
        let ctx = host.invocation();
        for _ in 0..2 {
            plugin.handle_events(&[Event::Scheduled], &ctx);
        }
        plugin.run_command("fetch-now", &ctx, None).unwrap();
        let allowed = write && process && !exclude_all;
        assert_eq!(
            host.fetches(),
            0,
            "filtered fetch must never run for all remotes"
        );
        let commands = host.process_runs();
        let fetches: Vec<_> = commands
            .iter()
            .filter(|r| r.args.iter().any(|a| a == "fetch"))
            .collect();
        assert_eq!(fetches.len(), if allowed { 2 } else { 0 });
        assert!(fetches.iter().all(|r| r.args.last().unwrap() == "backup"));
        assert_eq!(
            host.storage().contains_key("autofetch.last./project"),
            allowed
        );
        if !write || !process {
            let needed = if !write { "vcs.write" } else { "process:git" };
            assert_eq!(
                host.notifications()
                    .iter()
                    .filter(|n| n.body.contains(needed))
                    .count(),
                2
            );
        }
    }
}

/// 构造隔离的成功进程响应，所有 Git 写操作只检查命令参数。
fn git_success(stdout: &str) -> ProcessOutput {
    ProcessOutput {
        status: Some(0),
        stdout: stdout.into(),
        stderr: String::new(),
    }
}

/// 分支名中的竖线不能变成字段分隔符，确认期间移动的分支必须保留。
#[test]
fn cleanup_preserves_exact_ref_and_rechecks_tip_after_confirmation() {
    for (confirmed, changed) in [(false, false), (true, true), (true, false)] {
        let host =
            MockHost::install().with_capabilities(&["vcs.read", "project.read", "process:git"]);
        host.set_vcs_status(Some(sample_status("main", 0, 0, 0)));
        host.on_process("git", move |args, _| {
            let tip = "a".repeat(40);
            let output = match args[2].as_str() {
                "for-each-ref" => {
                    format!("main\t1700000000\t{tip}\nfeat|ready\t1700000000\t{tip}\n")
                }
                "branch" if args[3] == "--merged" => {
                    assert_eq!(args[4], "refs/heads/main");
                    assert_eq!(args[5], "--format=%(refname:strip=2)");
                    "main\nfeat|ready\n".into()
                }
                "rev-parse" => {
                    assert_eq!(args.last().unwrap(), "refs/heads/feat|ready");
                    if changed { "b".repeat(40) } else { tip }
                }
                "branch" => String::new(),
                other => panic!("unexpected git command {other}"),
            };
            Ok(git_success(&output))
        });
        host.answer_next_prompt(Some(&["feat|ready"]));
        if confirmed {
            host.answer_next_prompt(Some(&["ok"]));
        }
        let mut plugin = OiGitToolBox::default();
        plugin
            .run_command("branch-cleanup", &host.invocation(), None)
            .unwrap();
        let commands = host.process_runs();
        assert_eq!(commands.iter().any(|r| r.args[2] == "rev-parse"), confirmed);
        let deletes: Vec<_> = commands
            .iter()
            .filter(|r| r.args[2] == "branch" && r.args[3] != "--merged")
            .collect();
        assert_eq!(deletes.len(), usize::from(confirmed && !changed));
        for delete in deletes {
            assert_eq!(delete.args[3], "-d");
            assert_eq!(delete.args.last().unwrap(), "feat|ready");
        }
    }
}

/// Git 允许分支名使用全角空格，去除首尾空格或误用同名标签都会选错分支。
#[test]
fn cleanup_uses_exact_local_references_for_merge_checks() {
    let host = MockHost::install().with_capabilities(&["vcs.read", "project.read", "process:git"]);
    host.set_vcs_status(Some(sample_status("main", 0, 0, 0)));
    host.on_process("git", |args, _| {
        let tip = "e".repeat(40);
        let output = match args[2].as_str() {
            "for-each-ref" => format!("main\t1700000000\t{tip}\nfeat\t4102444800\t{tip}\n"),
            "branch" if args[3] == "--merged" => "main\n　feat\n".into(),
            "merge-base" | "cherry" => {
                assert_eq!(&args[3..], ["refs/heads/main", "refs/heads/feat"]);
                String::new()
            }
            other => panic!("unexpected git command {other}"),
        };
        Ok(git_success(&output))
    });
    let mut plugin = OiGitToolBox::default();
    plugin
        .run_command("branch-cleanup", &host.invocation(), None)
        .unwrap();
    assert!(host.process_runs().iter().any(|r| r.args[2] == "cherry"));
    assert!(
        host.notifications()
            .iter()
            .any(|n| n.body.contains("No merged or stale branches"))
    );
}

/// 异常扫描、不可用的保护规则或候选分支发生变化，都不能继续强制清理。
#[test]
fn cleanup_stops_on_invalid_data_and_moved_stale_branches() {
    for case in ["truncated", "invalid-rule", "merged-failed", "moved"] {
        let host =
            MockHost::install().with_capabilities(&["vcs.read", "project.read", "process:git"]);
        host.set_vcs_status(Some(sample_status("main", 0, 0, 0)));
        if case == "invalid-rule" {
            host.set_setting("branchCleanupExclusions", r#"["["]"#);
        }
        host.on_process("git", move |args, _| {
            let tip = "a".repeat(40);
            let output = match args[2].as_str() {
                "for-each-ref" if case == "truncated" => format!("main\t1700000000\t{tip}\nold\t"),
                "for-each-ref" => format!("main\t1700000000\t{tip}\nold\t1600000000\t{tip}\n"),
                "branch" if args[3] == "--merged" && case == "merged-failed" => {
                    return Err(Error::Failed("cannot read merged branches".into()));
                }
                "branch" if args[3] == "--merged" => "main\n".into(),
                "merge-base" | "cherry" if case == "moved" => String::new(),
                "rev-parse" if case == "moved" => "b".repeat(40),
                other => panic!("unexpected git command {other} in {case}"),
            };
            Ok(git_success(&output))
        });
        host.answer_next_prompt(Some(&["old"]));
        host.answer_next_prompt(Some(&["ok"]));
        let mut plugin = OiGitToolBox::default();
        plugin
            .run_command("branch-cleanup", &host.invocation(), None)
            .unwrap();
        assert_eq!(
            host.process_runs().iter().any(|r| r.args[2] == "rev-parse"),
            case == "moved"
        );
        assert!(!host.notifications().is_empty(), "{case}");
    }
}

#[test]
fn validates_commits_and_inserts_gitmoji_and_branch_issue() {
    let host = MockHost::install().with_capabilities(&[
        "project.read",
        "editor.read",
        "vcs.read",
        "vcs.write",
        "events",
        "storage",
    ]);
    host.set_setting("commitValidationEnabled", "true");
    host.set_setting("commitValidationRegex", r#""^(✨ |:sparkles: )?(feat|fix): .+""#);
    host.set_setting("commitValidationRequireIssue", "true");
    host.set_setting(
        "issueRules",
        r#"[{"pattern":"PROJ-\\d+","urlTemplate":"https://jira.example.com/$0"}]"#,
    );
    host.set_vcs_status(Some(sample_status("feature/PROJ-77-auth", 0, 0, 1)));
    host.set_commit_draft(Some(CommitDraft {
        revision: 10,
        message: "feat: login".into(),
        amend: false,
        changes: vec![],
    }));

    let mut plugin = OiGitToolBox::default();
    let bad = CommitDraft {
        revision: 1,
        message: "wip".into(),
        amend: false,
        changes: vec![],
    };
    let problems = plugin.check("commit-message", &bad, &host.invocation()).unwrap();
    assert_eq!(problems.len(), 2);

    // 插入 Gitmoji（第 0 项 ✨）
    host.answer_next_prompt(Some(&["0"]));
    plugin
        .run_command("commit-insert-gitmoji", &host.invocation(), None)
        .unwrap();
    assert_eq!(host.commit_draft().unwrap().message, "✨ feat: login");

    // 插入从分支提取的 PROJ-77
    host.answer_next_prompt(Some(&["PROJ-77"]));
    plugin
        .run_command("commit-insert-reference", &host.invocation(), None)
        .unwrap();
    assert_eq!(host.commit_draft().unwrap().message, "✨ feat: login PROJ-77");

    let checked = plugin
        .check("commit-message", &host.commit_draft().unwrap(), &host.invocation())
        .unwrap();
    assert!(checked.is_empty());
}

#[test]
fn handles_remote_links_clipboard_navigation_and_first_push_pr() {
    let host = MockHost::install().with_capabilities(&[
        "project.read",
        "editor.read",
        "vcs.read",
        "clipboard",
        "clipboard.read",
        "events",
        "storage",
    ]);
    host.set_vcs_repositories(vec![RepositoryInfo {
        root: "/project".into(),
        relative_path: "src/app.rs".into(),
        branch: Some("feat/login".into()),
        commit: Some("abc".into()),
        upstream: None,
        ahead: 0,
        remotes: vec![("origin".into(), "git@github.com:suncall/oi.git".into())],
    }]);
    host.set_vcs_remotes(&[("origin", "git@github.com:suncall/oi.git")]);
    host.open_editor("/project/src/app.rs", "rust", "fn main() {\n    println!();\n}\n", &[(1, 0, 1, 5)]);
    host.set_setting("remotePreviewInIde", "false");

    let mut plugin = OiGitToolBox::default();
    plugin
        .run_command("open-in-remote", &host.invocation(), None)
        .unwrap();
    assert_eq!(
        host.opened_urls(),
        vec!["https://github.com/suncall/oi/blob/feat/login/src/app.rs#L2"]
    );

    plugin
        .run_command("copy-remote-link", &host.invocation(), None)
        .unwrap();
    assert_eq!(
        host.clipboard().as_deref(),
        Some("https://github.com/suncall/oi/blob/feat/login/src/app.rs#L2")
    );

    // 剪贴板反向跳回本地行
    host.set_clipboard(
        Some("https://github.com/suncall/oi/blob/main/src/app.rs#L3"),
        None,
    );
    plugin
        .run_command("navigate-from-clipboard", &host.invocation(), None)
        .unwrap();
    assert_eq!(host.opened_locations(), vec![("/project/src/app.rs".into(), 2, 0)]);

    // 首次 Push 触发 Create PR 通知
    let mut no_up = sample_status("feat/pr", 0, 0, 0);
    no_up.upstream = None;
    host.set_vcs_status(Some(no_up));
    plugin.handle_events(&[Event::VcsChanged("/project".into())], &host.invocation());

    let with_up = sample_status("feat/pr", 0, 0, 0);
    host.set_vcs_status(Some(with_up));
    plugin.handle_events(&[Event::VcsChanged("/project".into())], &host.invocation());
    assert!(host
        .project_notifications()
        .iter()
        .any(|(_, n)| n.actions.iter().any(|a| a.command == "open-pr-url")));
}

/// 为项目树与编辑器冲突测试准备两个提交不同的文件，默认没有活跃编辑器。
fn remote_menu_host() -> MockHost {
    let host = MockHost::install().with_capabilities(&[
        "project.read",
        "editor.read",
        "vcs.read",
        "clipboard",
        "events",
        "storage",
    ]);
    host.set_vcs_repositories(vec![RepositoryInfo {
        root: "/project".into(),
        relative_path: String::new(),
        branch: Some("main".into()),
        commit: None,
        upstream: None,
        ahead: 0,
        remotes: vec![("origin".into(), "git@github.com:suncall/oi.git".into())],
    }]);
    for (path, text, line, hash) in [
        ("/project/a.rs", "first\nsecond", 1, "aaaaaaaaaaaa"),
        ("/project/b.rs", "selected", 0, "bbbbbbbbbbbb"),
    ] {
        host.add_file(path, text);
        host.set_vcs_reads(
            vec![],
            path,
            vec![BlameLine {
                line,
                commit: hash.into(),
                author: "Example".into(),
                date: 1_700_000_000,
                summary: text.into(),
            }],
            None,
        );
    }
    host
}

/// 在 a.rs 第二行触发真实的文件打开事件，让插件保留与项目树选择不同的位置。
fn open_menu_editor(plugin: &mut OiGitToolBox, host: &MockHost) {
    host.open_editor("/project/a.rs", "rust", "first\nsecond", &[(1, 0, 1, 0)]);
    plugin.handle_events(
        &[Event::FileOpened("/project/a.rs".into())],
        &host.invocation(),
    );
}

#[test]
fn project_view_links_override_active_editor_and_cached_location() {
    let mut plugin = OiGitToolBox::default();
    // MockHost 没有关闭编辑器接口，重新安装宿主并沿用插件实例来保留光标缓存。
    for editor_open in [true, false] {
        let host = remote_menu_host();
        if editor_open {
            open_menu_editor(&mut plugin, &host);
        }
        host.select_paths(&["/project/b.rs"]);
        host.set_setting("remotePreviewInIde", "false");
        for command in ["copy-remote-link", "open-in-remote"] {
            plugin
                .run_command(command, &host.invocation(), Some("/project/b.rs"))
                .unwrap();
        }
        let expected = "https://github.com/suncall/oi/blob/main/b.rs";
        assert_eq!(host.clipboard().as_deref(), Some(expected));
        assert_eq!(host.opened_urls(), vec![expected]);
    }
}

#[test]
fn project_view_ignores_selection_even_for_the_same_file() {
    let host = remote_menu_host();
    let mut plugin = OiGitToolBox::default();
    host.open_editor("/project/a.rs", "rust", "first\nsecond", &[(0, 1, 1, 3)]);
    host.select_paths(&["/project/a.rs", "/project/b.rs"]);
    plugin
        .run_command("copy-remote-link", &host.invocation(), Some("/project/a.rs"))
        .unwrap();
    assert_eq!(
        host.clipboard().as_deref(),
        Some("https://github.com/suncall/oi/blob/main/a.rs")
    );

    host.select_paths(&[]);
    plugin
        .run_command("copy-remote-link", &host.invocation(), None)
        .unwrap();
    assert_eq!(
        host.clipboard().as_deref(),
        Some("https://github.com/suncall/oi/blob/main/a.rs#L1-L2")
    );
}

#[test]
fn project_view_directory_uses_tree_url_without_editor_lines() {
    let mut plugin = OiGitToolBox::default();
    let host = remote_menu_host();
    open_menu_editor(&mut plugin, &host);
    host.add_dir("/project/src");
    host.select_paths(&["/project/src"]);
    plugin
        .run_command("copy-remote-link", &host.invocation(), Some("/project/src"))
        .unwrap();
    assert_eq!(
        host.clipboard().as_deref(),
        Some("https://github.com/suncall/oi/tree/main/src")
    );
}

/// 目录复制和预览应保留相同层级，井号、字面百分号和问号不能截断路径。
#[test]
fn project_directory_link_encodes_special_characters_once() {
    let host = remote_menu_host();
    let mut plugin = OiGitToolBox::default();
    let path = "/project/C# 入门/100%20ok?";
    host.add_dir(path);
    host.select_paths(&[path]);
    for command in ["copy-remote-link", "open-in-remote"] {
        plugin
            .run_command(command, &host.invocation(), Some(path))
            .unwrap();
    }
    let expected =
        "https://github.com/suncall/oi/tree/main/C%23%20%E5%85%A5%E9%97%A8/100%2520ok%3F";
    assert_eq!(host.clipboard().as_deref(), Some(expected));
    assert_eq!(
        last_preview_payload(&host)["remotes"][0]["lineUrl"],
        expected
    );
}

/// 读取宿主收到的最后一条预览初始化消息，确认测试检查的是实际传给页面的数据。
fn last_preview_payload(host: &MockHost) -> serde_json::Value {
    let messages = host.view_messages();
    let (view, raw) = messages.last().expect("未收到预览初始化消息");
    assert_eq!(view, "remote-preview");
    let mut message: serde_json::Value = serde_json::from_str(raw).unwrap();
    assert_eq!(message["type"], "init");
    message["payload"].take()
}

/// 首次提交、删除和跨目录改名需要读取不同的两侧，路径中的空白也是文件名的一部分。
#[test]
fn preview_diff_reads_exact_paths_and_only_existing_sides() {
    let host = remote_menu_host().with_capabilities(&[
        "project.read",
        "editor.read",
        "vcs.read",
        "events",
        "storage",
        "process:git",
    ]);
    host.on_process("git", |args, _| {
        let output = match args[2].as_str() {
            "diff-tree" => {
                for flag in ["--root", "-z", "--find-renames"] {
                    assert!(args.iter().any(|arg| arg == flag), "missing {flag}");
                }
                "A\0 首行 \0D\0旧文件\0R100\0目录/旧\t名\0新\n名.md\0"
            }
            "show" => match args[3].as_str() {
                "bbbbbbbbbbbb: 首行 " => "初始",
                "bbbbbbbbbbbb^:旧文件" => "删除前",
                "bbbbbbbbbbbb^:目录/旧\t名" => "改名前",
                "bbbbbbbbbbbb:新\n名.md" => "改名后",
                other => panic!("unexpected path {other:?}"),
            },
            other => panic!("unexpected git command {other}"),
        };
        Ok(git_success(output))
    });
    host.select_paths(&["/project/b.rs"]);
    let ctx = host.invocation();
    let mut plugin = OiGitToolBox::default();
    plugin
        .run_command("open-in-remote", &ctx, Some("/project/b.rs"))
        .unwrap();
    let payload = last_preview_payload(&host);
    let files = payload["commit"]["changedFiles"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    for (index, path) in [" 首行 ", "旧文件", "新\n名.md"].iter().enumerate() {
        assert_eq!(files[index]["path"], *path);
        let message = serde_json::json!({
            "type": "open-diff", "commit": "bbbbbbbbbbbb", "path": path,
        });
        plugin
            .handle(
                "remote-preview",
                ViewEvent::Message(message.to_string()),
                &ctx,
            )
            .unwrap();
    }
    let diffs = host.opened_diffs();
    assert_eq!(diffs.len(), 3);
    assert_eq!(diffs[0].0.left, None);
    assert_eq!(diffs[0].0.right.as_deref(), Some("初始"));
    assert_eq!(diffs[1].0.left.as_deref(), Some("删除前"));
    assert_eq!(diffs[1].0.right, None);
    assert_eq!(diffs[2].0.left.as_deref(), Some("改名前"));
    assert_eq!(diffs[2].0.right.as_deref(), Some("改名后"));
}

#[test]
fn project_view_directory_preview_has_no_line_or_commit() {
    let host = remote_menu_host();
    let mut plugin = OiGitToolBox::default();
    open_menu_editor(&mut plugin, &host);
    host.add_dir("/project/src");
    for (path, name, url) in [
        (
            "/project/src",
            "src",
            "https://github.com/suncall/oi/tree/main/src",
        ),
        ("/project", "project", "https://github.com/suncall/oi"),
    ] {
        host.select_paths(&[path]);
        plugin
            .run_command("open-in-remote", &host.invocation(), Some(path))
            .unwrap();
        let payload = last_preview_payload(&host);
        assert_eq!(payload["isDirectory"], true);
        assert_eq!(payload["filePath"], name);
        assert_eq!(payload["branch"], "main");
        assert_eq!(payload["remotes"][0]["lineUrl"], url);
        assert!(payload["line1Based"].is_null());
        assert_eq!(payload["codeLines"], serde_json::json!([]));
        assert!(payload["commit"].is_null());

        // 弹框加载完成会请求重发数据，目录标记不能在第二次渲染时丢失。
        let count = host.view_messages().len();
        plugin
            .handle(
                "remote-preview",
                ViewEvent::Message(r#"{"type":"ready"}"#.into()),
                &host.invocation(),
            )
            .unwrap();
        assert_eq!(host.view_messages().len(), count + 1);
        assert_eq!(last_preview_payload(&host), payload);
    }
}

#[test]
fn project_view_empty_file_still_uses_line_preview() {
    let host = remote_menu_host();
    let mut plugin = OiGitToolBox::default();
    let path = "/project/empty.rs";
    host.add_file(path, "");
    host.select_paths(&[path]);
    plugin
        .run_command("open-in-remote", &host.invocation(), Some(path))
        .unwrap();
    let payload = last_preview_payload(&host);
    assert_eq!(payload["isDirectory"], false);
    assert_eq!(payload["line1Based"], 1);
    assert_eq!(payload["codeLines"], serde_json::json!([]));
    assert!(payload["commit"].is_null());
}

#[test]
fn project_view_preview_uses_selected_file_for_code_and_commit() {
    let mut plugin = OiGitToolBox::default();
    let host = remote_menu_host();
    open_menu_editor(&mut plugin, &host);
    host.select_paths(&["/project/b.rs"]);
    plugin
        .run_command("open-in-remote", &host.invocation(), Some("/project/b.rs"))
        .unwrap();
    let payload = last_preview_payload(&host);
    assert_eq!(payload["isDirectory"], false);
    assert_eq!(payload["filePath"], "b.rs");
    assert_eq!(payload["line1Based"], 1);
    assert_eq!(payload["codeLines"][0]["text"], "selected");
    assert_eq!(payload["codeLines"][0]["active"], true);
    assert_eq!(payload["commit"]["hash"], "bbbbbbbbbbbb");
    assert_eq!(
        payload["remotes"][0]["lineUrl"],
        "https://github.com/suncall/oi/blob/main/b.rs"
    );
    assert_eq!(
        payload["remotes"][0]["commitUrl"],
        "https://github.com/suncall/oi/commit/bbbbbbbbbbbb"
    );
}

#[test]
fn blame_details_require_an_editor_but_status_links_keep_their_fallback() {
    let mut plugin = OiGitToolBox::default();
    let active = remote_menu_host();
    open_menu_editor(&mut plugin, &active);
    active.answer_next_prompt(Some(&["copy-hash"]));
    plugin
        .run_command("show-blame-details", &active.invocation(), None)
        .unwrap();
    assert_eq!(active.clipboard().as_deref(), Some("aaaaaaaaaaaa"));

    let closed = remote_menu_host();
    closed.answer_next_prompt(Some(&["copy-hash"]));
    plugin
        .run_command("show-blame-details", &closed.invocation(), None)
        .unwrap();
    assert_eq!(closed.clipboard(), None);
    plugin
        .run_command("copy-remote-link", &closed.invocation(), None)
        .unwrap();
    assert_eq!(
        closed.clipboard().as_deref(),
        Some("https://github.com/suncall/oi/blob/main/a.rs#L2")
    );
}

#[test]
fn handles_optional_process_git_graceful_degradation_and_execution() {
    // 1. 未授予 process:git 时不崩溃，弹出授权引导
    let denied_host = MockHost::install().with_capabilities(&[
        "project.read",
        "editor.read",
        "vcs.read",
        "events",
        "storage",
    ]);
    denied_host.set_vcs_status(Some(sample_status("main", 0, 0, 0)));
    let mut plugin = OiGitToolBox::default();
    plugin
        .run_command("push-selected-tags", &denied_host.invocation(), None)
        .unwrap();
    assert!(denied_host
        .notifications()
        .iter()
        .any(|n| n.body.contains("process:git")));

    // 2. 授予 process:git 时成功执行分支切换与标签推送
    let host = MockHost::install().with_capabilities(&[
        "project.read",
        "editor.read",
        "vcs.read",
        "events",
        "storage",
        "process:git",
    ]);
    host.set_vcs_status(Some(sample_status("main", 0, 0, 0)));
    host.set_vcs_remotes(&[("origin", "git@github.com:suncall/oi.git")]);
    host.on_process("git", |args, _| {
        let joined = args.join(" ");
        if joined.contains("for-each-ref") {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "feat/a\nmain\n".into(),
                stderr: String::new(),
            })
        } else if joined.contains("tag --merged HEAD") {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "v0.1.0\n".into(),
                stderr: String::new(),
            })
        } else if joined.contains("tag --points-at HEAD") {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "v0.1.0\n".into(),
                stderr: String::new(),
            })
        } else {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            })
        }
    });

    host.answer_next_prompt(Some(&["feat/a"]));
    plugin
        .run_command("recent-branches", &host.invocation(), None)
        .unwrap();
    assert!(host
        .process_runs()
        .iter()
        .any(|r| r.args.ends_with(&["checkout".into(), "feat/a".into()])));

    host.answer_next_prompt(Some(&["v0.1.0"]));
    plugin
        .run_command("push-selected-tags", &host.invocation(), None)
        .unwrap();
    assert!(host
        .process_runs()
        .iter()
        .any(|r| r.args.ends_with(&["push".into(), "origin".into(), "v0.1.0".into()])));

    // 验证 Code Vision Inlay Hints
    host.set_setting("codeVisionEnabled", "true");
    host.set_vcs_reads(
        vec![],
        "/project/src/lib.rs",
        vec![BlameLine {
            line: 0,
            commit: "abcdef12".into(),
            author: "Alice".into(),
            date: 1_700_000_000,
            summary: "init".into(),
        }],
        None,
    );
    host.open_editor("/project/src/lib.rs", "rust", "pub fn demo() {}\n", &[(0, 0, 0, 0)]);
    let mut plugin2 = OiGitToolBox::default();
    plugin2
        .run_command("refresh-status", &host.invocation(), None)
        .unwrap();
    let hints = plugin2.inlay_hints(
        &InlayDocument {
            path: "/project/src/lib.rs".into(),
            language: "rust".into(),
            version: 1,
            text: "pub fn demo() {}\n".into(),
        },
        Range::new(Position::new(0, 0), Position::new(1, 0)),
    );
    assert_eq!(hints.len(), 1);
    let _ = Error::Cancelled;
}

#[test]
fn caret_moved_uses_cache_immediately_without_spawning_git_process() {
    let host = MockHost::install().with_capabilities(&[
        "project.read",
        "editor.read",
        "vcs.read",
        "events",
        "storage",
        "process:git",
    ]);
    host.set_vcs_status(Some(sample_status("main", 0, 0, 0)));
    host.on_process("git", |_, _| {
        Ok(ProcessOutput {
            status: Some(0),
            stdout: "v0.1.0\n".into(),
            stderr: String::new(),
        })
    });
    host.set_vcs_reads(
        vec![],
        "/project/src/fast.rs",
        vec![
            BlameLine {
                line: 0,
                commit: "11111111".into(),
                author: "Alice".into(),
                date: 1_700_000_000,
                summary: "first line".into(),
            },
            BlameLine {
                line: 1,
                commit: "22222222".into(),
                author: "Bob".into(),
                date: 1_700_000_000,
                summary: "second line".into(),
            },
        ],
        None,
    );
    host.open_editor("/project/src/fast.rs", "rust", "fn one() {}\nfn two() {}\n", &[(0, 0, 0, 0)]);

    let mut plugin = OiGitToolBox::default();
    plugin.activate(&host.context("suncall.oi.gittoolbox")).unwrap();
    // 首次 FileOpened 预热缓存
    plugin.handle_events(&[Event::FileOpened("/project/src/fast.rs".into())], &host.invocation());
    let baseline_runs = host.process_runs().len();

    // 1. 快速移动（settled = false）+ 同一批次尾合并：命中缓存，立即渲染到第 1 行，且 0 次 git 子进程调用
    plugin.handle_events(
        &[
            Event::Other {
                kind: "caret-moved".into(),
                data: r#"{"path":"/project/src/fast.rs","line":0,"col":3,"settled":false}"#.into(),
            },
            Event::Other {
                kind: "caret-moved".into(),
                data: r#"{"path":"/project/src/fast.rs","line":1,"col":2,"settled":false}"#.into(),
            },
        ],
        &host.invocation(),
    );
    assert_eq!(host.process_runs().len(), baseline_runs);
    let decos = host.styled_decorations();
    let items = decos
        .get(&(INLINE_BLAME_SET_ID.into(), "/project/src/fast.rs".into()))
        .expect("line 1 inline blame should render immediately on settled=false");
    assert_eq!(items[0].range.start.line, 1);
    assert!(items[0].after.as_deref().unwrap().contains("Bob"));
    assert!(items[0].after.as_deref().unwrap().contains("second line"));

    // 2. 同行左右移动短路 + SettingsChanged 后刷新配置缓存
    host.set_setting("inlineBlameShowSubject", "false");
    plugin.handle_events(
        &[
            Event::Other {
                kind: "caret-moved".into(),
                data: r#"{"path":"/project/src/fast.rs","line":1,"col":5,"settled":true}"#.into(),
            },
            Event::Other {
                kind: "settings-changed".into(),
                data: r#"["inlineBlameShowSubject"]"#.into(),
            },
            Event::Other {
                kind: "caret-moved".into(),
                data: r#"{"path":"/project/src/fast.rs","line":1,"col":6,"settled":false}"#.into(),
            },
        ],
        &host.invocation(),
    );
    let items_after = &host.styled_decorations()[&(INLINE_BLAME_SET_ID.into(), "/project/src/fast.rs".into())];
    assert!(items_after[0].after.as_deref().unwrap().contains("Bob"));
    assert!(!items_after[0].after.as_deref().unwrap().contains("second line"));
}

const CARET_PATH: &str = "/project/src/caret.rs";

/// 生成宿主的光标事件，行号从零开始，停稳状态只描述本次位置。
fn caret_event(line: u32, settled: bool) -> Event {
    Event::Other {
        kind: "caret-moved".into(),
        data: serde_json::json!({
            "path": CARET_PATH, "line": line, "col": 0, "settled": settled
        })
        .to_string(),
    }
}

/// 用两次提交模拟跨提交及同提交切行，允许在测试中替换正文以判断日志的加载时机。
fn set_caret_history(host: &MockHost, body: &str) {
    let commit = CommitInfo {
        id: "bbbbbbbb1234".into(),
        short_id: "bbbbbbb".into(),
        author: "Bob".into(),
        author_email: "bob@example.com".into(),
        date: 1_700_000_000,
        subject: "fix: #42".into(),
        body: body.into(),
        parents: vec![],
    };
    let lines = (0..3)
        .map(|line| BlameLine {
            line,
            commit: if line == 0 {
                "aaaaaaaa1234".into()
            } else {
                commit.id.clone()
            },
            author: if line == 0 {
                "Alice".into()
            } else {
                commit.author.clone()
            },
            date: commit.date,
            summary: if line == 0 {
                "first".into()
            } else {
                commit.subject.clone()
            },
        })
        .collect();
    host.set_vcs_reads(vec![commit], CARET_PATH, lines, None);
}

/// 打开固定的多行文件并预热 Blame，返回带宿主和插件状态的独立测试环境。
fn open_caret_fixture() -> (MockHost, OiGitToolBox) {
    let host = MockHost::install().with_capabilities(&[
        "project.read",
        "editor.read",
        "vcs.read",
        "events",
        "storage",
    ]);
    host.set_vcs_status(Some(sample_status("main", 0, 0, 0)));
    host.set_vcs_remotes(&[("origin", "git@github.com:example/one.git")]);
    set_caret_history(&host, "Details #91");
    host.open_editor(CARET_PATH, "rust", "one\n二🚀\nthree", &[(0, 0, 0, 0)]);
    let mut plugin = OiGitToolBox::default();
    plugin.activate(&host.context("suncall.oi.gittoolbox")).unwrap();
    plugin.handle_events(&[Event::FileOpened(CARET_PATH.into())], &host.invocation());
    (host, plugin)
}

/// 校验单行装饰没有残留在旧位置，并返回当前可见的悬停 Markdown。
fn caret_hover(host: &MockHost, line: u32, column: u32) -> String {
    let decorations = host.styled_decorations();
    let items = &decorations[&(INLINE_BLAME_SET_ID.into(), CARET_PATH.into())];
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].range.start, Position::new(line, column));
    assert_eq!(items[0].range.end, items[0].range.start);
    items[0].markdown_hover.clone().unwrap()
}

#[test]
fn current_line_distinguishes_same_commit_rows_without_changing_label_or_card() {
    let (host, mut plugin) = open_caret_fixture();
    let ctx = host.invocation();
    let key = (INLINE_BLAME_SET_ID.into(), CARET_PATH.into());
    let cases = [("en", "Line 2", "Line 3"), ("zh-CN", "第 2 行", "第 3 行")];
    for (locale, second, third) in cases {
        host.set_locale(locale);
        plugin.handle_events(
            &[Event::Other {
                kind: "settings-changed".into(),
                data: "[]".into(),
            }],
            &ctx,
        );
        // 预热同一提交的详情，确保切行时不靠异步补齐的 Markdown 区分行尾组件。
        plugin.handle_events(&[caret_event(1, true)], &ctx);
        let card = caret_hover(&host, 1, 3);
        assert!(card.contains("Details [#91]"));
        let decorations = host.styled_decorations();
        let label = decorations[&key][0].after.as_deref().unwrap();
        assert!(label.starts_with("  Bob, ") && label.ends_with(" · fix: #42"));
        assert_eq!(label.matches('·').count(), 1);

        for (line, column, suffix) in [(1, 3, second), (2, 5, third), (1, 3, second)] {
            plugin.handle_events(&[caret_event(line, false)], &ctx);
            assert_eq!(caret_hover(&host, line, column), card);
            let current = &host.styled_decorations()[&key][0];
            assert_eq!(current.after.as_deref(), Some(label));
            assert_eq!(
                current.hover.as_ref().unwrap(),
                &format!("{} · {suffix}", label.trim())
            );
        }
    }
}

#[test]
fn caret_batch_uses_only_the_latest_settle_state() {
    let (host, mut plugin) = open_caret_fixture();
    let ctx = host.invocation();
    plugin.handle_events(&[caret_event(0, true), caret_event(1, false)], &ctx);
    let fast = caret_hover(&host, 1, 3);
    assert!(fast.contains("[#42](https://github.com/example/one/issues/42)"));
    assert!(!fast.contains("Details") && !fast.contains("bob@example.com"));
    assert!(host.status_items()[STATUS_BAR_BLAME_ID].text.contains("Alice"));

    plugin.handle_events(
        &[
            caret_event(2, false),
            caret_event(1, false),
            caret_event(2, true),
        ],
        &ctx,
    );
    let detailed = caret_hover(&host, 2, 5);
    assert!(detailed.contains("Bob <bob@example.com>"));
    assert!(detailed.contains("Details [#91](https://github.com/example/one/issues/91)"));
    assert!(
        host.status_items()[STATUS_BAR_BLAME_ID]
            .text
            .contains("Bob")
    );
    plugin.handle_events(&[caret_event(1, false)], &ctx);
    assert_eq!(caret_hover(&host, 1, 3), detailed);
}

#[test]
fn hidden_caret_keeps_status_without_preloading_hover() {
    let (host, mut plugin) = open_caret_fixture();
    let ctx = host.invocation();
    plugin
        .run_command("set-inline-blame-mode", &ctx, Some("off"))
        .unwrap();
    plugin.handle_events(&[caret_event(1, false)], &ctx);
    plugin.handle_events(&[caret_event(1, true)], &ctx);
    assert!(host.styled_decorations().is_empty());
    assert!(
        host.status_items()[STATUS_BAR_BLAME_ID]
            .text
            .contains("Bob")
    );
    assert!(
        host.status_menu(STATUS_BAR_BLAME_ID)
            .iter()
            .any(|entry| matches!(
                entry, StatusMenuEntry::Action { command, .. } if command == "copy-line-commit-hash"
            ))
    );

    // 日志只应在重新显示并停稳后读取，隐藏期间的旧正文不能占用首次加载机会。
    set_caret_history(&host, "After showing #52");
    plugin
        .run_command("set-inline-blame-mode", &ctx, Some("current-line"))
        .unwrap();
    plugin.handle_events(&[caret_event(1, false)], &ctx);
    assert!(!caret_hover(&host, 1, 3).contains("Details"));
    plugin.handle_events(&[caret_event(1, true)], &ctx);
    assert!(caret_hover(&host, 1, 3).contains("After showing [#52]"));
}

/// 验证未保存修改既不沿用旧状态栏，也不会在停稳事件到达前把旧提交号复制出去。
#[test]
fn edited_line_never_copies_previous_hash_in_any_mode() {
    for mode in ["current-line", "all-lines", "commit-blocks"] {
        for settled_first in [true, false] {
            let host = MockHost::install().with_capabilities(&[
                "project.read",
                "editor.read",
                "vcs.read",
                "events",
                "storage",
                "clipboard",
            ]);
            host.set_vcs_status(Some(sample_status("main", 0, 0, 0)));
            set_caret_history(&host, "Before editing");
            host.open_editor(CARET_PATH, "rust", "one\n二🚀\nthree", &[(2, 5, 2, 5)]);
            let mut plugin = OiGitToolBox::default();
            plugin
                .activate(&host.context("suncall.oi.gittoolbox"))
                .unwrap();
            let ctx = host.invocation();
            plugin
                .run_command("set-inline-blame-mode", &ctx, Some(mode))
                .unwrap();
            plugin
                .run_command("copy-line-commit-hash", &ctx, None)
                .unwrap();
            assert_eq!(host.clipboard().as_deref(), Some("bbbbbbbb1234"));
            host.set_clipboard(None, None);
            host.type_in_editor("!");
            host.set_vcs_reads(
                vec![],
                CARET_PATH,
                vec![BlameLine {
                    line: 2,
                    commit: "000000000000".into(),
                    author: "You".into(),
                    date: 0,
                    summary: String::new(),
                }],
                None,
            );
            if settled_first {
                plugin.handle_events(&[caret_event(2, true)], &ctx);
            }
            plugin
                .run_command("copy-line-commit-hash", &ctx, None)
                .unwrap();
            assert!(
                host.clipboard().is_none(),
                "{mode}, settled={settled_first}"
            );
            plugin.handle_events(&[caret_event(2, true)], &ctx);
            assert!(!host.status_menu(STATUS_BAR_BLAME_ID).iter().any(|entry| matches!(
                entry, StatusMenuEntry::Action { command, .. } if command == "copy-line-commit-hash"
            )));
            assert!(caret_hover(&host, 2, 6).contains("Not Committed Yet"));
        }
    }
}

#[test]
fn hidden_caret_tracks_edits_before_inline_is_restored() {
    let (host, mut plugin) = open_caret_fixture();
    let ctx = host.invocation();
    plugin.handle_events(&[caret_event(2, true)], &ctx);
    assert!(caret_hover(&host, 2, 5).contains("Details"));
    plugin
        .run_command("set-inline-blame-mode", &ctx, Some("off"))
        .unwrap();

    host.type_in_editor("!");
    host.set_vcs_reads(
        vec![],
        CARET_PATH,
        vec![BlameLine {
            line: 2,
            commit: "000000000000".into(),
            author: "You".into(),
            date: 0,
            summary: String::new(),
        }],
        None,
    );
    plugin.handle_events(&[caret_event(2, true)], &ctx);
    assert!(host.styled_decorations().is_empty());
    assert!(
        !host
            .status_menu(STATUS_BAR_BLAME_ID)
            .iter()
            .any(|entry| matches!(
                entry, StatusMenuEntry::Action { command, .. } if command == "copy-line-commit-hash"
            ))
    );

    plugin
        .run_command("set-inline-blame-mode", &ctx, Some("current-line"))
        .unwrap();
    plugin.handle_events(&[caret_event(2, false)], &ctx);
    let hover = caret_hover(&host, 2, 6);
    assert!(hover.contains("Not Committed Yet") && !hover.contains("Details"));
}

#[test]
fn blank_line_skips_log_and_visible_line_loads_the_latest_body() {
    let (host, mut plugin) = open_caret_fixture();
    let ctx = host.invocation();
    host.set_setting("inlineBlameHideOnBlankLine", "true");
    host.open_editor(CARET_PATH, "rust", "one\n  \nthree", &[(1, 0, 1, 0)]);
    plugin.handle_events(
        &[Event::Other {
            kind: "settings-changed".into(),
            data: r#"["inlineBlameHideOnBlankLine"]"#.into(),
        }],
        &ctx,
    );
    plugin.handle_events(&[caret_event(1, true)], &ctx);
    assert!(host.styled_decorations().is_empty());
    assert!(
        host.status_items()[STATUS_BAR_BLAME_ID]
            .text
            .contains("Bob")
    );

    set_caret_history(&host, "Visible #83");
    plugin.handle_events(&[caret_event(2, false)], &ctx);
    assert!(!caret_hover(&host, 2, 5).contains("Details"));
    plugin.handle_events(&[caret_event(2, true)], &ctx);
    assert!(caret_hover(&host, 2, 5).contains("Visible [#83]"));
}

#[test]
fn caret_switching_files_at_the_same_line_preserves_each_files_hover() {
    let (host, mut plugin) = open_caret_fixture();
    let ctx = host.invocation();
    plugin.handle_events(&[caret_event(1, true)], &ctx);
    let detailed = caret_hover(&host, 1, 3);
    assert!(detailed.contains("Details [#91]"));

    // 同一提交在另一文件里尚未加载正文。首次显示必须使用该文件的摘要和 UTF-16 列。
    let other = "/project/src/other.rs";
    host.set_vcs_reads(
        vec![],
        other,
        vec![BlameLine {
            line: 1,
            commit: "bbbbbbbb1234".into(),
            author: "Bob".into(),
            date: 1_700_000_000,
            summary: "fix: #42".into(),
        }],
        None,
    );
    host.open_editor(other, "rust", "one\nsecond", &[(1, 0, 1, 0)]);
    plugin.handle_events(&[Event::FileOpened(other.into())], &ctx);
    let decorations = host.styled_decorations();
    let second = &decorations[&(INLINE_BLAME_SET_ID.into(), other.into())][0];
    assert_eq!(second.range.start, Position::new(1, 6));
    let summary = second.markdown_hover.as_ref().unwrap();
    assert!(summary.contains("[#42]") && !summary.contains("Details"));

    host.open_editor(CARET_PATH, "rust", "one\n二🚀\nthree", &[(1, 0, 1, 0)]);
    plugin.handle_events(&[Event::EditorFocused(Some(CARET_PATH.into()))], &ctx);
    assert_eq!(caret_hover(&host, 1, 3), detailed);
    set_caret_history(&host, "Saved #71");
    plugin.handle_events(
        &[Event::FileSaved(CARET_PATH.into()), caret_event(1, true)],
        &ctx,
    );
    assert!(caret_hover(&host, 1, 3).contains("Saved [#71]"));
}

#[test]
fn caret_hover_uses_details_loaded_by_preview_without_moving_again() {
    let (host, mut plugin) = open_caret_fixture();
    host.set_vcs_repositories(vec![RepositoryInfo {
        root: "/project".into(),
        relative_path: "src/caret.rs".into(),
        branch: Some("main".into()),
        commit: None,
        upstream: None,
        ahead: 0,
        remotes: vec![("origin".into(), "git@github.com:example/one.git".into())],
    }]);
    host.open_editor(CARET_PATH, "rust", "one\n二🚀\nthree", &[(1, 0, 1, 0)]);
    let ctx = host.invocation();
    plugin.handle_events(&[caret_event(1, false)], &ctx);
    assert!(!caret_hover(&host, 1, 3).contains("Details"));

    // 光标停稳前预览已取回提交正文，停稳时要补全同一行的悬停卡，无需再读日志。
    plugin
        .run_command("open-commit-in-remote", &ctx, None)
        .unwrap();
    assert_eq!(last_preview_payload(&host)["commit"]["body"], "Details #91");
    set_caret_history(&host, "Unexpected second fetch");
    plugin.handle_events(&[caret_event(1, true)], &ctx);
    assert!(caret_hover(&host, 1, 3).contains("Details [#91]"));
}

#[test]
fn caret_hover_refreshes_after_document_settings_and_remote_changes() {
    let (host, mut plugin) = open_caret_fixture();
    let ctx = host.invocation();
    plugin.handle_events(&[caret_event(2, true)], &ctx);
    assert!(caret_hover(&host, 2, 5).contains("Details [#91]"));

    host.type_in_editor("🚀");
    set_caret_history(&host, "Updated #99");
    plugin.handle_events(&[caret_event(2, true)], &ctx);
    let edited = caret_hover(&host, 2, 7);
    assert!(edited.contains("Updated [#99]") && !edited.contains("Details"));

    host.set_setting(
        "issueRules",
        r##"[{"pattern":"#(42)","urlTemplate":"https://tickets.example.com/$1"}]"##,
    );
    host.set_setting("inlineBlameShowSubject", "false");
    plugin.handle_events(
        &[Event::Other {
            kind: "settings-changed".into(),
            data: r#"["issueRules","inlineBlameShowSubject"]"#.into(),
        }],
        &ctx,
    );
    plugin.handle_events(&[caret_event(1, true)], &ctx);
    let custom = caret_hover(&host, 1, 3);
    assert!(custom.contains("[#42](https://tickets.example.com/42)"));
    assert!(custom.contains("[#99](https://github.com/example/one/issues/99)"));
    let decos = host.styled_decorations();
    let current = &decos[&(INLINE_BLAME_SET_ID.into(), CARET_PATH.into())][0];
    assert!(!current.after.as_ref().unwrap().contains("fix:"));

    host.set_vcs_remotes(&[("origin", "git@gitlab.com:example/two.git")]);
    plugin.handle_events(
        &[Event::VcsChanged("/project".into()), caret_event(1, true)],
        &ctx,
    );
    let changed = caret_hover(&host, 1, 3);
    assert!(changed.contains("[#99](https://gitlab.com/example/two/-/issues/99)"));
    assert!(!changed.contains("github.com"));
}

#[test]
fn supports_zero_latency_prepopulated_modes_and_lazy_hover_details() {
    let host = MockHost::install().with_capabilities(&[
        "project.read",
        "editor.read",
        "vcs.read",
        "events",
        "storage",
    ]);
    host.set_setting("inlineBlameHideOnBlankLine", "true");
    host.set_vcs_status(Some(sample_status("main", 0, 0, 0)));
    host.set_vcs_reads(
        vec![CommitInfo {
            id: "c1111111".into(),
            short_id: "c111111".into(),
            author: "Alice".into(),
            author_email: "alice@example.com".into(),
            date: 1_700_000_000,
            subject: "init block 1".into(),
            body: "Full commit body loaded lazily on settle".into(),
            parents: vec![],
        }],
        "/project/src/blocks.rs",
        vec![
            BlameLine { line: 0, commit: "c1111111".into(), author: "Alice".into(), date: 1_700_000_000, summary: "init block 1".into() },
            BlameLine { line: 1, commit: "c1111111".into(), author: "Alice".into(), date: 1_700_000_000, summary: "init block 1".into() },
            BlameLine { line: 2, commit: "c1111111".into(), author: "Alice".into(), date: 1_700_000_000, summary: "init block 1".into() },
            BlameLine { line: 3, commit: "c2222222".into(), author: "Bob".into(), date: 1_700_000_100, summary: "init block 2".into() },
            BlameLine { line: 4, commit: "c2222222".into(), author: "Bob".into(), date: 1_700_000_100, summary: "init block 2".into() },
        ],
        None,
    );
    host.open_editor(
        "/project/src/blocks.rs",
        "rust",
        "line0\nline1\n   \nline3\nline4\n",
        &[(0, 0, 0, 0)],
    );

    let mut plugin = OiGitToolBox::default();
    plugin.activate(&host.context("suncall.oi.gittoolbox")).unwrap();
    plugin.handle_events(&[Event::FileOpened("/project/src/blocks.rs".into())], &host.invocation());

    // 1. CurrentLine 首次预热不拉正文（快速）；settled=true 后惰性加载完整正文
    let before_settle = &host.styled_decorations()[&(INLINE_BLAME_SET_ID.into(), "/project/src/blocks.rs".into())];
    assert!(!before_settle[0].markdown_hover.as_deref().unwrap().contains("Full commit body"));

    plugin.handle_events(
        &[Event::Other {
            kind: "caret-moved".into(),
            data: r#"{"path":"/project/src/blocks.rs","line":0,"col":1,"settled":true}"#.into(),
        }],
        &host.invocation(),
    );
    let after_settle = &host.styled_decorations()[&(INLINE_BLAME_SET_ID.into(), "/project/src/blocks.rs".into())];
    assert!(after_settle[0].markdown_hover.as_deref().unwrap().contains("Full commit body"));

    // 2. 切换至 CommitBlocks 模式（0ms 预铺）：仅在连续 commit 块首行（line 0 和 line 3）生成 2 条装饰
    plugin.run_command("cycle-inline-blame-mode", &host.invocation(), None).unwrap();
    let block_decos = &host.styled_decorations()[&(INLINE_BLAME_SET_ID.into(), "/project/src/blocks.rs".into())];
    assert_eq!(block_decos.len(), 2);
    assert_eq!(block_decos[0].range.start.line, 0);
    assert_eq!(block_decos[1].range.start.line, 3);
    for item in block_decos {
        assert_eq!(item.hover.as_deref(), item.after.as_deref().map(str::trim));
    }

    // 预铺模式下 CaretMoved(settled=true) 只更新状态栏，不破坏编辑器全量装饰
    plugin.handle_events(
        &[Event::Other {
            kind: "caret-moved".into(),
            data: r#"{"path":"/project/src/blocks.rs","line":4,"col":0,"settled":true}"#.into(),
        }],
        &host.invocation(),
    );
    assert_eq!(
        host.styled_decorations()[&(INLINE_BLAME_SET_ID.into(), "/project/src/blocks.rs".into())].len(),
        2
    );

    // 3. 切换至 AllLines 模式（0ms 全行预铺）：跳过空白行 2，共 4 条装饰
    plugin.run_command("cycle-inline-blame-mode", &host.invocation(), None).unwrap();
    let all_decos = &host.styled_decorations()[&(INLINE_BLAME_SET_ID.into(), "/project/src/blocks.rs".into())];
    assert_eq!(all_decos.len(), 4);
    assert_eq!(
        all_decos.iter().map(|d| d.range.start.line).collect::<Vec<_>>(),
        vec![0, 1, 3, 4]
    );
    for item in all_decos {
        assert_eq!(item.hover.as_deref(), item.after.as_deref().map(str::trim));
    }

    // 4. 再切换回 CurrentLine 模式：恢复单行装饰
    plugin.run_command("cycle-inline-blame-mode", &host.invocation(), None).unwrap();
    let back_single = &host.styled_decorations()[&(INLINE_BLAME_SET_ID.into(), "/project/src/blocks.rs".into())];
    assert_eq!(back_single.len(), 1);
}

#[test]
fn persists_blame_mode_and_reflects_selection_in_status_menu() {
    let host = MockHost::install().with_capabilities(&[
        "project.read",
        "editor.read",
        "vcs.read",
        "events",
        "storage",
    ]);
    host.set_vcs_status(Some(sample_status("main", 0, 0, 0)));
    host.set_vcs_reads(
        vec![],
        "/project/src/menu.rs",
        vec![
            BlameLine { line: 0, commit: "c1111111".into(), author: "Alice".into(), date: 1_700_000_000, summary: "b1".into() },
            BlameLine { line: 1, commit: "c1111111".into(), author: "Alice".into(), date: 1_700_000_000, summary: "b1".into() },
            BlameLine { line: 2, commit: "c2222222".into(), author: "Bob".into(), date: 1_700_000_100, summary: "b2".into() },
        ],
        None,
    );
    host.open_editor("/project/src/menu.rs", "rust", "l0\nl1\nl2\n", &[(0, 0, 0, 0)]);

    let has_header = |menu: &[StatusMenuEntry], needle: &str| -> bool {
        menu.iter()
            .any(|e| matches!(e, StatusMenuEntry::Header(h) if h.contains(needle)))
    };
    let radio_selected_arg = |menu: &[StatusMenuEntry]| -> Option<String> {
        menu.iter().find_map(|e| match e {
            StatusMenuEntry::Action {
                label,
                command,
                argument: Some(arg),
                ..
            } if command == "set-inline-blame-mode" && label.starts_with('●') => Some(arg.clone()),
            _ => None,
        })
    };

    let has_command = |menu: &[StatusMenuEntry], cmd: &str| -> bool {
        menu.iter()
            .any(|e| matches!(e, StatusMenuEntry::Action { command, .. } if command == cmd))
    };

    // 1. 首次激活：默认 Current Line，Blame 模式菜单独立挂在底部 line-blame，左侧 git-status 菜单保持精简
    let mut plugin1 = OiGitToolBox::default();
    plugin1.activate(&host.context("suncall.oi.gittoolbox")).unwrap();
    let git_menu = host.status_menu(STATUS_BAR_GIT_ID);
    assert!(!has_command(&git_menu, "set-inline-blame-mode"));
    let menu1 = host.status_menu(STATUS_BAR_BLAME_ID);
    assert!(has_header(&menu1, "Current: Current Line"));
    assert_eq!(radio_selected_arg(&menu1).as_deref(), Some("current-line"));
    assert!(host.status_items()[STATUS_BAR_BLAME_ID].text.contains("Current Line"));

    // 2. 通过底部 Blame 菜单直选命令切换至 commit-blocks；当前行有已提交 Blame 时同步暴露 4 个提交快捷操作
    plugin1
        .run_command("set-inline-blame-mode", &host.invocation(), Some("commit-blocks"))
        .unwrap();
    let decos_blocks = &host.styled_decorations()[&(INLINE_BLAME_SET_ID.into(), "/project/src/menu.rs".into())];
    assert_eq!(decos_blocks.len(), 2);
    let menu2 = host.status_menu(STATUS_BAR_BLAME_ID);
    assert!(has_header(&menu2, "Current: Blocks 0ms"));
    assert_eq!(radio_selected_arg(&menu2).as_deref(), Some("commit-blocks"));
    assert!(host.status_items()[STATUS_BAR_BLAME_ID].text.contains("Blocks 0ms"));
    assert!(has_command(&menu2, "copy-line-commit-hash"));
    assert!(has_command(&menu2, "show-commit-diff"));
    assert!(has_command(&menu2, "open-commit-in-remote"));
    assert!(has_command(&menu2, "open-in-remote"));

    // 3. 模拟 IDE 重启：创建全新插件实例并激活，应自动恢复 commit-blocks 而无需重设
    drop(plugin1);
    let _ = openidea_plugin::host::clear_decorations(INLINE_BLAME_SET_ID);
    let mut plugin2 = OiGitToolBox::default();
    plugin2.activate(&host.context("suncall.oi.gittoolbox")).unwrap();
    let menu_restarted = host.status_menu(STATUS_BAR_BLAME_ID);
    assert!(has_header(&menu_restarted, "Current: Blocks 0ms"));
    assert_eq!(radio_selected_arg(&menu_restarted).as_deref(), Some("commit-blocks"));

    // 重启后未重发 FileOpened 时，直接点击已打开文件触发 caret-moved(settled=false) 也能立即补齐预铺装饰
    plugin2.handle_events(
        &[Event::Other {
            kind: "caret-moved".into(),
            data: r#"{"path":"/project/src/menu.rs","line":1,"col":0,"settled":false}"#.into(),
        }],
        &host.invocation(),
    );
    let decos_restored = &host.styled_decorations()[&(INLINE_BLAME_SET_ID.into(), "/project/src/menu.rs".into())];
    assert_eq!(decos_restored.len(), 2);

    // 4. 切换为关闭状态 off：右侧状态栏按钮常驻并标注 Off，重启后仍保持关闭
    plugin2
        .run_command("set-inline-blame-mode", &host.invocation(), Some("off"))
        .unwrap();
    assert!(!host
        .styled_decorations()
        .contains_key(&(INLINE_BLAME_SET_ID.into(), "/project/src/menu.rs".into())));
    let menu_off = host.status_menu(STATUS_BAR_BLAME_ID);
    assert!(has_header(&menu_off, "Current: Off"));
    assert_eq!(radio_selected_arg(&menu_off).as_deref(), Some("off"));
    assert!(host.status_items()[STATUS_BAR_BLAME_ID].text.contains("Off"));

    drop(plugin2);
    let mut plugin3 = OiGitToolBox::default();
    plugin3.activate(&host.context("suncall.oi.gittoolbox")).unwrap();
    plugin3.handle_events(&[Event::FileOpened("/project/src/menu.rs".into())], &host.invocation());
    assert!(!host
        .styled_decorations()
        .contains_key(&(INLINE_BLAME_SET_ID.into(), "/project/src/menu.rs".into())));

    // 5. 修改其他 Settings（如 inlineBlameShowSubject）不会冲掉持久化的 off 状态；
    //    显式修改 inlineBlameDisplayMode / inlineBlameEnabled 则同步生效
    plugin3.handle_events(
        &[Event::Other {
            kind: "settings-changed".into(),
            data: r#"["inlineBlameShowSubject"]"#.into(),
        }],
        &host.invocation(),
    );
    assert_eq!(radio_selected_arg(&host.status_menu(STATUS_BAR_BLAME_ID)).as_deref(), Some("off"));

    host.set_setting("inlineBlameDisplayMode", r#""all-lines""#);
    plugin3.handle_events(
        &[Event::Other {
            kind: "settings-changed".into(),
            data: r#"["inlineBlameDisplayMode","inlineBlameEnabled"]"#.into(),
        }],
        &host.invocation(),
    );
    assert_eq!(
        radio_selected_arg(&host.status_menu(STATUS_BAR_BLAME_ID)).as_deref(),
        Some("all-lines")
    );
    assert!(host.status_items()[STATUS_BAR_BLAME_ID].text.contains("All Lines 0ms"));
    assert_eq!(
        host.styled_decorations()[&(INLINE_BLAME_SET_ID.into(), "/project/src/menu.rs".into())].len(),
        3
    );
}

#[test]
fn resolves_gitid_aliases_gitcode_and_auto_issue_links_in_hover() {
    let host = MockHost::install().with_capabilities(&[
        "project.read",
        "editor.read",
        "vcs.read",
        "events",
        "storage",
    ]);
    host.set_vcs_status(Some(sample_status("main", 0, 0, 0)));
    host.set_vcs_remotes(&[
        ("GitHub", "git@gitid-github-3ae4be6b:Jonni-java/OiGitToolBox.git"),
        ("GitCode", "git@gitid-gitcode-ed11dcd1:J_onni/OiGitToolBox.git"),
    ]);
    host.set_vcs_reads(
        vec![CommitInfo {
            id: "abcd12345678".into(),
            short_id: "abcd123".into(),
            author: "Jonni".into(),
            author_email: "jonni@suncall.net".into(),
            date: 1_700_000_000,
            subject: "fix: resolve lock #128".into(),
            body: "See #42 for background".into(),
            parents: vec![],
        }],
        "/project/src/pay.rs",
        vec![BlameLine {
            line: 0,
            commit: "abcd12345678".into(),
            author: "Jonni".into(),
            date: 1_700_000_000,
            summary: "fix: resolve lock #128".into(),
        }],
        None,
    );
    host.open_editor("/project/src/pay.rs", "rust", "fn pay() {}\n", &[(0, 0, 0, 0)]);

    let mut plugin = OiGitToolBox::default();
    plugin.activate(&host.context("suncall.oi.gittoolbox")).unwrap();
    plugin.handle_events(&[Event::FileOpened("/project/src/pay.rs".into())], &host.invocation());
    plugin.handle_events(
        &[Event::Other {
            kind: "caret-moved".into(),
            data: r#"{"path":"/project/src/pay.rs","line":0,"col":1,"settled":true}"#.into(),
        }],
        &host.invocation(),
    );

    let decos = &host.styled_decorations()[&(INLINE_BLAME_SET_ID.into(), "/project/src/pay.rs".into())];
    let md = decos[0].markdown_hover.as_deref().unwrap();
    assert!(md.contains("https://github.com/Jonni-java/OiGitToolBox/commit/abcd12345678"));
    assert!(md.contains("[#128](https://github.com/Jonni-java/OiGitToolBox/issues/128)"));
    assert!(md.contains("[#42](https://github.com/Jonni-java/OiGitToolBox/issues/42)"));
}

#[test]
fn recovers_status_bar_menu_after_edit_and_keeps_actions_on_uncommitted_lines() {
    let host = MockHost::install().with_capabilities(&[
        "project.read",
        "editor.read",
        "vcs.read",
        "events",
        "storage",
    ]);
    host.set_vcs_status(Some(sample_status("main", 0, 0, 1)));
    host.set_vcs_reads(
        vec![],
        "/project/src/edit.rs",
        vec![
            BlameLine {
                line: 0,
                commit: "0000000000000000".into(),
                author: "You".into(),
                date: 0,
                summary: String::new(),
            },
            BlameLine {
                line: 1,
                commit: "deadbeef1234".into(),
                author: "Alice".into(),
                date: 1_700_000_000,
                summary: "stable line".into(),
            },
        ],
        Some("diff --git a/src/edit.rs b/src/edit.rs\n+modified".into()),
    );
    host.open_editor("/project/src/edit.rs", "rust", "// dirty\nfn stable() {}\n", &[(0, 0, 0, 0)]);

    let mut plugin = OiGitToolBox::default();
    plugin.activate(&host.context("suncall.oi.gittoolbox")).unwrap();
    plugin.handle_events(&[Event::FileOpened("/project/src/edit.rs".into())], &host.invocation());

    // 未提交行依然保留「查看未提交改动」和「在远程仓库打开当前行」菜单项
    let menu_uncommitted = host.status_menu(STATUS_BAR_BLAME_ID);
    assert!(menu_uncommitted.iter().any(|e| matches!(
        e,
        StatusMenuEntry::Action { command, .. } if command == "open-in-remote"
    )));
    assert!(menu_uncommitted.iter().any(|e| matches!(
        e,
        StatusMenuEntry::Action { command, .. } if command == "show-commit-diff"
    )));

    // 切到已提交第 1 行：先 settled=false 再 settled=true，状态栏必须恢复该行提交操作且不能卡死
    plugin.handle_events(
        &[Event::Other {
            kind: "caret-moved".into(),
            data: r#"{"path":"/project/src/edit.rs","line":1,"col":2,"settled":false}"#.into(),
        }],
        &host.invocation(),
    );
    plugin.handle_events(
        &[Event::Other {
            kind: "caret-moved".into(),
            data: r#"{"path":"/project/src/edit.rs","line":1,"col":2,"settled":true}"#.into(),
        }],
        &host.invocation(),
    );

    let menu_committed = host.status_menu(STATUS_BAR_BLAME_ID);
    assert!(menu_committed.iter().any(|e| matches!(
        e,
        StatusMenuEntry::Action { command, .. } if command == "open-commit-in-remote"
    )));
    assert!(host.status_items()[STATUS_BAR_BLAME_ID].text.contains("Alice"));
}

#[test]
fn opens_remote_preview_dialog_and_fetches_inline_issue_with_fallback() {
    let host = MockHost::install().with_capabilities(&[
        "project.read",
        "editor.read",
        "vcs.read",
        "events",
        "storage",
        "net:api.github.com",
    ]);
    host.set_vcs_repositories(vec![RepositoryInfo {
        root: "/project".into(),
        relative_path: "src/app.rs".into(),
        branch: Some("main".into()),
        commit: Some("f3c397b8".into()),
        upstream: None,
        ahead: 0,
        remotes: vec![
            ("GitHub".into(), "git@gitid-github-3ae4be6b:Jonni-java/OiGitToolBox.git".into()),
            ("Gitee".into(), "git@gitid-gitee-f9cb949a:jonniyang/OiGitToolBox.git".into()),
        ],
    }]);
    host.set_vcs_reads(
        vec![CommitInfo {
            id: "f3c397b8aabb".into(),
            short_id: "f3c397b".into(),
            author: "jonniyang".into(),
            author_email: "jonni@suncall.net".into(),
            date: 1_700_000_000,
            subject: "feat: remote preview #128".into(),
            body: "Preview body".into(),
            parents: vec![],
        }],
        "/project/src/app.rs",
        vec![BlameLine {
            line: 1,
            commit: "f3c397b8aabb".into(),
            author: "jonniyang".into(),
            date: 1_700_000_000,
            summary: "feat: remote preview #128".into(),
        }],
        None,
    );
    host.open_editor("/project/src/app.rs", "rust", "line1\nlet target = true;\nline3\n", &[(1, 0, 1, 0)]);

    host.on_fetch(|req| {
        if req.url.contains("api.github.com/repos/Jonni-java/OiGitToolBox/issues/128") {
            Ok(HttpResponse {
                status: 200,
                headers: vec![],
                body: br#"{"title":"Support in-IDE preview dialog","state":"open","body":"Detail","html_url":"https://github.com/Jonni-java/OiGitToolBox/issues/128","user":{"login":"jonniyang"},"labels":[{"name":"enhancement"}]}"#.to_vec(),
            })
        } else {
            Err(Error::Denied("net:ask denied".into()))
        }
    });

    let mut plugin = OiGitToolBox::default();
    plugin.activate(&host.context("suncall.oi.gittoolbox")).unwrap();
    plugin.handle_events(&[Event::FileOpened("/project/src/app.rs".into())], &host.invocation());

    // 默认开启 remotePreviewInIde -> 打开内置弹框而非直接跳浏览器
    plugin
        .run_command("open-commit-in-remote", &host.invocation(), None)
        .unwrap();
    assert!(host.opened_urls().is_empty());
    assert_eq!(host.revealed_views(), vec!["remote-preview"]);
    let preview = last_preview_payload(&host);
    let preview_id = preview["previewId"].as_u64().unwrap();
    assert_eq!(
        preview["remotes"][1]["issueUrlTemplate"],
        "https://gitee.com/jonniyang/OiGitToolBox/issues/$1"
    );
    let msgs = host.view_messages();
    assert!(msgs.iter().any(|(v, m)| v == "remote-preview"
        && !m.contains("Support in-IDE preview dialog")
        && m.contains("f3c397b8aabb")));

    // 弹框请求拉取 GitHub #128
    plugin
        .handle(
            "remote-preview",
            ViewEvent::Message(
                r#"{"type":"fetch-issue","number":128,"remote_index":0,"fallback_url":"https://github.com/Jonni-java/OiGitToolBox/issues/128"}"#.into(),
            ),
            &host.invocation(),
        )
        .unwrap();
    assert!(host
        .view_messages()
        .iter()
        .any(|(v, m)| v == "remote-preview" && m.contains("Support in-IDE preview dialog")));

    // 即使页面仍传入旧链接，Gitee 请求被拒时也只能回退到当前远端。
    let mut second = serde_json::json!({
        "type": "fetch-issue", "number": 128, "remote_index": 1,
        "preview_id": preview_id, "request_id": 37,
        "fallback_url": "https://github.com/Jonni-java/OiGitToolBox/issues/128"
    });
    plugin
        .handle(
            "remote-preview",
            ViewEvent::Message(second.to_string()),
            &host.invocation(),
        )
        .unwrap();
    let messages = host.view_messages();
    let (view, raw) = messages.last().unwrap();
    assert_eq!(view, "remote-preview");
    let reply: serde_json::Value = serde_json::from_str(raw).unwrap();
    assert_eq!(reply["type"], "issue-error");
    assert_eq!(
        reply["fallbackUrl"],
        "https://gitee.com/jonniyang/OiGitToolBox/issues/128"
    );
    assert_eq!(reply["previewId"], preview_id);
    assert_eq!(reply["requestId"], 37);
    assert_eq!(reply["remoteIndex"], 1);
    plugin
        .run_command("open-commit-in-remote", &host.invocation(), None)
        .unwrap();
    let next = last_preview_payload(&host);
    assert_ne!(next["previewId"], preview_id);
    let count = host.view_messages().len();
    for (id, index) in [
        (preview["previewId"].clone(), 1),
        (next["previewId"].clone(), 9),
    ] {
        second["preview_id"] = id;
        second["remote_index"] = index.into();
        plugin
            .handle(
                "remote-preview",
                ViewEvent::Message(second.to_string()),
                &host.invocation(),
            )
            .unwrap();
        assert_eq!(host.view_messages().len(), count);
    }

    // 自定义编号保留配置的外部工单地址，不能被改写为 GitHub 或 Gitee 链接。
    host.set_setting(
        "issueRules",
        r##"[{"pattern":"#([0-9]+)","urlTemplate":"https://issues.example.test/t/$1"}]"##,
    );
    plugin.handle_events(
        &[Event::Other {
            kind: "settings-changed".into(),
            data: r#"["issueRules"]"#.into(),
        }],
        &host.invocation(),
    );
    plugin
        .run_command("open-commit-in-remote", &host.invocation(), None)
        .unwrap();
    let custom = last_preview_payload(&host);
    let issue = &custom["commit"]["issues"][0];
    assert_eq!(issue["url"], "https://issues.example.test/t/128");
    assert!(issue["number"].is_null());

    // 关闭 remotePreviewInIde 时退回直接打开浏览器（无 origin 的多远端时弹出选择框）
    host.set_setting("remotePreviewInIde", "false");
    host.answer_next_prompt(Some(&["0"]));
    plugin
        .run_command("open-in-remote", &host.invocation(), None)
        .unwrap();
    assert!(!host.opened_urls().is_empty());
}
