# 发布运维入口

本目录记录公告发布、强制更新和签名密钥维护流程。安装包发布流程更新于 2026-12-27。此目录不是 Codex 的全局记忆文件。

## 安装包发行渠道

每次完整版本按 [GitHub、CNB 和 Gitee 发布流程](05-CNB国内发行.md) 操作。先备好国内完整包，再公开 GitHub 最新版，最后记录 Gitee 同步任务。

经用户明确授权发布后，将同一份完整安装包发布到 GitHub 和国内主源 CNB，继续发起 Gitee 备用同步。CNB 仓库为 chincika/lifeafter-graphics-launcher，标签 vX.Y.Z，附件 LifeAfterLauncher-Setup-X.Y.Z.exe。保持 GitHub 与 Gitee 的版本、校验文件可用。CNB 仅提供安装包下载，客户端不携带发布令牌。未获授权时仅本地打包，不推送发行版或热更新。

## 文件索引

- [热修复发布与 4.0.0 及后续安装版接收检查](04-热修复发布.md)是每次发布热修复和新增安装版前的必查项。

- `01-公告发布.md`：编辑、签名、上传和验证公告。
- `02-强制更新.md`：安全构建号、最低版本策略、发行文件替换顺序。
- `03-私钥与安全.md`：私钥位置、备份、恢复、遗失及泄露处理。
- `notice-template.json`：编辑模板，不能直接上传；sequence 必须按远端现状递增。
- `generated/`：本地生成和下载审计文件，已被 Git 忽略。
- `private/`：若使用，仅用于本地机密，已被 Git 忽略。当前未将私钥复制到项目。

## 当前部署快照

项目目录：`C:\Users\Admin\Documents\一键启动\v2.4.0-system-core-fix`。

仓库：`chincika/lifeafter-graphics-launcher`。

程序发行：v2.6.1，现代版内部安全构建号 3；经典版 v1.9.1。

公告数据 Release：`launcher-notices`，附件名必须为 `notices.json`。该 Release 标记为预发布，不得设置为 Latest。

已部署策略：sequence=2，minimumVersion=2.6.1，minimumBuild=3，公告列表为空。2026-10-30 从与本机客户端缓存一致的原签名备份恢复了被删除的公告 Release；原备份位于 `desktop-app/release/security-build3/notices.json`，文件 SHA-256 为 `F88E7E6EF7A4D5CC18E32342F37D278BE29E8793800DB17E9748E547638F5806`。以上只是快照，每次操作先读取远端。

现代版每次启动检查公告和安全策略，运行中每一分钟检查；原构建号 2 的客户端仍按旧六小时周期检查，重启可立即检查。没有强制更新入口的更早程序无法追溯控制。

发行更新说明约定：`加入安全更新，修复已知问题`。

## 简单分流

只发文本公告：使用 01，无需重发 EXE。

强制安装程序：使用 02，先准备并验证目标 EXE，再发布签名策略。

私钥不存在或签名异常：先查看 03，不要重新生成密钥尝试解决。
