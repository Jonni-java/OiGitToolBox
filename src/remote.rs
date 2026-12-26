//! 多代码托管平台远程链接解析、反向导航及首次 Push 创建 PR 提醒。

use std::collections::{HashMap, HashSet};

use openidea_plugin::{
    host, Error, FileKind, Invocation, NotificationAction, NotificationLevel, PickItem, Position, Project,
    Range, RepositoryInfo,
};

use crate::config::{tr, Config, CustomHostingMapping, HostingPlatform};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteRepo {
    pub platform: HostingPlatform,
    pub base_web_url: String,
    pub host: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalTarget {
    pub absolute_path: String,
    pub line_1based: u32,
}

/// 根据主机名和自定义映射识别代码托管平台。
pub fn detect_platform(host_name: &str, custom: &[CustomHostingMapping]) -> Option<HostingPlatform> {
    resolve_hosting(host_name, custom).map(|(platform, _)| platform)
}

/// 识别托管平台，并返回浏览器可访问的网页域名。
///
/// GitID 等多账号工具会把 remote 写成 `git@gitid-github-3ae4be6b:owner/repo.git` 这类
/// `~/.ssh/config` Host 别名：别名不含 `.`，浏览器无法访问，必须映射回平台官方域名，
/// 否则「在远程仓库打开」会因识别失败而没有任何效果。
pub fn resolve_hosting(
    host_name: &str,
    custom: &[CustomHostingMapping],
) -> Option<(HostingPlatform, String)> {
    let lower = host_name.trim().to_ascii_lowercase();
    for mapping in custom {
        if mapping.host.trim().eq_ignore_ascii_case(&lower)
            && let Some(platform) = HostingPlatform::from_str(&mapping.platform)
        {
            return Some((platform, lower));
        }
    }
    if lower == "github.com" || lower.ends_with(".github.com") {
        return Some((HostingPlatform::GitHub, "github.com".into()));
    }
    if lower == "gitlab.com" {
        return Some((HostingPlatform::GitLab, lower));
    }
    if lower == "bitbucket.org" {
        return Some((HostingPlatform::Bitbucket, lower));
    }
    if lower == "gitee.com" || lower.ends_with(".gitee.com") {
        return Some((HostingPlatform::Gitee, "gitee.com".into()));
    }
    if lower == "gitcode.com" || lower.ends_with(".gitcode.com") {
        return Some((HostingPlatform::GitCode, "gitcode.com".into()));
    }
    if lower == "gitcode.net" {
        return Some((HostingPlatform::GitCode, lower));
    }
    if lower == "dev.azure.com" || lower.ends_with(".visualstudio.com") || lower == "ssh.dev.azure.com" {
        return Some((HostingPlatform::Azure, lower));
    }
    if lower.starts_with("git-codecommit.") && lower.ends_with(".amazonaws.com") {
        return Some((HostingPlatform::CodeCommit, lower));
    }
    if lower.contains("gitlab") && lower.contains('.') {
        // 自建 GitLab（git.gitlab.company.com 等）保留原域名
        return Some((HostingPlatform::GitLab, lower));
    }
    if lower.contains('.') {
        return None;
    }
    // 不含 `.` 的 SSH Host 别名：按关键字映射到平台官方域名
    const ALIASES: &[(&str, HostingPlatform, &str)] = &[
        ("github", HostingPlatform::GitHub, "github.com"),
        ("gitee", HostingPlatform::Gitee, "gitee.com"),
        ("gitcode", HostingPlatform::GitCode, "gitcode.com"),
        ("gitlab", HostingPlatform::GitLab, "gitlab.com"),
        ("bitbucket", HostingPlatform::Bitbucket, "bitbucket.org"),
    ];
    ALIASES
        .iter()
        .find(|(keyword, _, _)| lower.contains(keyword))
        .map(|(_, platform, web_host)| (*platform, (*web_host).to_string()))
}

/// 把 Git 路径或引用按 UTF-8 字节编码。保留层级分隔符，文件名中的字面 % 必须编码。
fn encode_path(path: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/') {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push(HEX[(byte >> 4) as usize] as char);
            encoded.push(HEX[(byte & 15) as usize] as char);
        }
    }
    encoded
}

/// 只解码一层转义，遇到无效的十六进制或 UTF-8 时不猜测本地路径。
fn decode_path(encoded: &str) -> Option<String> {
    let mut bytes = encoded.bytes();
    let mut decoded = Vec::with_capacity(encoded.len());
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            decoded.push((high * 16 + low) as u8);
        } else {
            decoded.push(byte);
        }
    }
    String::from_utf8(decoded).ok()
}

/// 解析 Git Remote URL（HTTPS / SSH / SCP 语法）为规范化托管仓库描述。
pub fn parse_remote_url(raw: &str, custom: &[CustomHostingMapping]) -> Option<RemoteRepo> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }

    let (scheme_https, host_with_port, raw_path) = if let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
    {
        let (host_part, path_part) = rest.split_once('/')?;
        let host = host_part.split('@').next_back().unwrap_or(host_part);
        (trimmed.starts_with("https://"), host, path_part)
    } else if let Some(rest) = trimmed.strip_prefix("ssh://") {
        let (host_part, path_part) = rest.split_once('/')?;
        let host = host_part.split('@').next_back().unwrap_or(host_part);
        (true, host, path_part)
    } else if let Some((user_host, path_part)) = trimmed.split_once(':') {
        let host = user_host.split('@').next_back().unwrap_or(user_host);
        (true, host, path_part)
    } else {
        return None;
    };

    let is_web = trimmed.starts_with("https://") || trimmed.starts_with("http://");
    let (hostname, port) = match host_with_port.split_once(':') {
        Some((host, port)) => (host, Some(port.parse::<u16>().ok()?)),
        None => (host_with_port, None),
    };
    let (platform, mut web_host) = resolve_hosting(hostname, custom)?;
    // SSH 的连接端口只对 Git 有效，HTTP(S) 的端口则是网页和 API 地址的一部分。
    if is_web && let Some(port) = port {
        web_host.push_str(&format!(":{port}"));
    }
    let host_only = web_host.as_str();
    let raw_path = if is_web {
        raw_path.split(['?', '#']).next()?
    } else {
        raw_path
    };
    let raw_path = raw_path.trim_start_matches('/').trim_end_matches(".git");
    // 仓库 URL 本身可能已经转义，统一为一次编码后再与文件路径拼接。
    let cleaned_path = encode_path(&decode_path(raw_path).unwrap_or_else(|| raw_path.to_string()));
    if cleaned_path.is_empty() {
        return None;
    }

    // AWS CodeCommit SSH/HTTPS URL 转为控制台 URL
    if platform == HostingPlatform::CodeCommit {
        let region = host_only
            .strip_prefix("git-codecommit.")
            .and_then(|s| s.split('.').next())
            .unwrap_or("us-east-1");
        let repo_name = cleaned_path.rsplit('/').next().unwrap_or(&cleaned_path);
        let base_web_url = format!(
            "https://{region}.console.aws.amazon.com/codesuite/codecommit/repositories/{repo_name}"
        );
        return Some(RemoteRepo {
            platform,
            base_web_url,
            host: host_only.to_string(),
            path: repo_name.to_string(),
        });
    }

    // Azure DevOps SSH URL: git@ssh.dev.azure.com:v3/{org}/{project}/{repo}
    if platform == HostingPlatform::Azure && host_only.eq_ignore_ascii_case("ssh.dev.azure.com") {
        let parts: Vec<&str> = cleaned_path.split('/').collect();
        if parts.len() >= 4 && parts[0] == "v3" {
            let org = parts[1];
            let proj = parts[2];
            let repo = parts[3];
            let web_path = format!("{org}/{proj}/_git/{repo}");
            return Some(RemoteRepo {
                platform,
                base_web_url: format!("https://dev.azure.com/{web_path}"),
                host: "dev.azure.com".into(),
                path: web_path,
            });
        }
    }

    let scheme = if scheme_https { "https" } else { "http" };
    let base_web_url = format!("{scheme}://{host_only}/{cleaned_path}");
    Some(RemoteRepo {
        platform,
        base_web_url,
        host: host_only.to_string(),
        path: cleaned_path,
    })
}

impl RemoteRepo {
    pub fn repo_url(&self) -> String {
        match self.platform {
            HostingPlatform::CodeCommit => format!("{}/browse", self.base_web_url),
            _ => self.base_web_url.clone(),
        }
    }

    /// 生成远程 Commit 详情 URL。
    pub fn commit_url(&self, commit: &str) -> String {
        let commit = encode_path(commit);
        match self.platform {
            HostingPlatform::GitHub | HostingPlatform::Gitee | HostingPlatform::GitCode => {
                format!("{}/commit/{commit}", self.base_web_url)
            }
            HostingPlatform::GitLab => format!("{}/-/commit/{commit}", self.base_web_url),
            HostingPlatform::Bitbucket | HostingPlatform::BitbucketServer => {
                format!("{}/commits/{commit}", self.base_web_url)
            }
            HostingPlatform::Azure => format!("{}/commit/{commit}", self.base_web_url),
            HostingPlatform::CodeCommit => format!("{}/commit/{commit}", self.base_web_url),
        }
    }

    /// 生成远程文件与行号选区 URL（行号为 1-based）。
    pub fn file_url(
        &self,
        git_ref: &str,
        rel_path: &str,
        lines: Option<(u32, u32)>,
    ) -> String {
        let rel = encode_path(rel_path.trim_start_matches('/'));
        if rel.is_empty() {
            return self.repo_url();
        }
        let git_ref = encode_path(git_ref);
        match self.platform {
            HostingPlatform::GitHub | HostingPlatform::Gitee | HostingPlatform::GitCode => {
                let mut url = format!("{}/blob/{git_ref}/{rel}", self.base_web_url);
                if let Some((start, end)) = lines {
                    if start == end {
                        url.push_str(&format!("#L{start}"));
                    } else {
                        url.push_str(&format!("#L{start}-L{end}"));
                    }
                }
                url
            }
            HostingPlatform::GitLab => {
                let mut url = format!("{}/-/blob/{git_ref}/{rel}", self.base_web_url);
                if let Some((start, end)) = lines {
                    if start == end {
                        url.push_str(&format!("#L{start}"));
                    } else {
                        url.push_str(&format!("#L{start}-{end}"));
                    }
                }
                url
            }
            HostingPlatform::Bitbucket => {
                let mut url = format!("{}/src/{git_ref}/{rel}", self.base_web_url);
                if let Some((start, end)) = lines {
                    if start == end {
                        url.push_str(&format!("#lines-{start}"));
                    } else {
                        url.push_str(&format!("#lines-{start}:{end}"));
                    }
                }
                url
            }
            HostingPlatform::BitbucketServer => {
                let mut url = format!("{}/browse/{rel}?at={git_ref}", self.base_web_url);
                if let Some((start, end)) = lines {
                    if start == end {
                        url.push_str(&format!("#{start}"));
                    } else {
                        url.push_str(&format!("#{start}-{end}"));
                    }
                }
                url
            }
            HostingPlatform::Azure => {
                let mut url = format!(
                    "{}?path=/{rel}&version=GB{git_ref}",
                    self.base_web_url
                );
                if let Some((start, end)) = lines {
                    url.push_str(&format!("&line={start}&lineEnd={end}&lineStartColumn=1&lineEndColumn=1"));
                }
                url
            }
            HostingPlatform::CodeCommit => {
                format!("{}/browse/refs/heads/{git_ref}/--/{rel}", self.base_web_url)
            }
        }
    }

    /// 生成首次 Push 后的 Create Pull Request / Merge Request 链接。
    pub fn create_pr_url(&self, branch: &str) -> String {
        let branch = encode_path(branch);
        match self.platform {
            HostingPlatform::GitHub => format!("{}/compare/{branch}?expand=1", self.base_web_url),
            HostingPlatform::GitLab => {
                format!(
                    "{}/-/merge_requests/new?merge_request[source_branch]={branch}",
                    self.base_web_url
                )
            }
            HostingPlatform::Gitee => format!("{}/pull/new/{branch}", self.base_web_url),
            HostingPlatform::GitCode => format!("{}/merge_requests/new", self.base_web_url),
            HostingPlatform::Bitbucket => {
                format!("{}/pull-requests/new?source={branch}", self.base_web_url)
            }
            HostingPlatform::BitbucketServer => {
                format!("{}/pull-requests?create&sourceBranch={branch}", self.base_web_url)
            }
            HostingPlatform::Azure => {
                format!("{}/pullrequestcreate?sourceRef={branch}", self.base_web_url)
            }
            HostingPlatform::CodeCommit => format!("{}/pull-requests/new", self.base_web_url),
        }
    }

    /// 平台展示名，用于弹框远端切换与多远端选择列表。
    pub fn platform_label(&self) -> &'static str {
        match self.platform {
            HostingPlatform::GitHub => "GitHub",
            HostingPlatform::GitLab => "GitLab",
            HostingPlatform::Bitbucket | HostingPlatform::BitbucketServer => "Bitbucket",
            HostingPlatform::Gitee => "Gitee",
            HostingPlatform::GitCode => "GitCode",
            HostingPlatform::Azure => "Azure Repos",
            HostingPlatform::CodeCommit => "AWS CodeCommit",
        }
    }

    /// `#123` 风格 Issue 的链接模板（`$1` 为编号）；不使用 `#数字` 编号的平台返回 `None`。
    pub fn issue_url_template(&self) -> Option<String> {
        match self.platform {
            HostingPlatform::GitHub
            | HostingPlatform::Gitee
            | HostingPlatform::GitCode
            | HostingPlatform::Bitbucket => Some(format!("{}/issues/$1", self.base_web_url)),
            HostingPlatform::GitLab => Some(format!("{}/-/issues/$1", self.base_web_url)),
            _ => None,
        }
    }

    /// 公开 Issue 查询接口；用于在弹框内展示 Issue 标题与状态。
    pub fn issue_api_url(&self, number: u64) -> Option<String> {
        match self.platform {
            HostingPlatform::GitHub => {
                Some(format!("https://api.github.com/repos/{}/issues/{number}", self.path))
            }
            HostingPlatform::Gitee => {
                Some(format!("https://gitee.com/api/v5/repos/{}/issues/{number}", self.path))
            }
            HostingPlatform::GitCode => Some(format!(
                "https://api.gitcode.com/api/v5/repos/{}/issues/{number}",
                self.path
            )),
            HostingPlatform::GitLab => {
                let (scheme, _) = self.base_web_url.split_once("://")?;
                Some(format!(
                    "{scheme}://{}/api/v4/projects/{}/issues/{number}",
                    self.host,
                    self.path.replace('/', "%2F")
                ))
            }
            _ => None,
        }
    }
}

/// 从仓库所有 Remote 中优先选取 `origin`（否则取首个支持的托管平台）。
pub fn resolve_primary_remote(
    remotes: &[(String, String)],
    custom: &[CustomHostingMapping],
) -> Option<RemoteRepo> {
    resolve_all_remotes(remotes, custom).into_iter().next().map(|(_, repo)| repo)
}

/// 解析全部受支持的 Remote：`origin` 排第一，其余保持 Git 配置顺序，并按网页地址去重。
pub fn resolve_all_remotes(
    remotes: &[(String, String)],
    custom: &[CustomHostingMapping],
) -> Vec<(String, RemoteRepo)> {
    let mut parsed: Vec<(String, RemoteRepo)> = remotes
        .iter()
        .filter_map(|(name, url)| parse_remote_url(url, custom).map(|repo| (name.clone(), repo)))
        .collect();
    parsed.sort_by_key(|(name, _)| if name == "origin" { 0 } else { 1 });

    let mut seen_urls = HashSet::new();
    parsed.retain(|(_, repo)| seen_urls.insert(repo.base_web_url.to_ascii_lowercase()));
    parsed
}

/// 直接跳转浏览器时选择远端：只有一个或存在 `origin` 时直接使用，否则弹出平台选择列表。
pub fn choose_remote(
    remotes: Vec<(String, RemoteRepo)>,
    zh: bool,
) -> Result<Option<RemoteRepo>, Error> {
    if remotes.len() <= 1 || remotes[0].0 == "origin" {
        return Ok(remotes.into_iter().next().map(|(_, repo)| repo));
    }
    let items: Vec<PickItem> = remotes
        .iter()
        .enumerate()
        .map(|(idx, (name, repo))| {
            let label = if name.eq_ignore_ascii_case(repo.platform_label()) {
                repo.platform_label().to_string()
            } else {
                format!("{} ({name})", repo.platform_label())
            };
            PickItem::new(&idx.to_string(), &label).description(&repo.base_web_url)
        })
        .collect();
    let Some(chosen) = host::pick(tr(zh, "选择要打开的远程仓库", "Select Remote Repository"), &items)? else {
        return Ok(None);
    };
    let idx = chosen.parse::<usize>().unwrap_or(0);
    Ok(remotes.into_iter().nth(idx).map(|(_, repo)| repo))
}

/// 解析来自浏览器剪贴板的代码文件链接，映射到当前打开的本地仓库文件与行号。
pub fn parse_browser_file_link(
    raw_url: &str,
    repos: &[RepositoryInfo],
    custom: &[CustomHostingMapping],
) -> Option<LocalTarget> {
    let trimmed = raw_url.trim();
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return None;
    }

    let (without_frag, fragment) = match trimmed.split_once('#') {
        Some((left, right)) => (left, Some(right)),
        None => (trimmed, None),
    };
    let (without_query, query) = match without_frag.split_once('?') {
        Some((left, right)) => (left, Some(right)),
        None => (without_frag, None),
    };

    let mut best = None;
    let mut matched_len = 0;
    for repo in repos {
        for (_, remote) in resolve_all_remotes(&repo.remotes, custom) {
            let base = &remote.base_web_url;
            let Some(rest) = without_query.strip_prefix(base) else {
                continue;
            };
            if base.len() <= matched_len || (!rest.is_empty() && !rest.starts_with('/')) {
                continue;
            }
            let Some(path) = extract_rel_path(remote.platform, rest, query, repo) else {
                continue;
            };
            // 只允许仓库内的相对路径。解码后再次检查，避免错误跳到其他目录。
            if path.contains(['\0', '\\'])
                || path.split('/').any(|part| matches!(part, "" | "." | ".."))
            {
                continue;
            }
            let root = repo.root.trim_end_matches('/');
            best = Some(LocalTarget {
                absolute_path: format!("{root}/{path}"),
                line_1based: extract_line_number(fragment, query).unwrap_or(1),
            });
            matched_len = base.len();
        }
    }
    best
}

/// 按平台路由分离引用与路径。先处理查询和片段分隔符，再解码其中的路径值。
fn extract_rel_path(
    platform: HostingPlatform,
    after_repo: &str,
    query: Option<&str>,
    repo: &RepositoryInfo,
) -> Option<String> {
    let trimmed = after_repo.trim_start_matches('/');
    let with_ref = match platform {
        HostingPlatform::GitHub
        | HostingPlatform::Gitee
        | HostingPlatform::GitCode
        | HostingPlatform::GitLab => {
            let route = if platform == HostingPlatform::GitLab {
                trimmed.strip_prefix("-/").unwrap_or(trimmed)
            } else {
                trimmed
            };
            route
                .strip_prefix("blob/")
                .or_else(|| route.strip_prefix("tree/"))?
        }
        HostingPlatform::Bitbucket => trimmed.strip_prefix("src/")?,
        HostingPlatform::BitbucketServer => return decode_path(trimmed.strip_prefix("browse/")?),
        HostingPlatform::Azure => {
            let path = query?
                .split('&')
                .find_map(|pair| pair.strip_prefix("path="))?;
            let path = decode_path(&path.replace('+', " "))?;
            return Some(path.strip_prefix('/').unwrap_or(&path).to_owned());
        }
        HostingPlatform::CodeCommit => {
            let (_, path) = trimmed
                .strip_prefix("browse/refs/heads/")?
                .split_once("/--/")?;
            return decode_path(path);
        }
    };
    // Git 分支也可包含斜杠。优先取本仓库匹配的最长引用，其他链接沿用单段引用规则。
    let decoded = decode_path(with_ref)?;
    let upstream = repo
        .upstream
        .as_deref()
        .and_then(|s| s.split_once('/').map(|(_, name)| name));
    let known = [repo.branch.as_deref(), repo.commit.as_deref(), upstream];
    if let Some(path) = known
        .into_iter()
        .flatten()
        .filter_map(|name| decoded.strip_prefix(name)?.strip_prefix('/'))
        .min_by_key(|path| path.len())
    {
        return Some(path.to_owned());
    }
    let (reference, path) = with_ref.split_once('/')?;
    if reference.is_empty() {
        return None;
    }
    decode_path(path)
}

fn extract_line_number(fragment: Option<&str>, query: Option<&str>) -> Option<u32> {
    if let Some(frag) = fragment {
        let digits: String = frag
            .trim_start_matches("lines-")
            .trim_start_matches('L')
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(line) = digits.parse::<u32>()
            && line > 0
        {
            return Some(line);
        }
    }
    if let Some(q) = query {
        for pair in q.split('&') {
            if let Some(val) = pair.strip_prefix("line=")
                && let Ok(line) = val.parse::<u32>()
                && line > 0
            {
                return Some(line);
            }
        }
    }
    None
}

/// 一次命令只解析一次目标，远程链接和本地预览必须指向同一文件或目录。
pub struct FileRemoteTarget {
    pub absolute_path: String,
    pub is_directory: bool,
    pub repo_root: String,
    pub relative_path: String,
    pub git_ref: String,
    pub line_range: Option<(u32, u32)>,
    pub remotes: Vec<(String, RemoteRepo)>,
}

impl FileRemoteTarget {
    /// 为指定远端生成目标链接，目录使用平台的目录路由且不携带行号。
    pub fn file_url(&self, repo: &RemoteRepo) -> String {
        if self.is_directory && !self.relative_path.is_empty() {
            let tree = match repo.platform {
                HostingPlatform::GitHub | HostingPlatform::Gitee | HostingPlatform::GitCode => {
                    "tree"
                }
                HostingPlatform::GitLab => "-/tree",
                _ => return repo.file_url(&self.git_ref, &self.relative_path, None),
            };
            return format!(
                "{}/{tree}/{}/{}",
                repo.base_web_url,
                encode_path(&self.git_ref),
                encode_path(&self.relative_path)
            );
        }
        repo.file_url(&self.git_ref, &self.relative_path, self.line_range)
    }
}

/// 优先解析项目树选择，其次使用编辑器或状态栏的最近位置 `fallback`。
/// 无可用仓库时通知用户并返回 `None`，宿主查询失败时返回原始错误。
pub fn resolve_file_remote_target(
    ctx: &Invocation,
    cfg: &Config,
    fallback: Option<(String, u32)>,
    zh: bool,
) -> Result<Option<FileRemoteTarget>, Error> {
    let Some(project) = ctx.project() else {
        host::notify(
            NotificationLevel::Warning,
            "OiGitToolBox",
            tr(zh, "当前没有打开的项目", "No open project"),
        );
        return Ok(None);
    };

    let (target_path, line_range) = resolve_target_path_and_lines(ctx, fallback);
    let Some(path) = target_path else {
        host::notify(
            NotificationLevel::Warning,
            "OiGitToolBox",
            tr(zh, "未找到目标文件或目录", "No target file or directory found"),
        );
        return Ok(None);
    };

    let Some(repo_info) = project.vcs_repository_at(&path)? else {
        host::notify(
            NotificationLevel::Info,
            "OiGitToolBox",
            tr(zh, "当前路径不在 Git 仓库中", "Target path is not inside a Git repository"),
        );
        return Ok(None);
    };

    let remotes = resolve_all_remotes(&repo_info.remotes, &cfg.custom_hosting_mappings);
    if remotes.is_empty() {
        host::notify(
            NotificationLevel::Warning,
            "OiGitToolBox",
            tr(
                zh,
                "未识别到受支持的远程仓库平台，可在设置中配置自定义域名映射",
                "Unsupported remote hosting platform. You can add a custom domain mapping in Settings.",
            ),
        );
        return Ok(None);
    }

    // 编辑器和状态栏已有行号，不必再查询文件元数据。
    let is_directory = repo_info.relative_path.is_empty()
        || (line_range.is_none() && project.stat(&path)?.kind == FileKind::Directory);
    let git_ref = repo_info
        .branch
        .clone()
        .or_else(|| repo_info.commit.clone())
        .unwrap_or_else(|| "HEAD".into());
    Ok(Some(FileRemoteTarget {
        absolute_path: path,
        is_directory,
        repo_root: repo_info.root,
        relative_path: repo_info.relative_path,
        git_ref,
        line_range,
        remotes,
    }))
}

/// 命令：`open-in-remote`（浏览器模式）或 `copy-remote-link`。
pub fn handle_file_remote_command(
    ctx: &Invocation,
    cfg: &Config,
    copy_only: bool,
    zh: bool,
    fallback: Option<(String, u32)>,
) -> Result<(), Error> {
    let Some(target) = resolve_file_remote_target(ctx, cfg, fallback, zh)? else {
        return Ok(());
    };
    let remotes = target.remotes.clone();
    let Some(remote) = choose_remote(remotes, zh)? else {
        return Ok(());
    };
    let url = target.file_url(&remote);

    if copy_only {
        match host::copy_to_clipboard(&url) {
            Ok(()) => host::notify(
                NotificationLevel::Info,
                "OiGitToolBox",
                &format!(
                    "{}: {url}",
                    tr(zh, "已复制远程链接", "Copied remote URL")
                ),
            ),
            Err(Error::Denied(_)) => {
                let _ = host::input(
                    tr(
                        zh,
                        "未授予 `clipboard` 权限，请手动复制链接：",
                        "Optional capability `clipboard` not granted; copy URL manually:",
                    ),
                    Some(&url),
                );
            }
            Err(err) => return Err(err),
        }
    } else {
        host::open_url(&url)?;
    }

    Ok(())
}

/// 命令：`navigate-from-clipboard`（从剪贴板链接定位到本地文件）。
pub fn navigate_from_clipboard(ctx: &Invocation, cfg: &Config, zh: bool) -> Result<(), Error> {
    let url = match host::read_clipboard() {
        Ok(content) => match content.text {
            Some(t) if !t.trim().is_empty() => t,
            _ => {
                host::notify(
                    NotificationLevel::Info,
                    "OiGitToolBox",
                    tr(zh, "剪贴板中没有文本链接", "Clipboard does not contain a URL"),
                );
                return Ok(());
            }
        },
        Err(Error::Denied(_)) => {
            // 优雅降级：改用输入框让用户手动粘贴
            let Some(entered) = host::input(
                tr(
                    zh,
                    "未授予 `clipboard.read` 权限，请粘贴远程仓库文件链接：",
                    "Optional capability `clipboard.read` not granted; paste remote file URL:",
                ),
                None,
            )? else {
                return Ok(());
            };
            entered
        }
        Err(err) => return Err(err),
    };

    let Some(project) = ctx.project() else {
        return Ok(());
    };
    let repos = collect_project_repositories(&project);
    let Some(target) = parse_browser_file_link(&url, &repos, &cfg.custom_hosting_mappings) else {
        host::notify(
            NotificationLevel::Warning,
            "OiGitToolBox",
            tr(
                zh,
                "未能将链接匹配到当前项目的任意 Git 仓库文件",
                "Could not match URL to any Git repository in this project",
            ),
        );
        return Ok(());
    };

    let line0 = target.line_1based.saturating_sub(1);
    if host::open_location(&target.absolute_path, line0, 0).is_err() {
        host::open_editor(
            &target.absolute_path,
            Some(Range::new(Position::new(line0, 0), Position::new(line0, 0))),
        )?;
    }
    Ok(())
}

/// 跟踪各仓库分支的 `upstream` 状态：当某分支首次出现 upstream（首次 Push）时弹出创建 PR 通知。
#[derive(Default)]
pub struct PrTracker {
    /// repo_root -> (branch, has_upstream)
    seen: HashMap<String, (String, bool)>,
}

impl PrTracker {
    pub fn observe_status(&mut self, project: &Project, cfg: &Config, zh: bool) {
        if !cfg.enabled || !cfg.create_pr_notification_enabled {
            return;
        }
        let Ok(Some(status)) = project.vcs_status() else {
            return;
        };
        let Some(branch) = status.branch.clone() else {
            return;
        };
        let has_upstream = status.upstream.is_some();

        let should_notify = match self.seen.get(&status.root) {
            Some((prev_branch, prev_up)) => prev_branch == &branch && !*prev_up && has_upstream,
            None => false,
        };
        self.seen.insert(status.root.clone(), (branch.clone(), has_upstream));

        if !should_notify {
            return;
        }
        let Ok(remotes) = project.vcs_remotes() else {
            return;
        };
        let Some(remote) = resolve_primary_remote(&remotes, &cfg.custom_hosting_mappings) else {
            return;
        };
        let pr_url = remote.create_pr_url(&branch);
        let title = tr(zh, "已检测到首次推送分支", "First push detected for branch");
        let body = if zh {
            format!("分支 `{branch}` 已推送到远端，点击下方按钮创建 Pull / Merge Request。")
        } else {
            format!("Branch `{branch}` was pushed to remote. Create a Pull / Merge Request?")
        };
        let action = NotificationAction::new(
            tr(zh, "打开创建 PR 页面", "Create Pull Request"),
            "open-pr-url",
        )
        .argument(&pr_url);
        let _ = project.notify(NotificationLevel::Info, title, &body, &[action]);
    }
}

pub fn collect_project_repositories(project: &Project) -> Vec<RepositoryInfo> {
    let mut repos = Vec::new();
    if let Ok(roots) = project.vcs_roots() {
        for root in roots {
            if let Ok(Some(info)) = project.vcs_repository_at(&root) {
                repos.push(info);
            }
        }
    }
    if repos.is_empty()
        && let Ok(root) = project.root()
        && let Ok(Some(info)) = project.vcs_repository_at(&root)
    {
        repos.push(info);
    }
    repos
}

/// 返回目标绝对路径与可选的 1-based 行范围。项目树对文件本身操作，不继承编辑器选区。
fn resolve_target_path_and_lines(
    ctx: &Invocation,
    fallback: Option<(String, u32)>,
) -> (Option<String>, Option<(u32, u32)>) {
    if let Some(selected) = ctx.selected_paths().into_iter().next() {
        return (Some(selected), None);
    }
    if let Some(editor) = ctx.editor() {
        let path = editor.path();
        let lines = editor.selections().ok().and_then(|sels| {
            let first = sels.first()?;
            let start = first.start.line + 1;
            let end = if first.end.line > first.start.line && first.end.character == 0 {
                first.end.line
            } else {
                first.end.line + 1
            };
            Some((start, end.max(start)))
        });
        return (Some(path), lines);
    }
    // 状态栏菜单点击时编辑器可能已失去焦点，回退到最近一次的光标位置
    if let Some((path, line0)) = fallback {
        return (Some(path), Some((line0 + 1, line0 + 1)));
    }
    if let Some(project) = ctx.project()
        && let Ok(root) = project.root()
    {
        return (Some(root), None);
    }
    (None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_supported_platforms_and_custom_mappings() {
        let custom = vec![CustomHostingMapping {
            host: "git.internal.corp".into(),
            platform: "gitlab".into(),
        }];

        let gh = parse_remote_url("git@github.com:suncall/OiGitToolBox.git", &custom).unwrap();
        assert_eq!(gh.platform, HostingPlatform::GitHub);
        assert_eq!(
            gh.file_url("main", "src/lib.rs", Some((10, 20))),
            "https://github.com/suncall/OiGitToolBox/blob/main/src/lib.rs#L10-L20"
        );
        assert_eq!(
            gh.create_pr_url("feat/blame"),
            "https://github.com/suncall/OiGitToolBox/compare/feat/blame?expand=1"
        );

        let gl = parse_remote_url("https://git.internal.corp/team/sub/app.git", &custom).unwrap();
        assert_eq!(gl.platform, HostingPlatform::GitLab);
        assert_eq!(
            gl.commit_url("abcdef1"),
            "https://git.internal.corp/team/sub/app/-/commit/abcdef1"
        );

        let gitee = parse_remote_url("https://gitee.com/jonniyang/oi-gittoolbox.git", &custom).unwrap();
        assert_eq!(gitee.platform, HostingPlatform::Gitee);
        assert_eq!(
            gitee.file_url("main", "plugin.toml", Some((5, 5))),
            "https://gitee.com/jonniyang/oi-gittoolbox/blob/main/plugin.toml#L5"
        );

        let bb = parse_remote_url("git@bitbucket.org:acme/repo.git", &custom).unwrap();
        assert_eq!(
            bb.file_url("main", "a.txt", Some((3, 8))),
            "https://bitbucket.org/acme/repo/src/main/a.txt#lines-3:8"
        );

        let az = parse_remote_url("https://dev.azure.com/org/proj/_git/repo", &custom).unwrap();
        assert_eq!(az.platform, HostingPlatform::Azure);
        assert!(az.file_url("main", "README.md", Some((2, 2))).contains("path=/README.md"));

        let aws = parse_remote_url(
            "https://git-codecommit.ap-southeast-1.amazonaws.com/v1/repos/my-repo",
            &custom,
        )
        .unwrap();
        assert_eq!(aws.platform, HostingPlatform::CodeCommit);
        assert!(aws.commit_url("1234").contains("ap-southeast-1.console.aws.amazon.com"));
    }

    #[test]
    fn resolves_gitid_ssh_aliases_and_gitcode_to_public_hosts() {
        let gh = parse_remote_url("git@gitid-github-3ae4be6b:Jonni-java/OiGitToolBox.git", &[]).unwrap();
        assert_eq!(gh.platform, HostingPlatform::GitHub);
        assert_eq!(gh.base_web_url, "https://github.com/Jonni-java/OiGitToolBox");

        let gitee = parse_remote_url("git@gitid-gitee-f9cb949a:jonniyang/OiGitToolBox.git", &[]).unwrap();
        assert_eq!(gitee.base_web_url, "https://gitee.com/jonniyang/OiGitToolBox");

        let gc = parse_remote_url("git@gitid-gitcode-ed11dcd1:J_onni/OiGitToolBox.git", &[]).unwrap();
        assert_eq!(gc.platform, HostingPlatform::GitCode);
        assert_eq!(
            gc.file_url("main", "src/lib.rs", Some((16, 16))),
            "https://gitcode.com/J_onni/OiGitToolBox/blob/main/src/lib.rs#L16"
        );
        assert_eq!(gc.issue_url_template().unwrap(), "https://gitcode.com/J_onni/OiGitToolBox/issues/$1");

        let direct = parse_remote_url("https://gitcode.com/J_onni/OiGitToolBox.git", &[]).unwrap();
        assert_eq!(direct.platform, HostingPlatform::GitCode);

        // 无关别名与未知域名仍然不识别
        assert!(parse_remote_url("git@my-server:team/app.git", &[]).is_none());
        assert!(parse_remote_url("git@git.example.com:team/app.git", &[]).is_none());
    }

    #[test]
    fn deduplicates_remotes_pointing_to_same_web_url_with_origin_first() {
        let raw = vec![
            ("GitCode".into(), "git@gitid-gitcode-ed11dcd1:J_onni/SunCall.git".into()),
            ("GitHub".into(), "git@gitid-github-3ae4be6b:Jonni-java/SunCall.git".into()),
            ("Gitee".into(), "git@gitid-gitee-f9cb949a:jonniyang/SunCall.git".into()),
            ("gitcode".into(), "git@gitid-gitcode-ed11dcd1:J_onni/SunCall.git".into()),
            ("gitea".into(), "git@gitid-gitee-f9cb949a:jonniyang/SunCall.git".into()),
            ("origin".into(), "git@gitid-gitee-f9cb949a:jonniyang/SunCall.git".into()),
        ];
        let deduped = resolve_all_remotes(&raw, &[]);
        assert_eq!(deduped.len(), 3);
        assert_eq!(deduped[0].0, "origin");
        assert_eq!(deduped[0].1.platform, HostingPlatform::Gitee);
        assert_eq!(deduped[1].0, "GitCode");
        assert_eq!(deduped[2].0, "GitHub");
    }

    #[test]
    fn resolves_browser_links_back_to_local_files() {
        let repos = vec![RepositoryInfo {
            root: "/workspace/app".into(),
            relative_path: String::new(),
            branch: Some("main".into()),
            commit: None,
            upstream: None,
            ahead: 0,
            remotes: vec![("origin".into(), "git@github.com:acme/app.git".into())],
        }];
        let target = parse_browser_file_link(
            "https://github.com/acme/app/blob/main/src/main.rs#L42-L50",
            &repos,
            &[],
        )
        .unwrap();
        assert_eq!(target.absolute_path, "/workspace/app/src/main.rs");
        assert_eq!(target.line_1based, 42);
    }

    /// 将带端口的副远端、分支和特殊文件名一起往返，确保路径只编码、解码各一次。
    #[test]
    fn remote_urls_round_trip_special_paths_on_all_remotes() {
        let source = "https://gitlab.example.test:8443/team/a%20b.git";
        let remote = parse_remote_url(source, &[]).unwrap();
        assert_eq!(
            remote.base_web_url,
            "https://gitlab.example.test:8443/team/a%20b"
        );
        assert_eq!(
            remote.issue_api_url(42).as_deref(),
            Some("https://gitlab.example.test:8443/api/v4/projects/team%2Fa%20b/issues/42")
        );
        let repos = [RepositoryInfo {
            root: "/workspace/app".into(),
            relative_path: String::new(),
            branch: Some("feat/login#2".into()),
            commit: None,
            upstream: None,
            ahead: 0,
            remotes: vec![
                ("origin".into(), "git@github.com:acme/app.git".into()),
                ("backup".into(), source.into()),
            ],
        }];
        let path = "C# 入门/docs?old&in+100%20ok.md";
        let url = remote.file_url("feat/login#2", path, Some((2, 4)));
        assert_eq!(
            url,
            "https://gitlab.example.test:8443/team/a%20b/-/blob/feat/login%232/C%23%20%E5%85%A5%E9%97%A8/docs%3Fold%26in%2B100%2520ok.md#L2-4"
        );
        for input in [url.clone(), url.replace("feat/login", "feat%2Flogin")] {
            let target = parse_browser_file_link(&input, &repos, &[]).unwrap();
            assert_eq!(target.absolute_path, format!("/workspace/app/{path}"));
            assert_eq!(target.line_1based, 2);
        }
        for invalid in ["%2E%2E/out", "a/%00b", "%FF", "a/%GG"] {
            let input = format!("https://github.com/acme/app/blob/main/{invalid}");
            assert!(parse_browser_file_link(&input, &repos, &[]).is_none());
        }
        let ssh = parse_remote_url("ssh://git@gitlab.example.test:2222/team/app.git", &[]).unwrap();
        assert_eq!(ssh.repo_url(), "https://gitlab.example.test/team/app");
    }
}
