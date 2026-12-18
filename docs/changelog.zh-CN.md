## 0.1.1

- 新增 **IDE 内置远程与提交预览弹框**（`remote-preview`）：点击「在远程仓库打开此 Commit / 打开当前行」默认在 OpenIDEA 内部展开预览卡片，支持多远端平台切换、代码上下文高亮、一键复制/跳转浏览器、查看变更文件双栏 Diff，并在点击 `#数字` Issue 时通过可选 `net:ask` 权限内嵌拉取公开 Issue 详情（可在设置页切回直接跳转浏览器）。
- 新增内置 **GitCode（gitcode.com）** 支持，并自动识别及归一化 GitID 等工具生成的 SSH Host 别名（`gitid-github-*`、`gitid-gitee-*`、`gitid-gitcode-*` 等），彻底解决「在远程仓库打开无反应」问题。
- 修复文件编辑改动后 `settled=false/true` 短路导致底部 Blame 状态栏菜单卡死只剩上半区的 Bug；未提交修改行保留 Diff 与远程打开快捷项；修复状态栏触发命令失焦静默问题。
- 悬停 Markdown 详情卡片自动为 GitHub/Gitee/GitCode/GitLab 等仓库生成 `#123` 可点击 Issue 链接（无需先手动填写 `issueRules`）。

## 0.1.0

- 首发 **OiGitToolBox**（兼容 OpenIDEA `v0.1.55+`，插件 API `^1.18`）。
- 新增行级 Inline Blame（支持仅当前行、提交块首行 0ms 预铺、全行 0ms 预铺三种模式）、多级缓存与 Markdown 悬停详情、提交 Diff 对比、Code Vision 变更提示。
- 新增 Project View 仓库状态装饰、底部状态栏双组件与向上衍生 `line-blame` 菜单（单选切换并持久化保存模式 + 一键提交快捷操作）、精简 `git-status` 菜单、关闭项目未提交/未推送提醒。
- 新增后台定时 Auto Fetch（支持仓库/Remote 排除与启动宽限期）及分支落后通知。
- 新增 Commit Message 规范校验、Gitmoji 选择器、分支与 Issue 引用插入。
- 新增最近分支快速切换、过期/已合并分支清理（常规/Squash/Cherry-pick）、按需推送指定标签、多托管平台双向远程链接与首次推送 PR 提醒。
