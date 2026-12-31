# 客户端使用指南

[← 返回 YiSuFrp 首页](../README.md) · [下载客户端](../README.md#下载客户端) · [局域网共享](#局域网共享) · [Docker 客户端](#docker-客户端) · [桌面版](#桌面版) · [终端版](#终端版) · [无人值守运行](#无人值守运行) · [systemd 用户服务](#systemd-用户服务)

## 校验下载文件

将 [SHA256SUMS.txt](https://github.com/TouMingQAQ/YiSuFrp/releases/latest/download/SHA256SUMS.txt) 和同一版本的安装包或压缩包放在同一目录，解压或运行前先校验文件。

- Linux 执行 `sha256sum --check --ignore-missing SHA256SUMS.txt`，确认已下载的文件显示校验成功。
- Windows 在 PowerShell 中执行 `Get-FileHash .\YiSuFrp-Setup-win-x64.exe -Algorithm SHA256`，将结果与校验文件中对应行的值比较。使用便携包时请替换文件名。

## 首次连接

向管理员获取业务入口和账号令牌。地址可填域名或 IPv4，省略端口时使用 `7000`。第一次登录会自动启用当时获授权的映射，以后新增的映射需要手动启用。

看到「已监听」后，HTTP 服务可用浏览器打开，TCP 服务请在对应应用中填写 `127.0.0.1` 和本地端口。桌面版可点击「换端口」或手动修改后点击「应用」。客户端会按账号保存已应用的端口和启停状态。

## V2RAY 本地订阅

1. 在 YiSuFrp 中启用已获授权的 V2RAY 映射，等待显示「已监听」。例如本机 v2rayN 已占用 `10808` 时，把 YiSuFrp 本地端口改成 `20001` 并应用。
2. 点击映射列表上方的「复制本机订阅链接」。终端版选中已监听的 V2RAY 行即可看到链接，无人值守模式会在状态输出中显示链接。
3. 在同一台电脑上的 v2rayN 打开「订阅分组设置」，添加分组，粘贴到「订阅地址 (Url)」，保存后选择「更新订阅（不通过代理）」。选中新导入的 SOCKS 节点并设为活动服务器。使用订阅时无需自定义 JSON 文件。
4. 保持 YiSuFrp 在线。修改端口、增删授权或更改映射名称后，再更新一次订阅。首次登录后新增的授权需要先在 YiSuFrp 中手动启用。

本机订阅始终使用 `127.0.0.1`。链接按账号生成，默认端口被占用时会改选其他端口，此时请重新复制。订阅内容只有已监听的 V2RAY 映射名称、地址和端口，不含账号令牌或服务端凭据。

### 在手机或其他电脑上订阅

1. 在运行 YiSuFrp 的电脑上开启[局域网共享](#局域网共享)，选择与接收设备同网段的网卡。使用 Wi-Fi 时通常应选 WLAN，避免选到 Docker 或 WSL 虚拟网卡。
2. 在映射列表中点击该 IP 旁的「复制局域网订阅链接」。终端版选中已监听的 V2RAY 行后按左右键切换链接，无人值守模式查看「V2RAY 局域网订阅」输出。每张网卡有独立的链接和节点地址，请复制完整链接，手动替换本机链接中的 IP 无效。
3. 在另一台设备上用支持 SOCKS 节点订阅的客户端直接更新订阅。若电脑地址为 `192.168.1.20`、映射端口为 `20001`，导入后节点应为 `192.168.1.20:20001`。也可手动添加这个免密 SOCKS5 节点。
4. 无法更新时，在接收设备的浏览器里打开完整链接，正常应返回一串 Base64 文本。若连接超时，检查同网段访问、无线隔离及防火墙。下载订阅需要允许链接中的 TCP 端口，连接节点需要允许映射的 TCP 端口，UDP 转发还会使用动态 UDP 端口。仅在可信专用网络中允许 YiSuFrp 通信。

局域网订阅通过明文 HTTP 提供，遵循与共享映射相同的来源限制。关闭共享会立即停止局域网订阅并保留本机订阅。停用或撤销最后一个 V2RAY 节点、断开连接后，两种订阅都会停止。已导入的旧节点可能仍保留在接收设备上。网卡地址变化后请重新复制链接。

**请勿在提供上游代理的同一个 v2rayN 实例中启用指回自身的节点**，以免产生循环。局域网共享会开放已启用的代理端口，同网段设备能直接使用该免密代理。只在可信网络中开启共享。

## UDP 映射

普通 UDP 应用直接将目标设为 `127.0.0.1` 和列表中的本地端口。UDP 没有 TCP 握手，请用实际应用验证收发。使用 Docker 客户端时，如需从局域网访问普通 UDP 映射，请发布对应的 UDP 端口，例如 `-p 192.168.1.20:20002:20002/udp`。

## 局域网共享

本机始终可以通过 `127.0.0.1` 和原端口访问映射。共享在客户端开启，无需修改 YiSuFrp 服务端的「外部连接」设置。

| 共享范围 | 监听地址 | 其他设备如何访问 |
| --- | --- | --- |
| 关闭（默认） | `127.0.0.1` | 仅本机可访问 |
| 指定网卡 | `127.0.0.1` 和所选网卡的私有 IPv4 地址 | 使用所选地址和相同端口 |
| 所有网卡 | `0.0.0.0`，包括 `127.0.0.1` | 使用与设备同网段的网卡地址和相同端口 |

`0.0.0.0` 只用于监听。客户端默认只转发发往可用私有 IPv4 地址、且来源与该地址同网段的共享连接。选择「所有网卡」后，可用地址会随网络变化自动更新。

> [!WARNING]
> 同网段的其他设备无需 YiSuFrp 账号或令牌即可访问所有已启用的映射，包括之后启用的映射。目标应用自身的登录要求仍然有效。局域网设备到客户端之间的通信由应用协议保护，请仅在可信网络中共享。

- **桌面版** 在连接页打开「局域网共享」，选择「指定网卡」并选中一个地址，或选择「所有网卡」，再点击「开启共享」。每个网卡地址旁都有「复制共享地址」，原来的「复制」仍复制本机地址。
- **终端版** 在端口映射页按 <kbd>L</kbd>，用上下键选择网卡，或按 <kbd>0</kbd> 选中所有网卡。按 <kbd>Enter</kbd> 开启，按 <kbd>Esc</kbd> 取消。开启后用左右键查看所选映射的不同共享地址，再按 <kbd>L</kbd> 关闭。
- **无人值守** 执行 `./yisufrp-tui networks` 查看地址。指定网卡用 `./yisufrp-tui run --lan 192.168.1.20`，将示例 IP 换为本机地址。所有网卡用 `./yisufrp-tui run --lan 0.0.0.0`。Windows 对应命令为 `.\YiSuFrp-TUI.exe run --lan 0.0.0.0`。省略 `--lan` 时仅允许本机访问，传入后会在自动重连时重新尝试开启共享。

例如，客户端局域网地址为 `192.168.1.20`，本地端口为 `18080`，其他设备可打开 `http://192.168.1.20:18080`。客户端本机仍可使用 `http://127.0.0.1:18080`。

桌面版和交互式终端版的开关仅在本次连接期间生效。最小化或收起到托盘不会停止共享。关闭开关会断开现有共享连接，保留本机连接。指定的网卡地址失效、所有网卡都失去可用地址或共享端口监听失败时，客户端会关闭本次共享并显示原因。

如果其他设备无法连接，先确认它们与所选地址在同一子网，再检查无线网络的客户端隔离和本机防火墙。客户端不会自动修改防火墙规则。

<details>
<summary>查看桌面版和终端版的共享界面</summary>

![桌面版选择指定网卡或所有网卡](./images/sharing-scope.png)

![桌面版显示已共享的端口与复制共享地址按钮](./images/sharing.png)

![终端版显示所选映射的共享地址和局域网开关快捷键](./images/terminal.png)

</details>

## Docker 客户端

让客户端在容器里运行，局域网设备通过宿主机的 IP 和发布端口访问。使用 [Compose 模板](../packaging/docker-client/compose.yaml) 和 Linux 终端版，容器内不需要桌面、虚拟网卡或特权模式。

### 构建和登录

在仓库根目录打开终端，执行以下命令。已有 `.env` 时保留原文件。

```sh
cd packaging/docker-client
cp -n .env.example .env
```

编辑 `.env`，按实际网络填写。下例将宿主机的 `192.168.1.20:18080` 转发到容器内的 `18080`，允许 `192.168.1.0/24` 的设备访问。

```dotenv
YISU_HOST_IP=192.168.1.20
YISU_LAN_FROM=192.168.1.0/24
YISU_HOST_PORT=18080
YISU_CLIENT_PORT=18080
```

将下方的 `frp.example.com:7000` 换成容器能访问的 YiSuFrp 业务入口。按提示输入令牌。不要将令牌写进命令行、镜像或 `.env`。

```sh
docker compose build client
docker compose run --rm client login frp.example.com:7000
docker compose run --rm client list
docker compose up -d
docker compose logs --tail 30 client
```

出现「已监听」后，局域网设备访问宿主机地址，例如 `http://192.168.1.20:18080`。日志里的 `127.0.0.1` 和网桥地址属于容器。若服务端也在同一台机器上，可使用容器能访问的宿主机地址或同一 Docker 网络内的服务名。

- **映射端口**　`YISU_CLIENT_PORT` 要与日志里的实际监听端口一致。多个映射需要在 `ports` 里逐条发布，例如再加一行 `- "${YISU_HOST_IP}:18081:18081/tcp"`。端口或来源调整后再次执行 `docker compose up -d`。
- **登录与重启**　命名卷 `config` 保存登录信息和端口偏好。令牌在卷内以明文保存，文件权限为 `600`，请限制对该卷的访问。用 `docker compose down` 停止并保留配置。需要交互修改端口时，先停服务，再执行 `docker compose run --rm client tui`，退出后重新启动。
- **来源限制**　模板使用 `run --lan 0.0.0.0 --lan-from 192.168.1.0/24`。显式来源列表会替代默认的同网段检查，容器网桥上的设备也要匹配列表。支持多个私有 IPv4 网段，如 `192.168.1.0/24,10.1.2.8/32`。单台设备使用 `/32`。不接受公网网段和 `0.0.0.0/0`。

> [!WARNING]
> **Docker Desktop 和部分代理会改写来源 IP。** 如果访问时日志显示「拒绝来源」，先核对客户端看到的地址。若所有设备都显示为同一网关，容器就无法区分这些设备。先在宿主机或上游防火墙限制允许访问发布端口的设备，再把已核实的网关地址按 `/32` 加到 `YISU_LAN_FROM`，例如 `192.168.1.0/24,172.21.0.1/32`。网关随 Docker 网络而异。请勿直接放行整个网桥或将端口发布到公网。

## 桌面版

### Windows 安装与卸载

运行安装向导后，可选择空文件夹或使用默认位置 `%LOCALAPPDATA%\Programs\YiSuFrp`。向导会添加开始菜单快捷方式，桌面快捷方式可取消。仅桌面版需要 OpenGL 2.0 或更高版本。

重新安装或卸载前，请先退出终端版，并从系统托盘退出桌面版。再次运行安装包可以重新安装或卸载，也可以在 Windows 的“已安装的应用”中卸载。卸载保留 `%LOCALAPPDATA%\YiSuFrp` 中的本地端口偏好和加密登录记录。若不希望保留登录信息，请先在客户端退出登录，点击「清除记录」。

同一 Windows 会话内，安装版和便携版共用一个桌面客户端实例。再次启动会唤出原窗口，包括已最小化或收起到托盘的窗口，保留现有连接和端口映射。需要完全退出时，请在托盘菜单选择「退出 YiSuFrp」。

### Windows 自动登录

Windows 桌面版默认勾选「记住地址和令牌」和「自动登录」。首次成功登录后，服务器地址（含端口）、令牌及自动登录设置由 Windows DPAPI 按当前用户加密，保存在 `%LOCALAPPDATA%\YiSuFrp\login.dat`。便携版和安装版共享最近一次成功登录的记录。登录失败、取消连接或导入旧版 JSON 配置不会覆盖它。

- 下次启动会使用已保存的账号登录。网络中断后自动重连。点击「退出登录」可停止本次重试。
- 在登录页取消「自动登录」只保留自动填充。取消「记住地址和令牌」会立即删除保存的记录。「清除记录」还会重置输入框，不影响各账号的端口偏好。
- 共用 Windows 账号时，建议在登录前取消「记住地址和令牌」。同一 Windows 用户下的其他进程也能使用该用户的 DPAPI 密钥。

### 自动重连与运行日志

登录请求失败或连接中断后，桌面版和交互式终端版显示「已断链」、原因和重连倒计时。每次失败后等待 5 秒再尝试，不限制次数。即使未勾选「记住地址和令牌」，客户端也会在本次运行中保留登录信息。

- 断链时停止转发和本机、局域网订阅，重连成功后按保存的端口和启停状态恢复映射。交互式局域网共享需要手动重新开启。
- 如果只有部分已启用的映射出现本地监听或转发错误，客户端每 5 秒重试这些映射，其他映射继续运行。
- 只有点击「退出登录」或在终端版按 D 才会返回登录页。服务端暂停、令牌失效或证书不匹配时仍会重试，每次都验证证书和授权。需要修改地址或令牌时请先退出登录。退出程序会停止重试，已保存的自动登录设置仍有效。

点击右上角「日志」查看并复制本次运行最近 300 条记录。日志包含登录、断线、重试、端口状态和共享变化，不记录账号令牌、私钥或原始配置。日志文件达到 1 MiB 时轮换，保留上一份 `client.log.1`。无法写入文件时仍可在窗口查看。

- Windows 日志位于 `%LOCALAPPDATA%\YiSuFrp\client.log`。
- Linux 和 macOS 日志位于 `$XDG_CONFIG_HOME/YiSuFrp/client.log`，默认是 `~/.config/YiSuFrp/client.log`。

### macOS

Apple 芯片选 ARM64，Intel 选 x64。解压 ZIP，将 `YiSuFrp.app` 拖到「应用程序」后打开。桌面版已包含对应架构的 `frpc`。终端版解压后在 `YiSuFrp-TUI` 目录中运行 `./yisufrp-tui`。构建产物使用本地临时签名，未经 Apple 公证，首次打开可能出现安全提示。请先校验发布文件。

### Linux 桌面环境

使用 x64 或 ARM64 的 64 位 Linux 桌面环境，支持 X11 和 Wayland。Debian / Ubuntu 可用以下命令安装运行库与中文字体并启动。请保留同目录中与客户端架构一致的 `frpc`。

```bash
sudo apt-get install libx11-6 libxcursor1 libxi6 libxrandr2 libxkbcommon-x11-0 libwayland-client0 libgl1 libegl1 libgl1-mesa-dri fonts-noto-cjk
case "$(uname -m)" in
  x86_64) arch=x64 ;;
  aarch64) arch=arm64 ;;
  *) echo "不支持的系统架构" >&2; exit 1 ;;
esac
tar -xzf "YiSuFrp-linux-$arch.tar.gz"
./YiSuFrp/YiSuFrp
```

### 开机自启动

登录页和连接页右上角的「开机自启动」默认关闭。打开后，当前用户登录 Windows 或支持 XDG 自启动的 Linux 桌面时会启动客户端。此开关与 Windows 的「自动登录」独立。Windows 使用当前用户的 Run 项，Linux 使用用户配置目录下的 `autostart/YiSuFrp.desktop`。移动或删除便携版前请先关闭开关，换到新目录后再开启。

## 终端版

终端版可在 SSH、Windows Terminal 或本机控制台中运行，无需 X11、Wayland 或 OpenGL。请完整解压并保留同目录的 `frpc`。建议使用支持中文的 UTF-8 终端，至少 54 列、16 行。

- Windows 可从开始菜单打开 **YiSuFrp TUI**，或在程序目录运行 `.\YiSuFrp-TUI.exe`。
- Linux x64 执行 `tar -xzf YiSuFrp-TUI-linux-x64.tar.gz`，ARM64 换用 `arm64` 包。进入 `cd YiSuFrp-TUI`，执行 `./yisufrp-tui`。

| 操作 | 按键 |
| --- | --- |
| 切换地址与令牌输入框 | <kbd>Tab</kbd> |
| 切换保存并自动登录 | <kbd>Ctrl</kbd> + <kbd>S</kbd> |
| 清空当前输入 / 清除已保存的登录记录 | <kbd>Ctrl</kbd> + <kbd>U</kbd> / <kbd>Ctrl</kbd> + <kbd>F</kbd> |
| 登录 / 修改并应用端口 | <kbd>Enter</kbd> |
| 选择映射 / 启停映射 | <kbd>↑</kbd> <kbd>↓</kbd> / <kbd>空格</kbd> |
| 自动选端口 / 重试 | <kbd>A</kbd> / <kbd>R</kbd> |
| 打开或关闭[局域网共享](#局域网共享) | <kbd>L</kbd> |
| 退出登录 / 退出程序 | <kbd>D</kbd> / <kbd>Q</kbd> |
| 退出客户端并停止转发 | <kbd>Ctrl</kbd> + <kbd>C</kbd> |

### 无人值守运行

以下示例使用 Linux。Windows 将 `./yisufrp-tui` 换成 `.\YiSuFrp-TUI.exe`。将示例域名换成实际业务入口。登录时按提示输入令牌，输入不会回显。也可通过标准输入管道传递令牌，避免把令牌写入命令参数或 Shell 历史。

```bash
./yisufrp-tui login server.example.com:7000
./yisufrp-tui list
./yisufrp-tui run
```

`login` 在验证成功后保存凭据。`list` 只查询授权和建议端口，不启动转发。`run` 在前台持续运行，使用已保存的端口和启停状态，断线后自动重连。需要修改端口时，先停止 `run` 再打开 TUI。一个配置目录同时只能运行一个 TUI 或 `run` 实例。桌面版和终端版共用同一账号的端口偏好，请避免同时占用同一个端口。

#### 登录记录

终端版单独保存登录记录。Windows 使用当前用户的 DPAPI 加密保存到 `%LOCALAPPDATA%\YiSuFrp\tui.dat`。Linux 和 macOS **明文保存**到 `$XDG_CONFIG_HOME/YiSuFrp/tui.json`（默认 `~/.config/YiSuFrp/tui.json`），文件权限为 `0600`。请保护该文件。断开后在登录页按 Ctrl+F，或退出后执行 `./yisufrp-tui logout` 可清除登录记录，保留端口偏好。

### systemd 用户服务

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
