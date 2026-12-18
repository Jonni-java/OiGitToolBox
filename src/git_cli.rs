//! `process:git` 可选能力的安全封装与统一降级提示。

use openidea_plugin::{host, Error, NotificationLevel, Project};

use crate::config::tr;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitCliError {
    /// 用户尚未授予 `process:git` 可选权限。
    PermissionDenied,
    /// Git 命令返回非零退出码或进程执行失败。
    Failed(String),
}

impl GitCliError {
    pub fn to_user_message(&self, zh: bool) -> String {
        match self {
            Self::PermissionDenied => tr(
                zh,
                "需要授予可选权限 `process:git` 才能执行该 Git 操作，请在 Settings › Plugins › OiGitToolBox 中启用。",
                "Optional capability `process:git` is required for this Git operation. Please grant it in Settings › Plugins › OiGitToolBox.",
            )
            .to_string(),
            Self::Failed(msg) => msg.clone(),
        }
    }
}

/// 在指定仓库根目录下执行 `git` 子命令；通过 `-C <repo_root>` 精确作用于多模块/子仓库。
pub fn run_git_in_repo(project: &Project, repo_root: &str, args: &[&str]) -> Result<String, GitCliError> {
    let mut full_args = Vec::with_capacity(args.len() + 2);
    if !repo_root.is_empty() {
        full_args.push("-C".to_string());
        full_args.push(repo_root.to_string());
    }
    full_args.extend(args.iter().map(|s| (*s).to_string()));

    let out = project.run_process("git", &full_args, None).map_err(|err| match err {
        Error::Denied(_) => GitCliError::PermissionDenied,
        other => GitCliError::Failed(other.to_string()),
    })?;

    if out.status == Some(0) {
        Ok(out.stdout)
    } else {
        let stderr = out.stderr.trim();
        let stdout = out.stdout.trim();
        let detail = if !stderr.is_empty() {
            stderr.to_string()
        } else if !stdout.is_empty() {
            stdout.to_string()
        } else {
            format!("git exited with status {:?}", out.status)
        };
        Err(GitCliError::Failed(detail))
    }
}

/// 读取当前 `HEAD` 指向的 Tag 列表；若无 `process:git` 权限则返回 `None` 以便静默省略。
pub fn head_tags_if_permitted(project: &Project, repo_root: &str) -> Option<Vec<String>> {
    let stdout = run_git_in_repo(project, repo_root, &["tag", "--points-at", "HEAD"]).ok()?;
    let tags: Vec<String> = stdout
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    Some(tags)
}

/// 向用户弹窗提示需要授予指定权限或错误详情。
pub fn notify_git_cli_error(err: &GitCliError, zh: bool) {
    let level = match err {
        GitCliError::PermissionDenied => NotificationLevel::Warning,
        GitCliError::Failed(_) => NotificationLevel::Error,
    };
    host::notify(level, "OiGitToolBox", &err.to_user_message(zh));
}
