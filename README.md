# zbtier

zbtier 是一个使用内嵌 EasyTier 网络引擎的 Minecraft 图形化联机工具。

## 第一阶段功能

- 直接链接 EasyTier Rust 源码，不启动或分发 `easytier-core` / `easytier-cli`。
- 创建和加入 Minecraft 联机房间。
- 检测官方启动器、PCL2、HMCL、Prism Launcher 及其 Minecraft 实例目录。
- 自动扫描实例隔离目录中的 `latest.log` / `debug.log`，并通过 Java 监听端口兜底识别 LAN 世界。
- 房主和玩家均启用 EasyTier TUN/虚拟网卡；玩家同时保留本地 TCP/UDP 转发。
- 加入后自动向 `224.0.2.60:4445` 发布 Minecraft LAN 公告，世界会出现在本机局域网列表。
- 直接读取内嵌 EasyTier 实例的节点、路由和流量快照。
- 可配置 TCP/UDP 等监听地址，让本机作为其他成员可连接的 EasyTier 节点。
- 支持输入 GitHub Release 文件地址，并在 GitHub 直连和多个加速地址之间自动测速下载。
- 会话状态、内嵌实例错误、监听器和网络监控诊断。

## 构建

EasyTier 以固定提交的 Git submodule 引入。首次克隆请使用：

```powershell
git clone --recurse-submodules https://github.com/catcc912/zbtier.git
cd zbtier
cargo run --release
```

已有仓库需要初始化子模块：

```powershell
git submodule update --init --recursive
```

当前 Windows 构建目标为 Windows 10 及以上。房主模式启用 TUN/虚拟网卡，需要管理员权限；构建时会把 EasyTier 所需的 `Packet.dll` 和 `wintun.dll` 复制到输出目录。

## 使用

1. 在“共享节点”中填写房主和玩家共同使用的 EasyTier 节点。
2. 可选：填写 `tcp://0.0.0.0:11010`、`udp://0.0.0.0:11010` 等服务器监听地址。
3. 房主进入单人世界并选择“对局域网开放”，然后创建房间。
4. 玩家粘贴邀请码加入，在 Minecraft 多人游戏页等待局域网世界自动出现。
5. 下载其他 GitHub Release 文件时，在设置页粘贴具体文件地址。

配置和下载文件默认保存在系统用户数据目录的 `zbtier` 文件夹。

## 下载通道

下载器支持 GitHub 直连、`ghfast.top`、`v6.gh-proxy.org`、`hk.gh-proxy.org`、`cdn.gh-proxy.org` 和 `edgeone.gh-proxy.org`。程序并发请求文件前 64 KiB，选择最快可用通道后保存完整文件到 `downloads` 目录。

## 上游许可

zbtier 自身采用 MIT 许可证。内嵌的 EasyTier 源码位于 `vendor/EasyTier`，遵循 EasyTier 上游的 LGPL-3.0 许可证；发布二进制时应同时提供对应许可证、上游源码地址和可替换/重新构建所需信息。
