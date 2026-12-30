# 明日之后启动器 V5：签名组件发布（候选 12，离线操作手册）

**目前是开发候选，不自动发布。本目录不含生产私钥或线上凭据。** 热修复不需要运行整包安装器，也不改变设置中的正式应用版本。运行时包含原生后端、原生桌面逻辑；改动其中任一逻辑时传该版本对应的单个 runtime PE。独立 updater PE、LAN 前端文件和数据有各自通道。这里的“增量”按变化的文件/组件计算，**不是**往正在运行进程注入代码，也不是修改 EXE 的字节差分。要改变产品版本、安装布局/引导层须走正式安装器。实际生效和失败恢复以客户端运行验收为准。

## 不破坏 V4
同一 `launcher-components` 预发布标签，V4.1 固定读取 `components.json`、`updater.json`；V5 候选 12 起读取 **`components-v5.json`、`updater-v5.json`**。旧 V4 先对整张签名清单逐项校验，再按版本筛选，不能给它推包含 V5 文件的混合清单。V5 11 以前的试用版不能原地理解新 PE 协议，首次采用 12 需走普通安装包路径。启动器版本更新、公告签名与组件签名相互独立；不要用公告密钥对组件签名。

数据格式沿用 `native-win32-v5/native-v5-data-1`。新 PE 使用 `native-win32-v5-hf12/native-v5-pe-1`、`abi=win64-1`、精确正式版本，AMD64、非 DLL。签名覆盖包括角色、版本、revision、安全构建、大小、SHA-256、受限 URL 的整个原始 payload。包头逻辑提供产品/角色/版本检查，不替代签名、源码审查或真实健康探针。

| profile | component id | 可提交的逻辑文件 |
|---|---|---|
| components | native-runtime | launcher-runtime.exe（1 KiB–64 MiB） |
| components | backend | network-policy.json（≤4 KiB） |
| components | renderer | app-icon.png、installed-background.png、support-coffee.png、cover.png、lifeafter-logo.png、app.ico、remote-index.html、remote-app.js、remote-styles.css |
| updater | native-updater | launcher-updater.exe（1 KiB–64 MiB） |
| updater | updater | download-policy.json（≤4 KiB） |

cover.png 与 installed-background.png 每张≤8 MiB；其余 PNG ≤2 MiB、ICO ≤1 MiB、每个 LAN 网页文件≤512 KiB。未签名任意 DLL、旧 FPS 接管补丁、任意脚本或游戏目录目标不在允许范围。**同一组件的 files 表示本修订的完整覆盖集合**，未列出的资源将恢复内置；为了让旧覆盖保持生效，应一并列出。工具根据 SHA-256 仅将变化的文件加入上传差量；要保留上一版组件而不改其中任何文件，在 changes 里省略整个组件即可。

## 三步制包（Node 22+，内置模块）
1. 工作区、待签载荷和资产放在专用的 E 盘目录，切勿改写正式 EXE 或现有工作目录。先从已审核源码按正式基础版本编译；对 runtime 构建 `LA5_RELEASE_VERSION=5.0.0`、`LA5_COMPONENT_ROLE=runtime`、`LA5_SECURITY_BUILD=N`，updater 的 role 为 `updater`、安全构建固定 0。不要使用便携预览版 PE。将候选复制到新载荷目录，使用 ASCII 相对路径与源文件名。每个正式 EXE 须带构建器写入的工程身份标记。
2. 在载荷目录旁创建 JSON 规格文件。例如以下是后端/桌面合一的原生修复；N=3 和 sequence=50 **仅是示例**，须换成正式版本及该分支递增序号。不可让输出目录已存在。

```json
{
  "profile": "components",
  "sequence": 50,
  "changes": [{
    "id":"native-runtime","baseVersion":"5.0.0","revision":2,"securityBuild":3,"action":"apply",
    "files":[{"name":"launcher-runtime.exe","source":"build/launcher-runtime.exe"}]
  }],
  "announcement":{"title":"本次修复","body":"说明具体改变及何时生效。"}
}
```

```text
node hotfix-v5.cjs prepare E:\qa\spec.json E:\qa\new-work --previous E:\qa\previous-components
```

确实首次启用某个 V5 专属 head 且已核对旧缓存序号时，才用 `--first` 替换 `--previous 目录`。后续必须传上一个**同 profile、签名可验证且含完整资产的本地归档**；工具会生成累计快照，保持未改的旧 slot。不能把旧 V4 包当作 previous。首期序号建议高过已发布同类旧通道的最大值，以免继承的本地缓存阻止检测。不对发行代码使用“换 key QA”开关。

3. 将原始 `new-work/payload.bin` 交给有权限的 **Ed25519 离线组件签名方**（不是公告签名方）。签原始消息字节，不是其摘要或 JSON envelope；返回**64 字节原始签名** detached.sig。复核 payload 的 SHA-256 后执行：

```text
node hotfix-v5.cjs seal E:\qa\new-work E:\qa\detached.sig components E:\qa\new-bundle --previous E:\qa\previous-components
node hotfix-v5.cjs verify components E:\qa\new-bundle --previous E:\qa\previous-components
```

首次创建使用 `--first`。私钥不需传给这些工具，也不出现在命令、日志、源码或包体。CLI 只认项目现有组件公钥，未经授权的临时签名不能制成可发布包。完整归档保留累计资产、独立 V5 head 和 upload-order.json，后者为操作说明，不是客户端可信数据。已有文件同名且哈希不同必须停下核实，不能 clobber。

组件 rev/sequence 递增；runtime 的 safety build 表示经过审核的已实现安全修复，**不能光提高数字冒充修复**。数据和 PE 都允许签名撤回（更高 revision，action=disable，files=[]）。原生 PE 撤回仍需保留此前已签 securityBuild 高水位；这不表示内置运行时已获得该安全修复。撤回后正在运行的进程不被强杀，下次启动或后续独立更新器工作切回安全的内置逻辑，实际前置授权由客户端检查。重新启用须以更高 revision、同一基础版本、实含相应安全修复的已审核 PE 重新签发。`minimumFallbackRevision` 由工具自动承接旧清单；若上次为 disable，新 apply 的最低可回退 revision 至少为撤回 revision+1，且不大于新 revision。这样之前离线、错过撤回的人也不能因新补丁启动失败回退到已经撤回的旧版。签名载荷和运维适配器均校验回退屏障不能降低。不可用更低安全构建放行旧版本。前一正确版本的客户端自动回滚由健康检查执行，勿混同于发布端回退。

## 运营：GitHub 与 Gitee（仅获得明确发行批准后）
V4 原 `publish-hotfix.cjs` 与 `sync-gitee-hotfix.cjs` 只识别 V4 的两个 mutable heads。**不要用旧发布器或旧 CI 给新包改名。** V5 提供独立适配器 `hotfix-v5-operations.cjs`。它不创建正式版、不删除旧 V4 资产，只对已存在的 `launcher-components` 预发布标签工作；在每个目标上先比较目标签名 head 的序号和组件修订，然后校验所有已有资产，先写不可变资产和签名存档，后更换该 V5 head，最后重新读取确认。Gitee 使用已审核 V4.1 源树中原有 transport；不要传入不明来源的 JS，也不要粘贴凭据到命令。工具不会自动派发同步工作流；两个目标分别明确选择，不能把一个源成功说成两个源成功。
    
```text
node hotfix-v5-operations.cjs --plan github components E:\qa\new-bundle E:\qa\ops-work
node hotfix-v5-operations.cjs --plan gitee components E:\qa\new-bundle E:\qa\ops-work E:\trusted-v4\source\release-operations\sync-gitee.cjs
```

`--plan` 连接目标读取元数据和公开已签资产，但不写，不等于离线验包。获得发行授权、评审结果并确保同一通道只有**一个写者**后，操作人才可显式将其改为 `--execute`。脚本不能防止两个独立写者同时越过最后一次检查；应沿用 CI 单并发/锁，并在双镜像分别查验。Gitee 更换同名附件有短暂空窗：失败时仅在 head 确认不存在时尝试恢复旧签名 head；如看到无法验证/相异的新 head 则停下，留旧副本由操作人确认，不覆盖第三方并发更改。发布前请在独立测试仓库完成实际平台权限、大小限制和 CDN 回读测试。旧 V4 工作流不会部署这个新适配；二进制和运维工具都需经过正式发行审核。

## 开发验收方法
```text
node hotfix-v5.test.cjs E:\QA\isolated-temp "E:\Work\一键启动\交接\明日之后画质启动器-4.1.0"
```
仅访问 IPv4 回环，Ed25519 测试密钥仅在进程内。62 项覆盖（新增 runtime/updater 撤回、断档防回退、最低回退修订号自动继承）累计快照、增量资产、PE标记/角色、9个前端资源、序号与签名、错误文件/路径、V4 原始代码及真实历史签名 seq9、真实本机 HTTP 下载、模拟上传失败恢复；PE 测试是字节夹具，不是客户端健康测试，运维 transport 测试是在内存模拟服务器上，不是实网发行。若未提供可读的 V4.1 交接根，会略过该组真实 V4 证据。工具不负责替代客户端验收、Windows 代码签名或发行许可审查。