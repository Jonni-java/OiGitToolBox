# OiGitToolBox 使用说明

> 日出来电（SunCall）出品 · 官网：[suncall.net](https://suncall.net) · 许可：Apache-2.0

[English](README.md)

OiGitToolBox 是专为 **OpenIDEA** 打造的 Git 全能效率增强插件（对标 IntelliJ IDEA 的 GitToolBox），兼容 OpenIDEA `v0.1.55` 及以上全部版本（API `^1.18`）。

## 核心功能一览

1. **行级 Inline Blame 与 Hover 详情**
   - 在光标所在行行尾展示作者、时间与 Commit 摘要，支持大文件阈值保护、空白行隐藏、作者/日期多种格式及自定义前景色/背景色。
   - 鼠标悬停呈现 Markdown 详情卡（自动识别并超链接 Issue 编号，附带远程 Commit 跳转链接）。
   - 支持快捷键 `Shift+Alt+B`（macOS `Shift+Option+B`）查看 Blame 详情菜单：复制 Hash、查看本次提交修改文件与 Diff、在浏览器打开提交或当前行。
   - 可选开启 **Code Vision**，在类、结构体、函数上方展示最近修改时间与 Issue 编号。
2. **Project View 与底部状态栏增强**
   - 在项目文件树仓库节点旁显示：`当前分支 · ↑领先 ↓落后 · 未提交数 Δ / ∅ · 🏷 HEAD Tag`。
   - 底部状态栏双组件：Git 状态 + 快捷操作下拉菜单、当前行 Blame 速览。
3. **后台定时 Auto Fetch 与 Behind Tracker**
   - 按 1~480 分钟周期在后台静默执行 Fetch，支持启动宽限期、按仓库路径排除、按 Remote 名称排除；分支落后远端时自动弹出提醒。
4. **Commit 规范校验与增强插入**
   - 原生 `CommitChecks` 支持自定义正则校验与强制 Issue 引用检查。
   - Commit 消息栏快捷按钮支持插入 40+ 标准 Gitmoji（Unicode / Markdown 格式）以及从当前分支提取 Issue 引用 / 分支名。
5. **分支清理与标签按需推送**（基于可选 `process:git` 权限）
   - 最近分支快速切换器（`Shift+Alt+G`）。
   - 过期与已合并分支清理：支持常规合并、Squash 合并、Cherry-pick 合并与超期未活跃分支检测及白名单保护。
   - 勾选推送当前分支关联的指定 Git Tags。
6. **多平台远程链接与首推 PR 提醒**
   - 原生支持 GitHub、GitLab、Bitbucket（Cloud/Server）、Gitee、Azure Repos、AWS CodeCommit 及自建域名映射。
   - 支持正向打开/复制文件、选区行号、Commit 链接；支持从剪贴板链接反向定位本地文件与行号；首次 Push 新分支自动提示创建 PR。
7. **关闭项目未提交/未推送提醒**
   - 关闭项目时检测工作区未提交修改或待推送提交并提醒，防止遗漏。

## 构建与测试

```sh
docker build -t oi-gittoolbox .
docker run --rm -v "$PWD":/build -w /build oi-gittoolbox cargo test
docker run --rm -v "$PWD":/build -w /build oi-gittoolbox cargo build --release --target wasm32-wasip2
```
