# 从源码构建

[← 返回 YiSuFrp 首页](../README.md) · [Windows](#windows) · [macOS](#macos) · [Linux](#linux) · [自动发布](#自动发布)

以下命令均从仓库根目录执行。只想使用客户端时，直接[下载预编译版本](../README.md#下载客户端)即可。

## Windows

在 Windows x64 上安装 Rust 稳定版（MSVC 工具链）、Visual Studio C++ 构建工具、Windows SDK 和 Go 1.24 或更高版本。在 PowerShell 中运行构建脚本。

```powershell
.\build-windows.ps1
```

只构建客户端时可运行 `.\build-windows.ps1 -ClientOnly`，无需 Go。脚本下载并校验 FRP 和 WiX 3.14.1 工具包，使用锁定的 Rust 依赖构建客户端，并使用 Windows 的 .NET Framework 4.8 编译 WPF 安装向导。安装包内嵌 MSI 和全部客户端文件，可离线安装。

| 文件包 | 用途 |
| --- | --- |
| `dist/YiSuFrp-Setup-win-x64.exe` | 运行安装向导，为当前 Windows 用户安装客户端 |
| `dist/YiSuFrp-win-x64.zip` | 便携版，完整解压后启动 `YiSuFrp.exe` |
| `dist/YiSuFrp-TUI-win-x64.zip` | 独立终端版，完整解压后启动 `YiSuFrp-TUI.exe` |
| `dist/YiSuFrpServer-win-x64.zip` | 在服务端主机上启动 `YiSuFrpServer.exe` |

## macOS

在 Apple 芯片或 Intel Mac 上安装 Xcode 命令行工具、Rust 稳定版和 `jq`，执行 `bash build-macos.sh`。脚本默认按当前架构下载并校验 FRP，生成包含 `frpc` 的桌面应用和独立终端版。ZIP 文件输出到 `dist/`，使用 ad hoc 签名，未做 Apple 公证。

## Linux

要从源码打包，请安装 Rust 稳定版、构建工具、binutils、pkg-config 和 curl，在项目根目录执行 `bash build-linux.sh`。默认生成桌面和终端两个运行包。仅需终端版时执行 `bash build-linux.sh --tui-only`，不编译桌面依赖。脚本根据 Rust 工具链架构选择 FRP，校验下载文件和 ELF 架构后将运行包写入 `dist/`。

也可以在 x64 Debian / Ubuntu 上交叉编译 ARM64 运行包。

```bash
sudo apt-get install gcc-aarch64-linux-gnu libc6-dev-arm64-cross
rustup target add aarch64-unknown-linux-gnu
CARGO_BUILD_TARGET=aarch64-unknown-linux-gnu \
  CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
  bash build-linux.sh
```

在 Intel Mac 上运行 `rustup target add aarch64-apple-darwin` 和 `bash build-macos.sh arm64` 可交叉打包 Apple 芯片版本。GitHub Actions 使用 Intel Mac 构建两种架构，检查包内二进制架构和签名，运行 Intel 版测试。

## 自动发布

在 GitHub Actions 的 [Build clients](https://github.com/TouMingQAQ/YiSuFrp/actions/workflows/client.yml) 中可手动构建并下载测试产物。推送与[客户端版本](../YiSuFrp/Cargo.toml)一致的标签（例如 `v0.0.5`）会触发 Windows x64、Linux x64 / ARM64 和 macOS x64 / ARM64 的测试与打包。全部通过后，工作流会为该标签创建 GitHub Release。

如果构建环境故障导致标签已推送但 Release 尚未创建，可在 main 分支手动运行工作流，填写已有标签 `release_tag`。工作流会核对版本及标签中的客户端源码，留空时仅构建测试产物。

发布工作流会自动生成 `SHA256SUMS.txt`。Windows 服务端需要单独构建。
