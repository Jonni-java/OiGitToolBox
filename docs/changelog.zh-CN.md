## 0.1.0

- 首发 **OiGitToolBox**（兼容 OpenIDEA `v0.1.55+`，插件 API `^1.18`）。
- 新增行级 Inline Blame（支持仅当前行、提交块首行 0ms 预铺、全行 0ms 预铺三种模式）、多级缓存与 Markdown 悬停详情、提交 Diff 对比、Code Vision 变更提示。
- 新增 Project View 仓库状态装饰、底部状态栏双组件与向上衍生 `line-blame` 菜单（单选切换并持久化保存模式 + 一键提交快捷操作）、精简 `git-status` 菜单、关闭项目未提交/未推送提醒。
- 新增后台定时 Auto Fetch（支持仓库/Remote 排除与启动宽限期）及分支落后通知。
- 新增 Commit Message 规范校验、Gitmoji 选择器、分支与 Issue 引用插入。
- 新增最近分支快速切换、过期/已合并分支清理（常规/Squash/Cherry-pick）、按需推送指定标签、多托管平台双向远程链接与首次推送 PR 提醒。
