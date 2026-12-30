# V5 正式安装版本索引签名（仅 CDN/Gitee 元数据降级）

GitHub 官方 API 可用时它仍是权威。GitHub 不通时，V5 可以核验同项目固定的 Gitee 镜像索引 `launcher-components/releases-v5.json`；不能信任 Gitee 自报的任意名称/摘要。版本索引使用原有**组件** Ed25519 公钥签验，公告密钥不能替代组件密钥；不是热更新组件列表，也不允许用它提升当前程序的安全构建号。

本工具只在本地准备、验签，不读取生产私钥、不向网站发布、不改旧V4。仅已有审核、合法分发许可及正式发布授权的**完整安装包**可以签发。便携预览/ZIP/任意路径均不是合法索引目标。

## 操作

1. 以准确版本例如 `5.0.1` 准备真实最终安装器 `LifeAfterLauncher-Setup-5.0.1.exe`，保存在隔离发行目录。
2. 创建 `index-spec.json`，四字段如下（时间值需要现场换成 UTC UNIX 秒，下面仅演示格式，不能直接用于正式签发）。

```json
{"version":"5.0.1","notes":"本次修改说明","publishedAt":1798524000,"expiresAt":1799128800}
```

- 正式版本必须为 5.x.y（不能 preview/构建后缀）；签发者工具要求标准十进制，无前导零。
- notes 可空，UTF8 最高8192字节；有效期限不超过14天，未来发布时间最多5分钟，过期时间须严格大于当前时间。索引需定期重新签发，过期时**不能用旧索引兜底**。
- size 为真实 1024–512MiB，SHA256 对真实安装器完整读取。可选最后一个参数为期望最低版本，例如 `5.0.1`，避免工具为低于预期的版本出包。

```text
node release-index-v5.cjs prepare index-spec.json LifeAfterLauncher-Setup-5.0.1.exe NEW_WORK 5.0.1
```

3. 将 `NEW_WORK/payload.bin` 原始字节与摘要交给受控组件密钥签名人；Ed25519 **原始消息**签名生成 64 字节 detached.sig。无需把私钥传给本工具。签发之前确保 GitHub 正式版本与目标 Gitee 正式安装资源已以授权发行流程完整对账。
4. 验签、检查实际安装包、生成唯一 `releases-v5.json`：

```text
node release-index-v5.cjs seal NEW_WORK detached.sig LifeAfterLauncher-Setup-5.0.1.exe NEW_BUNDLE 5.0.1
node release-index-v5.cjs verify NEW_BUNDLE/releases-v5.json LifeAfterLauncher-Setup-5.0.1.exe 5.0.1
```

5. **只有正式发行批准后**，在专用发布流程中确保安装器已在同一版本的 Gitee 正式 release 下可取，下载回读并比对签名中的 SHA256 / 长度，再单独用原有 `launcher-components` 预发布标签承载 `releases-v5.json`；同名索引只能在更高或同一当前最新版的安全签发、完整读回后更换。不要与 `components-v5.json` 或 `updater-v5.json` 混为一体，不改 V4 旧频道、公告或整包安装路径；不要设数据标签为 Latest。若发布暂时失败应仍以权威 GitHub 为准，而不是降低版本或跳过验签。

工具只生成签名索引附件，并不主动操作 GH/Gitee。现有热更新脚本有其独立清单协议，不负责发布这个索引。真正上线前须复核该固定 URL 的平台大小限制、认证及回读、以及客户端独立再次验签行为。
    
## 自测

```text
node release-index-v5.test.cjs E:\qa\isolated-temp
```

使用独立内存临时签名（不保存私钥），覆盖授权密钥不符、篡改、过期/时钟容差、错误版本/文件名/大小/摘要/notes/字段、真实 Setup 字节核查与已装版本限制。夹具 PE 只验证文件格式与完整性、不执行安装程序，不意味着上线验证成功。
