# OiGitToolBox 使用帮助

> 日出来电（SunCall）出品 · 官网：[suncall.net](https://suncall.net)

OiGitToolBox 是专为 **OpenIDEA** 打造的 Git 全能效率增强插件（对标 IntelliJ IDEA 的 GitToolBox），集成了行级 Inline Blame、Markdown Hover 详情、Code Vision 变更提示、Project View 与底部状态栏衍生菜单、后台定时 Auto Fetch、Behind 落后追踪、Commit 规范校验与 Gitmoji 插入、过期分支清理、按需推送标签、多平台远程链接双向跳转及关闭项目未提交/未推送提醒等全套工作流能力。

- 出品：日出来电（SunCall）
- 官网：[suncall.net](https://suncall.net)
- 源码：[github.com/Jonni-java/OiGitToolBox](https://github.com/Jonni-java/OiGitToolBox)
- 国内镜像 Gitee：[gitee.com/jonniyang/OiGitToolBox](https://gitee.com/jonniyang/OiGitToolBox.git)
- 国内镜像 GitCode：[gitcode.com/J_onni/OiGitToolBox](https://gitcode.com/J_onni/OiGitToolBox.git)
- 许可：Apache-2.0
- 当前版本：0.2.0
- 兼容要求：OpenIDEA `v0.1.56` 及以上（插件 API `^1.19`）
- 平台：仅 OpenIDEA，不支持 JetBrains IDEA

## 一、这个插件解决什么问题

日常在 IDE 中开发和排查历史提交时，往往需要在多个面板和浏览器标签页之间反复切换：想知道某行代码是谁什么时候改的、顺便点开对应的 Issue 或 PR；想在后台自动保持远端追踪更新、分支落后时及时提醒；想在提交前强制校验 Commit Message、一键插入 Gitmoji 与分支单号；想清理已 Squash/Cherry-pick 合并的过期分支、或是把网页里的 GitHub/GitLab/Gitee 行链接直接跳回本地编辑器。

OiGitToolBox 把这些高频 Git 能力原生整合进 OpenIDEA 编辑器、Project View、提交面板与底部状态栏，且大部分状态展示与辅助检查开箱即用。

## 二、功能一览

### 2.1 行级 Inline Blame、Hover 详情与 Code Vision

- **三种行尾显示模式（支持状态栏直选切换并持久化）**：
  - `commit-blocks` 在打开文件时预先显示每段连续提交的首行记录。
  - `all-lines` 在打开文件时预先显示每个非空行的记录。
  - `current-line`（**仅当前行**）：仅跟随光标所在行展示，保持页面清爽。
  - 支持从底部状态栏一键 **关闭行尾 Blame**（仅隐藏行内注释，保留状态栏速览）。
- **个性化格式与配色**：支持作者格式（全名 / 仅名 / 仅姓 / 首字母缩写）、时间格式（相对时间 / ISO 日期 / 完整时间 / 隐藏）、摘要开关、空白行隐藏、超大文件行数阈值保护以及自定义前景色/背景色（`#rrggbb` / `#rrggbbaa`）。
- **Markdown Hover 详情卡**：鼠标悬停在 Blame 行上即可展示完整提交主题、正文、短 Hash、作者邮箱与相对/绝对时间，自动把匹配 `Issue` 规则的编号渲染为可点击超链接，并附带「在远程仓库查看此 Commit」链接。
- **Code Vision 变更提示**：可选开启 Inlay Hints，基于已缓存 Blame 数据在类、结构体、函数上方显示最近修改时间与 Issue 引用。

### 2.2 Project View 与底部状态栏双组件

- **Project View 仓库树装饰**：在项目树仓库根目录节点旁展示 `分支名 · ↑领先 ↓落后 · 未提交数 Δ / ∅ · 🏷 HEAD Tag`，支持 `arrows` / `compact` / `verbose` 三种样式。
- **底部右侧 `line-blame` 衍生菜单**：常驻显示当前行作者、时间与当前 Blame 模式（如 `👤 Alice · 2天前 · 提交块 0ms`），点击后**从底部向上衍生**原生弹出菜单：
  - 上半区：单选切换并持久化 Blame 模式（`提交块首行` / `全行预铺` / `仅当前行` / `关闭行尾 Blame`）；
  - 下半区：当前行已提交时直接一键 **复制 Commit Hash**、**查看提交变更文件与 Diff**、**在远程仓库打开此 Commit / 当前行**。
- **底部 `git-status` 精简菜单**：显示当前分支、Ahead/Behind 与未提交文件数，点击向上弹出快捷菜单：立即 Fetch、暂停/恢复自动 Fetch、检查待处理变更、切换最近分支、清理过期分支、推送标签、打开/复制远程链接与剪贴板反向跳转。

### 2.3 后台定时 Auto Fetch 与 Behind 提醒

- 按 1~480 分钟周期在后台静默执行 Fetch，支持 **启动宽限期**（默认 30 秒）、**排除指定仓库根目录**、**排除指定 Remote 名称**。
- 手动和自动 Fetch 均需 `vcs.write`。设置了远端排除项时还需 `process:git` 才能逐个拉取允许的远端。缺少权限或全部远端被排除时会跳过，不记录成功时间。
- 持续追踪当前分支落后远端提交数，当 `behind` 增长时自动弹出通知，并附带一键刷新按钮。

### 2.4 Commit 规范校验、Gitmoji 与分支/Issue 引用插入

- **提交前校验（`CommitChecks`）**：支持自定义 Commit Message 正则表达式、失败提示语与「强制要求至少一个 Issue 引用」。
- **提交面板快捷插入**：在 Commit 输入栏菜单提供 **插入 Gitmoji**（内置 40+ 标准开发 Gitmoji，支持 Unicode / Markdown 两种格式）与 **插入分支/Issue 引用**（自动从当前分支名提取 Issue 编号）。
- **Issue 匹配规则管理**：支持配置多条 `{ 正则, URL 模板 }`，Settings 页面自带 `Test Issue Rules` 一键测试按钮。

### 2.5 最近分支切换、过期分支清理与标签按需推送

- **最近分支切换器**：按访问时间倒序持久化记录最近使用过的本地分支，按下快捷键即刻切换。
- **过期与已合并分支清理**：支持检测 **常规合并**、**Squash 合并**、**Cherry-pick 合并** 以及 **超期未活跃分支**（可配置天数、基准分支与保护正则如 `^main$`/`^release/.*`），多选确认后执行删除。
- **按需推送指定标签**：筛选当前分支已包含的 Git Tag，多选并指定目标 Remote 进行推送。

### 2.6 多平台远程链接、剪贴板反向跳转与首推 PR 提醒

- **7 大平台及自定义映射**：原生支持 **GitHub**、**GitLab**（含自建）、**Bitbucket**（Cloud & Server）、**Gitee**、**Azure Repos**、**AWS CodeCommit**，支持自定义域名与平台映射。
- **双向跳转**：正向打开或复制文件/行号/选区/Commit 的网页链接；复制他人发来的代码网页链接后执行「从剪贴板链接跳转本地」，自动定位项目文件并滚动到指定行。
- **First Push Create PR 提醒**：首次将本地新分支推送到远端建立上游追踪时，自动弹出「打开创建 PR 页面」快捷通知。

### 2.7 安全检查

- 关闭项目时自动基于状态追踪检测是否仍有未提交修改或未推送提交，防止遗漏。

## 三、安装

三种方式任选：

1. **插件市场**：Settings › Plugins › Marketplace，搜索 **OiGitToolBox** 安装，按提示授予所需权限。
2. **包文件**：Settings › Plugins 的齿轮菜单 → Install Plugin from Package File…，选择 `suncall.oi.gittoolbox-0.2.0.oiplugin`。
3. **本地目录**：Settings › Plugins 的齿轮菜单 → Install Plugin from Disk…，选择包含 `plugin.toml` 的工程目录（未签名目录包会给出提示）。

要求 OpenIDEA `v0.1.56` 及以上（插件 API `^1.19`）。

## 四、使用方法

### 4.1 快捷键

| 功能 | Windows / Linux | macOS | Find Action 命令名 |
|---|---|---|---|
| 查看当前行 Blame 详情 | `Shift+Alt+Q` | `Shift+Option+Q` | `Show Line Blame Details` |
| 切换最近使用的分支 | `Shift+Alt+G` | `Shift+Option+G` | `Switch Recent Branch` |
| 在远程仓库打开当前文件/行 | `Shift+Alt+O` | `Shift+Option+O` | `Open in Remote Repository` |

**从旧版升级**　0.2.0 将 Blame 详情的默认键从 `Shift+Alt+B` 改为 `Shift+Alt+Q`，让 OiCamelCase 可以用 B 反向转换。使用默认键的用户无需设置。若曾手动把 B 绑定给 Blame，请在 **设置 › 按键映射** 中搜索 `OiGitToolBox`，仅移除「查看当前行 Blame 详情」的 B 绑定并添加 Q。若不需要保留该命令的其他自定义键，也可右键选择「重置快捷键」。macOS 上用 Option 代替 Alt。

内置键位和个人绑定优先。若快捷键已被占用，可在按键映射中另选组合，或通过查找操作（macOS `⌘⇧A` / Windows & Linux `Ctrl+Shift+A`）执行全部 21 个命令。

### 4.2 界面入口

- **底部状态栏右侧**：
  - 点击 `👤 作者 · 时间 · 模式`（`line-blame`）向上衍生模式切换与当前行操作菜单；
  - 点击 `⎇ 分支 ↑↓ · Δ`（`git-status`）向上衍生 Fetch、分支清理、标签推送与远端链接菜单。
- **编辑器右键 › OiGitToolBox** 可查看当前行 Blame 详情、查看提交变更、打开远程链接或复制链接。查看 Blame 详情需要有活跃的文本编辑器。
- **项目树右键 › OiGitToolBox** 可打开或复制所选文件或目录的远程链接，也可立即执行 Fetch。文件链接指向整个文件，不带编辑器行号。
- **Commit 消息栏菜单**：插入 Gitmoji、插入分支 / Issue 引用。
- **Tools 主菜单**：切换最近分支、分支清理、推送标签、立即 Fetch、剪贴板跳转本地、检查未提交/未推送变更、显隐 Inline Blame。

### 4.3 整体设置面板

打开 **Settings › Plugins › OiGitToolBox**（支持 **Global 全局** 与 **This project 当前项目** 两层配置），共 5 个子页面：

| 子页面 | 主要配置项 |
|---|---|
| **General** | 插件总开关、Project View 显示项与样式、状态栏双组件开关、关闭项目提醒 |
| **Blame & Code Vision** | 行尾 Blame 开关与默认显示模式、空白行隐藏、大文件阈值、作者/日期格式、前/背景色、Code Vision |
| **Auto Fetch & Behind** | 自动 Fetch 开关/间隔/启动宽限期、排除仓库/Remote 列表、Behind 落后提醒 |
| **Commit & Issue** | Commit Message 正则与 Issue 校验、Gitmoji 格式、Issue 规则列表及 `Test Issue Rules` 测试按钮 |
| **Branches & Remotes** | 最近分支上限、分支清理天数/基准分支/保护规则、首推 PR 提醒、自定义托管平台域名映射 |

> 说明：通过底部状态栏菜单切换的 Blame 模式会持久化保存在本地；仅当你在 Settings 页显式修改 `Inline blame display mode` 或 `Show inline blame in editor` 时，Settings 变更才会覆盖菜单选择。

## 五、权限与安全说明

| 能力 | 级别 | 风险 | 用途与未授权降级行为 |
|---|---|---|---|
| `project.read` / `editor.read` / `vcs.read` / `events` / `storage` | 必需 | Low | 读取项目/编辑器位置、VCS 状态与 Blame 信息、响应事件及持久化偏好 |
| `vcs.write` | 可选 | Medium | 后台定时 Fetch 与手动立即 Fetch；未授权时自动跳过并给出引导提示 |
| `clipboard` / `clipboard.read` | 可选 | Medium | 复制/读取远程链接与 Hash；未授权时弹窗展示可手动复制的文本 |
| `process:git` | 可选 | High | 按远端过滤 Fetch、分支切换与清理、Tag 推送、HEAD Tag 展示及提交文件 Diff 使用本机 Git |
| `net:ask` | 可选 | Medium | 点击预览中的 Issue 时按需申请连接对应平台，拒绝后可在浏览器打开当前远端链接 |

## 六、已知限制

- 仅适用于 OpenIDEA，不能用于 JetBrains IDEA。
- `current-line` 随光标切换，行尾显示受宿主事件调度和绘制影响，可能滞后数百毫秒。预铺模式在文件打开时生成记录，菜单中的 `0ms` 表示切行无需重新生成已显示的记录。
- 超过配置阈值（默认 5,000 行）的大文件会自动跳过行尾 Inline Blame 渲染，避免大文件卡顿；单个预铺文件装饰上限为 10,000 条。
- 请从 **Settings › Plugins › OiGitToolBox** 进入设置页。底部状态栏暂未提供设置入口。

## 七、常见问题

| 现象 | 处理方式 |
|---|---|
| 市场里搜不到 | 确认 IDE 满足 `^1.19`（`v0.1.56+`）；市场索引存在同步延迟，可在 Plugins 齿轮菜单点 **Rescan Plugins** |
| 单行 Blame 跟随有延迟 | 在底部 `line-blame` 菜单选择 **提交块首行** 或 **全行预铺**，可在切行前看到相应记录 |
| 切分支/删分支/推标签提示缺少权限 | 在 **Settings › Plugins › OiGitToolBox** 的权限页按需开启 `process:git`（及 Fetch 所需的 `vcs.write`） |
| 剪贴板链接跳转提示未命中本地文件 | 确认链接对应的远程仓库地址与本地当前项目配置的 Remote 匹配，或检查路径是否在当前打开项目内 |
| 更新本地目录包后没生效 | `Install Plugin from Disk…` 安装的包需要重新选目录覆盖安装；link 开发方式执行 Find Action 的 **Reload Plugins** |

日志入口：**Help › Show Log in Finder / Explorer / Files**，插件日志带 `suncall.oi.gittoolbox` 前缀。

## 八、反馈与许可

- 问题与建议：[github.com/Jonni-java/OiGitToolBox/issues](https://github.com/Jonni-java/OiGitToolBox/issues)
- 作者网站：[suncall.net](https://suncall.net)
- 本项目以 Apache-2.0 协议开源，详见仓库根目录的 `LICENSE`
