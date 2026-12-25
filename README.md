# YiSuFrp

YiSuFrp 让授权用户通过一个 TCP 入口访问多个内网服务。管理员在网页后台配置 HTTP 或 TCP 映射，并为每个账号分配访问权限。用户在 Windows 或 Linux 的桌面版或终端版登录后，就能通过 `127.0.0.1:本地端口` 访问获准的服务，无需安装虚拟网卡。

[客户端](./YiSuFrp/) 使用 Rust，提供 egui 桌面界面、交互式终端界面（TUI）和无人值守运行模式。Windows 桌面版支持托盘运行、加密保存令牌和自动登录。[服务端](./YiSuFrpServer/) 使用 Go，内嵌网页管理后台，可在 Windows 或 Docker 中运行。两端使用 [FRP](https://github.com/fatedier/frp) v0.72.1 的 STCP 和双向 TLS。

## 下载与发布

从 [GitHub Releases](https://github.com/TouMingQAQ/YiSuFrp/releases) 下载客户端。Windows x64 推荐使用 `YiSuFrp-Setup-win-x64.exe`，也可选择便携包 `YiSuFrp-win-x64.zip`。Linux 用户可执行 `uname -m` 查看系统架构，按下表选择运行包。每个版本附带 `SHA256SUMS.txt`。

| 平台 | 桌面版 | 独立终端版 |
| --- | --- | --- |
| Windows x64 | 安装包和便携包均含终端版 | `YiSuFrp-TUI-win-x64.zip` |
| Linux x64 (`x86_64`) | `YiSuFrp-linux-x64.tar.gz` | `YiSuFrp-TUI-linux-x64.tar.gz` |
| Linux ARM64 (`aarch64`) | `YiSuFrp-linux-arm64.tar.gz` | `YiSuFrp-TUI-linux-arm64.tar.gz` |

在 GitHub Actions 的 **Build clients** 中可手动构建并下载测试产物。推送与 `YiSuFrp/Cargo.toml` 版本一致的标签会在 Windows x64、Linux x64 和 Linux ARM64 上分别测试和打包。全部通过后自动发布到该标签的 Release。

## 在 Windows 或 Linux 上使用终端版

从 0.0.5 起，终端版可在 SSH、Windows Terminal 或本机控制台中运行，无需 X11、Wayland 或 OpenGL。请完整解压并保留同目录的 `frpc`。建议使用支持中文的 UTF-8 终端，至少 54 列、16 行。

- Windows 可从开始菜单打开 **YiSuFrp TUI**，或在程序目录运行 `.\YiSuFrp-TUI.exe`。
- Linux x64 执行 `tar -xzf YiSuFrp-TUI-linux-x64.tar.gz`，ARM64 换用 `arm64` 包。进入 `cd YiSuFrp-TUI`，执行 `./yisufrp-tui`。

输入服务器域名或 IPv4 地址（默认端口 7000），按 Tab 切换到令牌框并粘贴账号令牌。Ctrl+S 切换保存并自动登录，Enter 连接。使用 ↑↓ 选择映射，空格启停，Enter 输入新端口并再次按 Enter 确认，A 自动选端口，R 重试，D 断开，Q 退出。Ctrl+C 可随时退出并停止转发。

### 无人值守运行

以下示例使用 Linux。Windows 将 `./yisufrp-tui` 换成 `.\YiSuFrp-TUI.exe`。将示例域名换成实际业务入口。登录时按提示输入令牌，输入不会回显。也可通过标准输入管道传递令牌，避免把令牌写入命令参数或 Shell 历史。

```bash
./yisufrp-tui login server.example.com:7000
./yisufrp-tui list
./yisufrp-tui run
```

`login` 在验证成功后保存凭据。`list` 只查询授权和建议端口，不启动转发。`run` 在前台持续运行，使用已保存的端口和启停状态，断线后自动重连。需要修改端口时，先停止 `run` 再打开 TUI。一个配置目录同时只能运行一个 TUI 或 `run` 实例。桌面版和终端版共用同一账号的端口偏好，请避免同时占用同一个端口。

终端版单独保存登录记录。Windows 使用当前用户的 DPAPI 加密保存到 `%LOCALAPPDATA%\YiSuFrp\tui.dat`。Linux **明文保存**到 `$XDG_CONFIG_HOME/YiSuFrp/tui.json`（默认 `~/.config/YiSuFrp/tui.json`），文件权限为 `0600`。请保护该文件。断开后在登录页按 Ctrl+F，或退出后执行 `./yisufrp-tui logout` 可清除登录记录，保留端口偏好。

### Linux 用户服务（可选）

在已解压的 `YiSuFrp-TUI` 目录里执行以下命令。已保存登录信息的用户可跳过 `login`。启用服务前请先退出交互界面。

```bash
install -d "$HOME/.local/lib/YiSuFrp-TUI" "$HOME/.config/systemd/user"
install -m755 yisufrp-tui frpc "$HOME/.local/lib/YiSuFrp-TUI/"
install -m644 frp-LICENSE "$HOME/.local/lib/YiSuFrp-TUI/"
install -m644 yisufrp-tui.service "$HOME/.config/systemd/user/"
./yisufrp-tui login server.example.com:7000
systemctl --user daemon-reload
systemctl --user enable --now yisufrp-tui.service
journalctl --user -u yisufrp-tui.service -f
```

使用 `systemctl --user disable --now yisufrp-tui.service` 停止并取消自启。需要在无人登录时也随系统启动，可按本机权限设置执行 `loginctl enable-linger "$USER"`，该设置影响此用户的所有用户服务。

## 运行 Linux 桌面版

使用 x64 或 ARM64 的 64 位 Linux 桌面环境，支持 X11 和 Wayland。Debian / Ubuntu 可用以下命令安装运行库与中文字体并启动。请保留同目录中与客户端架构一致的 `frpc`。

```bash
sudo apt-get install libx11-6 libxcursor1 libxi6 libxrandr2 libxkbcommon-x11-0 libwayland-client0 libgl1 libegl1 libgl1-mesa-dri fonts-noto-cjk
sha256sum --check --ignore-missing SHA256SUMS.txt
case "$(uname -m)" in
  x86_64) arch=x64 ;;
  aarch64) arch=arm64 ;;
  *) echo "不支持的系统架构" >&2; exit 1 ;;
esac
tar -xzf "YiSuFrp-linux-$arch.tar.gz"
./YiSuFrp/YiSuFrp
```

要从源码打包，请安装 Rust 稳定版、构建工具、binutils、pkg-config 和 curl，在项目根目录执行 `bash build-linux.sh`。默认生成桌面和终端两个运行包。仅需终端版时执行 `bash build-linux.sh --tui-only`，不编译桌面依赖。脚本根据 Rust 工具链架构选择 FRP，校验下载文件和 ELF 架构后将运行包写入 `dist/`。

也可以在 x64 Debian / Ubuntu 上交叉编译 ARM64 运行包。

```bash
sudo apt-get install gcc-aarch64-linux-gnu libc6-dev-arm64-cross
rustup target add aarch64-unknown-linux-gnu
CARGO_BUILD_TARGET=aarch64-unknown-linux-gnu \
  CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
  bash build-linux.sh
```

## 开机自启动

登录页和连接页右上角的「开机自启动」默认关闭。打开后，当前用户登录 Windows 或支持 XDG 自启动的 Linux 桌面时会启动客户端。此开关与 Windows 的「自动登录」独立。Windows 使用当前用户的 Run 项，Linux 使用用户配置目录下的 `autostart/YiSuFrp.desktop`。移动或删除便携版前请先关闭开关，换到新目录后再开启。

## 部署前准备

- 把服务端部署在能访问目标服务的机器上。客户端只需能连接服务端的业务入口，默认使用 TCP `7000`。目前支持 IPv4 入口。
- **首次启动前确定入口域名或 IP**，并写入 `YISU_HOST`。服务端会将它写入证书并保存在数据目录中。更换入口主机名需要使用独立数据目录或新数据卷，并重新签发账号凭据。
- 默认只允许本机连接。跨设备使用时，需要开启外部连接，并在防火墙或路由器上放行业务端口。管理后台默认使用回环地址上的 `7400` 端口，请勿将它暴露到公网。

## 构建 Windows 客户端和服务端

在 Windows x64 上安装 Rust 稳定版（MSVC 工具链）、Visual Studio C++ 构建工具、Windows SDK 和 Go 1.24 或更高版本。从项目根目录运行 PowerShell 脚本。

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

## 安装 Windows 客户端

运行安装向导后，可选择空文件夹或使用默认位置 `%LOCALAPPDATA%\Programs\YiSuFrp`。向导会添加开始菜单快捷方式，桌面快捷方式可取消。仅桌面版需要 OpenGL 2.0 或更高版本。

重新安装或卸载前，请从系统托盘退出客户端。再次运行安装包可以重新安装或卸载，也可以在 Windows 的“已安装的应用”中卸载。卸载保留 `%LOCALAPPDATA%\YiSuFrp` 中的本地端口偏好和加密登录记录。若不希望保留登录信息，请先在客户端断开连接，点击「清除记录」。

从 0.0.4 起，同一 Windows 会话内的安装版和便携版共用一个客户端实例。再次启动会唤出原窗口，包括已最小化或收起到托盘的窗口，保留现有连接和端口映射。需要完全退出时，请在托盘菜单选择「退出 YiSuFrp」。

## 启动服务端

选择下列一种部署方式。使用 Docker 部署服务端时，可直接从源码构建镜像，客户端可在 Windows 或 Linux 桌面上运行。

### Windows

在可写目录中解压服务端。原生程序读取进程环境变量，启动前可在同一个 PowerShell 窗口设置下表中的参数。运行 `YiSuFrpServer.exe` 后保持窗口开启，按 Ctrl+C 停止服务。

如果没有设置 `YISU_PASSWORD`，首次启动会生成随机管理员密码，保存在数据目录的 `admin-password.txt` 中。默认数据目录为程序旁的 `data`，可通过 `YISU_DATA` 指定其他目录。

### Docker Compose

支持 Linux amd64 和 arm64。进入 [YiSuFrpServer](./YiSuFrpServer/) 目录，首次部署时复制配置模板。

```sh
cp .env.example .env
```

编辑 `.env`，填写随机管理密码和入口地址，确认监听范围后启动。

```sh
docker compose up -d --build
docker compose logs --tail 30
```

执行 `docker compose down` 可停止服务并保留命名卷 `state`。该卷保存账号、映射和证书，删除后原有凭据将无法使用。

### 主要配置

| 参数 | 默认值 | 说明 |
| --- | --- | --- |
| `YISU_HOST` | `127.0.0.1` | 入口域名或 IP，不含协议和端口 |
| `YISU_PORT` | `7000` | 业务入口端口，取值 1024–65535，不能使用 7400 |
| `YISU_PASSWORD` | Windows 自动生成，Compose 必填 | 管理密码，至少 12 字节 |
| `YISU_BIND` | `127.0.0.1` | Windows 初始监听地址，后台保存的设置优先 |
| `FRP_LISTEN` | `127.0.0.1` | Docker 宿主机发布地址，设为 `0.0.0.0` 可监听全部 IPv4 网卡 |
| `ADMIN_PORT` | `7400` | Docker 宿主机的管理端口，仅发布到回环地址 |
| `YISU_TARGET` | 空 | 首次初始化时可用 `主机:端口` 创建一条 HTTP 映射。留空时从空列表开始，此后在后台管理映射 |

## 从添加映射到连接

1. 在服务端主机打开[管理后台](http://127.0.0.1:7400/)，用 `admin` 和管理密码登录。如果修改过管理端口，请使用对应端口。
2. 在「端口映射」中点击「添加映射」，填写服务名称、类型、服务端可达的目标地址和端口，再指定建议本地端口。名称和建议端口必须各自唯一。本地端口范围为 1024–65535，目标端口不能使用 22、3389、7400 或业务入口端口。
3. 在「账号管理」中添加账号，勾选允许访问的映射。令牌有效期一年，请通过可信渠道交给对应用户。
4. 启动客户端，输入入口域名或 IPv4 地址及端口，粘贴令牌，点击「登录并获取映射」。省略端口时使用 7000。首次登录自动启用已授权的映射，后续新增的映射需手动启用。
5. 对于 HTTP 映射，可直接打开网站。对于 TCP 映射，将对应应用连接到客户端的 `127.0.0.1` 和本地端口。端口被占用时可点击「换端口」，也可手动修改后点击「应用」。

Docker 中的 `127.0.0.1` 指向容器自身。访问同一网络中的容器时，请填写服务名。访问宿主机时可使用 `host.docker.internal`，并确认目标服务允许来自容器网络的连接。

### 在管理后台查看当前令牌

在「账号管理」中点击对应账号的「查看令牌」，再次输入管理员密码即可查看和复制。窗口会在 60 秒后自动关闭，已复制的内容仍会留在系统剪贴板中。查看不会更改令牌、延长有效期或断开连接。

- 旧版只保存了摘要。升级后，用户首次用原令牌成功登录时，服务端会补存加密副本，无需重置。使用旧版 JSON 配置且从未签发过令牌的账号没有可查看的令牌。
- 服务端用 AES-256-GCM 加密保存令牌密钥部分。请妥善保护数据目录，备份和迁移时保留配套的 `state.json` 和 `token-view.key`。同时取得两份文件即可解密。若密钥丢失，请从备份恢复。已有账号仍可登录，但原有加密副本无法读取。

### 保存登录信息与自动登录

Windows 客户端默认勾选「记住地址和令牌」和「自动登录」。首次成功登录后，服务器地址（含端口）、令牌及自动登录设置由 Windows DPAPI 按当前用户加密，保存在 `%LOCALAPPDATA%\YiSuFrp\login.dat`。便携版和安装版共享最近一次成功登录的记录。登录失败、取消连接或导入旧版 JSON 配置不会覆盖它。

- 下次启动只自动尝试一次。手动断开后不会立即重连，自动登录失败时可以在登录页更正地址或令牌。
- 在登录页取消「自动登录」只保留自动填充。取消「记住地址和令牌」会立即删除保存的记录。「清除记录」还会重置输入框，不影响各账号的端口偏好。
- 共用 Windows 账号时，建议在登录前取消「记住地址和令牌」。同一 Windows 用户下的其他进程也能使用该用户的 DPAPI 密钥。

### 切换外部连接

Windows 服务端在后台确认后立即切换监听范围，并断开现有连接。Docker 部署需要在宿主机应用变更。在后台切换「外部连接」后，进入部署目录运行 `.\apply-listen.ps1`，或加上 `-Watch` 持续检查待处理的设置。

也可以手动将 `.env` 中的 `FRP_LISTEN` 改为后台显示的待应用地址，再执行 `docker compose up -d --no-deps yisufrp`。容器重建会中断连接，管理员需要重新登录。切换监听范围不会修改防火墙规则。

## 运维与排查

- **客户端没有映射**。检查映射是否启用、账号是否获授权，以及服务端是否暂停。客户端约每 3 秒同步一次。撤销授权会断开对应映射，重置令牌或删除账号会断开该账号的所有连接。
- **已监听但访问失败**。先确认服务端能访问目标。客户端的 HTTP 检测通过隧道发送 `HEAD /`，TCP 检测由服务端尝试连接目标端口。TCP 连接成功仅代表端口接受连接。
- **关闭窗口后端口仍在使用**。Windows 客户端默认收起到托盘。通过托盘菜单断开连接或退出即可释放端口。客户端按账号保存已应用的本地端口与启停状态，未点击「应用」的修改不会保存。
- **备份与升级**。升级前备份完整数据目录或 `state` 卷，限制备份的读取权限。数据中包含证书私钥和 FRP 凭据。旧版单映射部署首次迁移时应设置原有的 `YISU_TARGET`，以保留旧账号对默认映射的访问权。旧版 JSON 配置仅支持默认映射。

服务端最多支持 32 条映射和 64 个账号。每条启用的映射在服务端运行一组独立的 `frps` 和 `frpc`，客户端为每条启用的映射启动一个 `frpc`。服务端和提供端证书有效期为五年，需提前安排更新。
