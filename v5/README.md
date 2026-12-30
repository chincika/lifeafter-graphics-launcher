# 明日之后画质启动器 5.0.0

Windows x64 原生安装版。launcher 为 Rust / Win32 启动器，falcon 为游隼工具及其 WGC 助手。旧版 desktop-app 源码保留供 V4 维护和升级兼容使用。

## 构建说明
- 使用 Windows GNU Rust 工具链，按各自的 Cargo.lock 构建。游隼先构建 WGC 助手，再通过 LACLICK_WGC_HELPER_SHA256 向引擎指定配套助手摘要，部署时分别命名为 falcon-wgc.exe 和 falcon-engine.exe。启动器源码内的两份 .sha256 必须对应实际配套产物。
- 主程序在 launcher 目录构建，使用 LA5_RELEASE_VERSION=5.0.0、LA5_COMPONENT_ROLE=runtime、LA5_SECURITY_BUILD=0，不设置 LA5_BUILD_PORTABLE。使用独立 CARGO_TARGET_DIR，执行 cargo build --locked --release。
- 安装脚本在 launcher/installer。签发工具、清单和说明在 launcher/release-tools。构建机路径和隔离测试目录需要按本机环境配置。正式版只发行安装器，不单独投放工具或主程序。
- 项目自有代码适用仓库根目录的 LICENSE。第三方依赖适用各自许可。完整安装包包括独立媒体程序和配套许可说明。
