# OiGitToolBox

专为 **OpenIDEA**（`v0.1.55+`，API `^1.18`）打造的 Git 全能效率增强插件，由日出来电（[suncall.net](https://suncall.net)）出品。

## 核心能力

- **行级 Inline Blame 与 Hover 详情卡**：行尾实时显示作者、时间与 Commit 摘要，支持自定义配色、空白行隐藏、大文件保护与 Issue 超链接。
- **Blame 详情与提交对比**：按 `Shift+Alt+B`（macOS `Shift+Option+B`）复制 Commit Hash、查看本次 Commit 修改文件 Diff 或跳转远程仓库。
- **Code Vision 变更提示**：可选在类/方法上方展示缓存的最近变更时间与 Issue 编号。
- **Project View 与状态栏装饰**：项目树与底部状态栏展示分支名、领先/落后提交数、未提交变更数（`N Δ` / `∅`）、HEAD Tag 与快捷操作菜单。
- **后台 Auto Fetch 与落后提醒**：支持 1~480 分钟定时静默拉取、启动宽限期、仓库/Remote 排除，并在当前分支落后远端时主动提醒。
- **Commit 校验与辅助插入**：支持提交前正则与 Issue 引用校验、内置 40+ Gitmoji 选择器、以及一键插入分支与 Issue 引用。
- **分支与标签管理**：最近分支切换（`Shift+Alt+G`）、过期/常规合并/Squash/Cherry-pick 分支清理、按需推送当前分支标签。
- **多平台远程链接与 PR 提醒**：支持 GitHub、GitLab、Bitbucket、Gitee、Azure Repos、AWS CodeCommit 及自建域名双向跳转，首次 Push 分支弹出创建 PR 快捷通知。
- **关闭项目安全提醒**：关闭项目时自动提醒未提交文件或未推送提交。
