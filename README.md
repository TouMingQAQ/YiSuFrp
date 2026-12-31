<p align="center">
  <img src="./YiSuFrp/assets/icon.png" width="96" height="96" alt="YiSuFrp">
</p>

<h1 align="center">YiSuFrp</h1>

<p align="center">
  一个 TCP 入口访问多个内网服务，免装虚拟网卡。
</p>

<p align="center">
  <a href="https://github.com/TouMingQAQ/YiSuFrp/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/TouMingQAQ/YiSuFrp?color=8266d9&amp;label=release"></a>
  <a href="https://github.com/TouMingQAQ/YiSuFrp/actions/workflows/client.yml"><img alt="客户端构建状态" src="https://github.com/TouMingQAQ/YiSuFrp/actions/workflows/client.yml/badge.svg?event=push"></a>
  <a href="https://github.com/TouMingQAQ/YiSuFrp/releases"><img alt="累计下载量" src="https://img.shields.io/github/downloads/TouMingQAQ/YiSuFrp/total?color=429ee6"></a>
</p>

<p align="center">
  <a href="#下载客户端"><strong>下载</strong></a> ·
  <a href="#界面预览">预览</a> ·
  <a href="#快速上手">上手</a> ·
  <a href="./docs/server.md">部署</a> ·
  <a href="./docs/build.md">构建</a>
</p>

管理员在网页后台添加 HTTP、TCP、UDP 或 V2RAY 映射，按账号分配权限。用户凭服务器地址和令牌登录后，就能通过 `127.0.0.1:端口` 访问已授权的网站、数据库等内网服务。

## 下载客户端

| 平台 | 桌面版 | 终端版 |
| :--- | :--- | :--- |
| **Windows x64** | [安装][win-setup] · [便携][win-zip] | [ZIP][win-tui] |
| **macOS Apple 芯片** | [ZIP][mac-arm] | [ZIP][mac-tui-arm] |
| **macOS Intel** | [ZIP][mac-x64] | [ZIP][mac-tui-x64] |
| **Linux x64** | [tar.gz][linux-x64] | [tar.gz][tui-x64] |
| **Linux ARM64** | [tar.gz][linux-arm] | [tar.gz][tui-arm] |

- **Windows** 安装包和便携包均含终端版。仅需命令行时，下载独立终端版（TUI）即可。
- **macOS** 解压后将应用拖到「应用程序」。请先阅读[首次运行说明](./docs/client.md#macos)。
- **Linux** 运行 `uname -m`，结果为 `x86_64` 选 x64，`aarch64` 选 ARM64。通过 SSH 使用时选终端版。

[查看全部版本](https://github.com/TouMingQAQ/YiSuFrp/releases) · [下载 SHA-256 校验文件][checksums] · [校验方法](./docs/client.md#校验下载文件)

## 界面预览

<table>
  <tr>
    <th width="45%">Windows 桌面版</th>
    <th width="55%">服务端管理后台</th>
  </tr>
  <tr>
    <td align="center"><a href="./docs/images/desktop.png"><img src="./docs/images/desktop.png" alt="Windows 登录页，支持记住地址和令牌、自动登录与开机自启动"></a></td>
    <td align="center"><a href="./docs/images/server.png"><img src="./docs/images/server.png" alt="管理后台展示三条端口映射、在线连接与账号授权"></a></td>
  </tr>
</table>

<details>
<summary><strong>查看终端版的连接状态与端口映射</strong></summary>

![终端版显示延迟、监听地址、映射状态和键盘操作](./docs/images/terminal.png)

</details>

## 快速上手

### 已有服务器地址和令牌

1. **启动客户端。** Windows 安装后从开始菜单打开 YiSuFrp。使用压缩包时请完整解压，保留同目录的 `frpc`。Linux 用户可参考[桌面版运行说明](./docs/client.md#linux-桌面环境)。
2. **登录。** 输入域名或 IPv4 地址和账号令牌，默认业务端口为 `7000`。首次登录会自动启用已有授权，后续新增的映射需手动启用。
3. **访问服务。** 等待状态变为「已监听」。HTTP 映射可点击「打开」，TCP 映射请在对应应用中填写 `127.0.0.1` 和列表中的本地端口。

例如，文档站的本地端口为 `18080` 时，在浏览器打开 `http://127.0.0.1:18080` 即可访问。

### 使用 UDP 或 V2RAY 映射

UDP 应用直接连接客户端显示的本地端口。V2RAY 映射连接服务端可达的免密 SOCKS5 代理，支持 TCP 和 UDP。启用映射后，在桌面版点击「复制本机订阅链接」。其他设备使用时，先开启局域网共享，再复制对应网卡的「局域网订阅链接」。在 v2rayN 的订阅分组中粘贴链接，选择不通过代理更新订阅。[查看服务端配置](./docs/server.md#udp-和-v2ray-映射) · [客户端订阅步骤](./docs/client.md#v2ray-本地订阅)

### 让同一局域网的其他设备访问

默认仅监听 `127.0.0.1`。连接后打开「局域网共享」，可选择「指定网卡」或「所有网卡」（`0.0.0.0`）。两种模式都保留本机访问。点击映射下方的「复制共享地址」，即可把对应网卡的实际地址发给同网段设备。终端版按 <kbd>L</kbd> 选择共享范围或关闭共享。

**请仅在可信网络中开启。** 同网段设备无需 YiSuFrp 令牌即可访问全部已启用的映射。关闭共享不会影响本机访问。[查看共享范围和后台运行参数](./docs/client.md#局域网共享)

**客户端运行在 Docker 里？** 使用 [Docker 客户端部署指南](./docs/client.md#docker-客户端) 指定允许访问的局域网网段，将映射端口发布到宿主机的局域网地址。

### 使用终端或 SSH

Windows 在解压目录运行 `.\YiSuFrp-TUI.exe`。Linux 进入解压后的 `YiSuFrp-TUI` 目录运行 `./yisufrp-tui`。按 <kbd>Tab</kbd> 切换输入框，按 <kbd>Enter</kbd> 登录。连接后用方向键选择映射，空格启停，回车修改端口。

<details>
<summary><strong>无人值守运行与自动重连</strong></summary>

将示例地址替换为实际业务入口。按提示输入令牌，输入不会回显。Windows 将下方的 `./yisufrp-tui` 换成 `.\YiSuFrp-TUI.exe`。

```bash
./yisufrp-tui login server.example.com:7000
./yisufrp-tui list
./yisufrp-tui run
```

`login` 验证并保存登录信息，`list` 只查询授权，`run` 在前台持续转发并自动重连。Windows 使用 DPAPI 加密保存令牌，Linux 和 macOS 以明文写入权限为 `0600` 的用户配置文件。退出后可用 `logout` 清除登录记录。

需要在 Linux 上长期运行时，参见 [systemd 用户服务](./docs/client.md#systemd-用户服务)。

</details>

### 自行部署服务端

将服务端部署到能够访问目标服务的机器上。支持 [Docker Compose](./docs/server.md#docker-compose) 和 [Windows](./docs/server.md#windows)。首次启动前请确定入口域名或 IPv4 地址，写入 `YISU_HOST`。

启动后在服务端主机打开 `http://127.0.0.1:7400`，依次[添加映射、创建账号并分配权限](./docs/server.md#从添加映射到连接)，再通过可信渠道把业务入口和令牌交给用户。

> [!IMPORTANT]
> 默认仅允许本机连接。跨设备使用时，请[开启外部连接](./docs/server.md#切换外部连接)并放行业务端口（默认 TCP `7000`）。管理端口 `7400` 应只允许本机访问。

## 使用与维护

| 指南 | 常用操作 |
| :--- | :--- |
| [客户端使用指南](./docs/client.md) | [自动登录](./docs/client.md#windows-自动登录) · [自动重连与运行日志](./docs/client.md#自动重连与运行日志) · [开机自启动](./docs/client.md#开机自启动) · [终端快捷键](./docs/client.md#终端版) |
| [服务端部署与管理](./docs/server.md) | [配置参数](./docs/server.md#主要配置) · [查看账号令牌](./docs/server.md#在管理后台查看当前令牌) · [备份与排查](./docs/server.md#运维与排查) |
| [构建与发布](./docs/build.md) | [Windows 安装包](./docs/build.md#windows) · [Linux 与 ARM64](./docs/build.md#linux) · [GitHub Actions](./docs/build.md#自动发布) |

[客户端](./YiSuFrp/) 使用 Rust、egui 和 Ratatui，[服务端](./YiSuFrpServer/) 使用 Go，内嵌网页管理后台。端口转发基于 [FRP](https://github.com/fatedier/frp) 的 STCP 和双向 TLS。

[win-setup]: https://github.com/TouMingQAQ/YiSuFrp/releases/latest/download/YiSuFrp-Setup-win-x64.exe
[win-zip]: https://github.com/TouMingQAQ/YiSuFrp/releases/latest/download/YiSuFrp-win-x64.zip
[win-tui]: https://github.com/TouMingQAQ/YiSuFrp/releases/latest/download/YiSuFrp-TUI-win-x64.zip
[linux-x64]: https://github.com/TouMingQAQ/YiSuFrp/releases/latest/download/YiSuFrp-linux-x64.tar.gz
[linux-arm]: https://github.com/TouMingQAQ/YiSuFrp/releases/latest/download/YiSuFrp-linux-arm64.tar.gz
[tui-x64]: https://github.com/TouMingQAQ/YiSuFrp/releases/latest/download/YiSuFrp-TUI-linux-x64.tar.gz
[tui-arm]: https://github.com/TouMingQAQ/YiSuFrp/releases/latest/download/YiSuFrp-TUI-linux-arm64.tar.gz
[mac-arm]: https://github.com/TouMingQAQ/YiSuFrp/releases/latest/download/YiSuFrp-macos-arm64.zip
[mac-tui-arm]: https://github.com/TouMingQAQ/YiSuFrp/releases/latest/download/YiSuFrp-TUI-macos-arm64.zip
[mac-x64]: https://github.com/TouMingQAQ/YiSuFrp/releases/latest/download/YiSuFrp-macos-x64.zip
[mac-tui-x64]: https://github.com/TouMingQAQ/YiSuFrp/releases/latest/download/YiSuFrp-TUI-macos-x64.zip
[checksums]: https://github.com/TouMingQAQ/YiSuFrp/releases/latest/download/SHA256SUMS.txt
