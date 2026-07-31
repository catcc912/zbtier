# zbtier

zbtier 是一款面向 Minecraft Java 版的 Windows 图形化异地联机工具。它将 EasyTier 的 Rust 代码直接集成到程序中，通过 TUN 虚拟网卡把房主和玩家连接到同一个虚拟局域网，无需另外下载或启动 `easytier-cli`。

## 软件能做什么

- 创建 Minecraft 联机房间并生成邀请码，好友粘贴邀请码即可加入。
- 自动扫描 Minecraft 日志，识别“对局域网开放”后生成的 LAN 端口。
- 为房主和玩家创建名为 `zbtier` 的 TUN 虚拟网卡。
- 向玩家发布房主的 Minecraft LAN 世界，使世界显示在多人游戏的局域网列表中。
- 提供本地连接地址；若房主端口已被占用，会自动向后寻找可用端口。
- 检测官方启动器、PCL2、HMCL 和 Prism Launcher，以及对应的 Minecraft 实例目录。
- 显示 EasyTier 成员、虚拟 IP、路由、延迟、流量和连接状态，成员 IP 可通过右键菜单复制。
- 支持作为 EasyTier 服务器监听 TCP/UDP 地址，也可以连接已有 EasyTier 节点。
- 下载指定的 GitHub Release 文件，自动测试直连与加速通道，并显示实时下载进度。

## 系统要求

- Windows 10 或更高版本。
- Minecraft Java 版。
- 运行 zbtier 时需要管理员权限，用于创建 TUN 虚拟网卡。
- 房主和玩家必须配置至少一个相同的 EasyTier 共享节点，或者其中一台可公网访问的设备启用 EasyTier 服务器监听。
- 发布目录中的 `zbtier.exe`、`Packet.dll` 和 `wintun.dll` 应放在同一目录，不能只复制 EXE。

## 快速开始

### 1. 配置网络节点

房主和玩家都进入“节点设置”，在“共享节点”中填写相同的 EasyTier 节点地址，每行一个，例如：

```text
tcp://example.com:11010
udp://example.com:11010
```

如果希望当前电脑也作为其他成员可连接的 EasyTier 节点，可在“EasyTier 服务器监听”中填写：

```text
tcp://0.0.0.0:11010
udp://0.0.0.0:11010
```

作为服务器使用时，请确保对应端口已在系统防火墙和路由器中放行。只使用已有节点时，服务器监听可留空。

### 2. 房主创建房间

1. 启动 Minecraft 并进入一个单人世界。
2. 按 `Esc`，点击“对局域网开放”，完成设置并开放世界。
3. 保持 Minecraft 运行，以管理员身份启动 zbtier。
4. 在“创建房间”页面点击“自动识别并创建房间”。
5. zbtier 会读取 Minecraft 日志中的 LAN 端口并启动虚拟网络。
6. 点击“复制邀请码”，通过可信渠道发送给好友。

如果自动识别失败，请查看 Minecraft 聊天栏中的“本地游戏已在端口 XXXXX 上开启”，然后在软件中手动填写该端口。

### 3. 玩家加入房间

1. 以管理员身份启动 zbtier，并确认共享节点与房主一致。
2. 在“加入房间”页面粘贴房主发送的 `WZB-...` 邀请码。
3. 点击加入，等待状态变为“已加入房间”。
4. 启动 Minecraft，进入“多人游戏”，等待房主世界出现在局域网列表中。
5. 如果列表未自动出现，可使用软件界面显示的房主虚拟 IP 和 Minecraft 端口手动添加服务器。

加入后软件也会显示 `127.0.0.1:<端口>` 本地入口。它默认优先使用房主的 Minecraft 端口；如果该端口已被本机其他程序占用，会自动递增到下一个可用端口。

## 启动器检测

“联机助手”页面可检测以下启动器及其常见 Minecraft 实例目录：

- Minecraft 官方启动器
- PCL2
- HMCL
- Prism Launcher

检测结果用于帮助 zbtier 查找 `latest.log`、`debug.log` 等日志并识别 LAN 端口。便携版启动器建议放在桌面、下载目录或常规程序目录；如果仍未识别，可直接使用手动端口创建房间。

## 下载 GitHub Release 文件

在“设置”页面粘贴 GitHub Releases 中某个具体文件的地址，例如以 `/releases/download/` 开头的资源链接。zbtier 会测试 GitHub 直连和内置加速地址，选择可用通道下载，并显示下载进度、已下载大小和文件总大小。

下载器不接受仓库主页或 Release 页面地址，必须填写具体资源文件地址。文件默认保存到 zbtier 用户数据目录下的 `downloads` 文件夹。

## 常见问题

### 创建或加入房间时提示权限不足

退出软件后右键 `zbtier.exe`，选择“以管理员身份运行”。TUN 虚拟网卡必须使用管理员权限创建。

### 提示至少填写一个共享节点或启用服务器监听

房主和玩家需要通过同一个 EasyTier 节点建立连接。请在“节点设置”中填写可用节点，或在一台具备公网可达条件的设备上启用服务器监听。

### 无法识别 Minecraft LAN 端口

确认已经进入单人世界并点击“对局域网开放”，同时保持游戏运行。若仍失败，请从 Minecraft 聊天栏读取端口并手动填写。

### 局域网世界没有自动出现

先确认房主和玩家都处于“网络运行中”，成员列表能看到对方，并检查 Windows 防火墙是否拦截 zbtier、Java 或 Minecraft。仍无法发现时，复制房主的虚拟 IP，并配合房主开放世界时使用的端口手动添加服务器。

### 为什么生成了 `zbtier` 虚拟网卡

这是软件创建的 EasyTier TUN 网卡，用于承载房间内的虚拟局域网流量。联机期间请勿禁用或删除该网卡，停止软件后相关网络实例会退出。

## 从源码构建

EasyTier 以 Git submodule 形式固定在 `vendor/EasyTier`。首次克隆请使用：

```powershell
git clone --recurse-submodules https://github.com/catcc912/zbtier.git
cd zbtier
cargo build --release
```

已有仓库可执行：

```powershell
git submodule update --init --recursive
cargo build --release
```

构建结果位于 `target/release`。构建脚本会把当前架构所需的 `Packet.dll` 和 `wintun.dll` 复制到输出目录。

## 数据目录

节点设置、服务器监听配置和下载文件保存在系统用户数据目录下的 `zbtier` 文件夹。具体路径可在软件“设置”页面查看。

## 安全提示

- 邀请码包含房间网络名称和密钥，请勿公开发布。
- 只连接可信的 EasyTier 节点，并及时关闭不再使用的服务器监听端口。
- 从 GitHub 下载文件后，请自行确认发布者和文件来源可信。

## 许可证与上游项目

zbtier 项目元数据使用 MIT 许可证。内嵌的 EasyTier 源码位于 `vendor/EasyTier`，遵循 EasyTier 上游项目的许可证要求。分发二进制或修改源码时，请同时检查并遵守所有第三方依赖的许可证。

- [EasyTier/EasyTier](https://github.com/EasyTier/EasyTier)
- [pmh1314520/MCTier](https://github.com/pmh1314520/MCTier)
- [ldoubil/astral](https://github.com/ldoubil/astral)