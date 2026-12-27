# 安装包发布流程

自 4.1.0 起，每次经授权的正式安装版发布都要覆盖 GitHub、CNB 和 Gitee。GitHub 保存源码、版本信息和完整包，CNB 提供国内首选完整包，Gitee 提供备用分卷。公告、强制更新策略和组件热更新仍按各自的流程单独授权发布。

## 网络设置

发布时保留系统代理和当前进程的代理环境变量。GitHub 的 Git、CLI、API、附件上传和发布回读均通过代理连接，CNB 上传也不主动绕过代理。仅在明确进行直连下载测试时，允许给独立测试进程或单个下载请求配置直连。不要把测试配置带入发布进程或修改全局代理设置。

## 准备与上传

1. 核对远端主分支、新标签和已有发行，保留已有提交。设置程序版本，更新锁文件、更新日志和 README 的 CNB 下载链接。执行 [发布前检查](02-强制更新.md) 和 [热更新接收检查](04-热修复发布.md)。只构建一次正式安装包，生成 SHA256SUMS.txt。
2. 使用同一标签 `vX.Y.Z`、版本标题、说明和文件 `LifeAfterLauncher-Setup-X.Y.Z.exe`。推送源码和标签，创建 GitHub Release 草稿并上传安装包、SHA256SUMS.txt。比对 GitHub 返回的整包 digest 与本地发行摘要。CNB 草稿可提前准备，保持非公开直至附件就绪。
3. CNB 仓库为 `chincika/lifeafter-graphics-launcher`，发行基址为 `https://api.cnb.cool/chincika/lifeafter-graphics-launcher/-/releases`。使用本机用户加密保存的发布令牌，仅请求仓库与发行读写接口。避免在日志、命令行参数、Git、安装包中输出令牌、预签名链接或确认链接。不绑定付费服务，不使用仓库删除权限。
4. 按 [CNB OpenAPI](https://api.cnb.cool/) 查询已有标签及草稿。新标签用 POST 创建草稿，指定 tag_name、target_commitish 为 CNB 的 main 分支、name、body、draft=true、prerelease=false。记录返回的发行 ID，按字符串保存以避免精度丢失。
5. 向 `/{发行ID}/asset-upload-url` POST 文件名 asset_name、字节数 size 和 overwrite=false。向返回的 HTTPS upload_url 用 PUT 上传原始文件，类型为 application/octet-stream，不转发 API 令牌。确认 verify_url 属于 api.cnb.cool 且与当前仓库及发行 ID 匹配后，带发行凭据 POST 该地址。回读附件名和大小，不能把 PUT 成功视为附件已发布。

## 上线与异常处理

1. 对 CNB 草稿 PATCH 设置 draft=false、prerelease=false、make_latest="true"。回读最新标签和附件，匿名检查 `https://cnb.cool/chincika/lifeafter-graphics-launcher/-/releases/download/vX.Y.Z/LifeAfterLauncher-Setup-X.Y.Z.exe`。用 HEAD 或限量 Range 检查下载入口与总大小，不重复下载安装包。
2. 公开 GitHub Release 并设为 Latest，回读版本及附件摘要。4.1.0 的 CNB 下载仍依赖 GitHub 或 Gitee 提供版本和校验信息。
3. GitHub 发布事件触发 sync-gitee-release.yml。记录本次运行链接。未触发时手动指定同一标签派发一次。无需等待同步结束，不重复下载验证。分别报告各平台实际状态。
4. 遇到超时先查已有发行、附件和运行记录，按缺失步骤恢复。附件不匹配时暂停公开，保留既有版本，不自动覆盖、删除、移动标签或重复发版。GitHub 已公开时优先恢复缺失的国内镜像并告知用户。
