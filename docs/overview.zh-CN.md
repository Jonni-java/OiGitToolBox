# OiGitToolBox

专为 **OpenIDEA**（`v0.1.56+`，API `^1.19`）打造的 Git 全能效率增强插件（对标 JetBrains IDEA 的 GitToolBox）。

- **右键菜单** 在编辑器或项目树中右键选择 **OiGitToolBox**。编辑器链接保留行号或选区，项目树链接指向所选文件或目录。
- **行级 Inline Blame 与 Hover 详情卡**：支持仅当前行（`current-line`）、提交块首行 0ms 预铺（`commit-blocks`）、全行 0ms 预铺（`all-lines`）三种模式，支持自定义配色、空白行隐藏、大文件保护与自动 `#123` / 自定义规则 Issue 超链接。
- **底部衍生 Blame 菜单与提交对比**：底部 `line-blame` 按钮常驻展示当前模式，点击向上衍生菜单直接单选切换并持久化模式，或一键复制 Hash、查看提交修改 Diff、跳转远程仓库；同时支持 `Shift+Alt+B`（macOS `Shift+Option+B`）。
- **Code Vision 变更提示**：可选在类/方法上方展示缓存的最近变更时间与 Issue 编号。
- **Project View 与状态栏装饰**：项目树与底部状态栏展示分支名、领先/落后提交数、未提交变更数（`N Δ` / `∅`）、HEAD Tag，左侧 `git-status` 菜单聚焦同步、分支与远端链接。
- **后台 Auto Fetch 与落后提醒**支持 1~480 分钟定时拉取、启动宽限期和排除指定仓库或远端。Fetch 需要 `vcs.write`，按远端排除还需要 `process:git`。缺少所需权限时跳过拉取。
- **Commit 校验与辅助插入**：支持提交前正则与 Issue 引用校验、内置 40+ Gitmoji 选择器、以及一键插入分支与 Issue 引用。
- **分支与标签管理**：最近分支切换（`Shift+Alt+G`）、过期/常规合并/Squash/Cherry-pick 分支清理、按需推送当前分支标签。
- **多平台远程链接、内置预览弹框与 PR 提醒**：内置支持 GitHub、GitLab、Bitbucket、Gitee、GitCode、Azure Repos、AWS CodeCommit 及自建域名双向跳转（`Shift+Alt+O`），自动识别并归一化 GitID 等多账号 SSH 别名、按网页地址自动去重；点击默认在 **IDE 内置远程与提交预览弹框**中展示（支持多远端切换、代码高亮、双栏 Diff 及通过可选 `net:ask` 权限拉取公开 `#123` Issue，也可在设置中切回直接跳转浏览器），首次 Push 分支弹出创建 PR 快捷通知。
- **关闭项目安全提醒**：关闭项目时自动提醒未提交文件或未推送提交。

**作者网站**：SunCall（日出来电）— [suncall.net](https://suncall.net)

**已知限制**：仅适用于 OpenIDEA，不可用于 JetBrains IDEA；超过配置阈值的超大文件自动跳过行内 Blame 渲染；单行跟随模式受宿主光标节流约束，切换至 `commit-blocks` 或 `all-lines` 可实现 0ms 无感切行。
