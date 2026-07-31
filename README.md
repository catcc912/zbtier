# zbtier

zbtier 是一个只提供图形界面的 Minecraft EasyTier 联机工具。

## 功能

- 创建和加入 Minecraft 联机房间。
- 自动扫描 Minecraft `latest.log` / `debug.log`，识别“对局域网开放”的端口。
- 自动从 EasyTier 官网获取当前平台最新版本。
- 使用 EasyTier 官网公布的直连及 GitHub 加速地址并发测速，自动选择最快可用通道。
- 玩家端使用本地 TCP/UDP 转发，通常不需要管理员权限。
- 自动保存共享节点设置，支持复制邀请码和停止联机。
- GUI 使用项目内 `font_5208536_738xvr3if35` 图标字体，并显示 zbtier 软件图标。
- 联机期间每 2 秒读取 EasyTier RPC，显示延迟、丢包率、实时上下行速度、累计流量和远端节点数。
- 网络状态页保留最近 60 次采样，绘制实时上下行流量趋势图。

## 使用

```powershell
cargo run --release
```

程序没有命令行操作入口，启动后：

1. 点击“自动下载”安装 EasyTier。
2. 在“共享节点设置”中填写房主和玩家共同使用的共享节点。
3. 房主进入单人世界并选择“对局域网开放”，点击“自动识别”，再创建房间。
4. 玩家粘贴邀请码并加入，在 Minecraft 中连接界面显示的 `127.0.0.1:端口`。

EasyTier 安装位置、日志和节点设置保存在系统用户数据目录下的 `zbtier` 文件夹。Windows 房主端创建虚拟网卡时可能需要以管理员身份启动 zbtier。

## 下载通道

镜像列表与 EasyTier 官网一致：GitHub 直连、`ghfast.top`、`v6.gh-proxy.org`、`hk.gh-proxy.org`、`cdn.gh-proxy.org`、`edgeone.gh-proxy.org`。zbtier 会并发请求压缩包的前 64 KiB，并选择响应最快的可用通道下载完整文件。

