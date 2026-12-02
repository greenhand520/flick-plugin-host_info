# Flick 主机信息插件（flick-plugin-host_info）

Flick 的外部 Rust 插件，采集主机软硬件与网络信息，并用原生 GPUI 自绘界面展示。配色使用暗色 / 亮色两套语义 token，风格与 Flick 主面板一致。

> 插件 id：`flick.plugin.host_info`  Plugin 类型：`HostInfoPlugin`  

## 功能

插件提供两个动作：

| 动作 | Action id | Surface id | 说明 |
| --- | --- | --- | --- |
| 系统信息 | `flick.plugin.host_info.info` | `info` | 三层展示主机型号、系统 / 运行信息、软件信息、硬件信息 |
| IP 信息 | `flick.plugin.host_info.ip` | `ip` | 展示内网、公网、国外 IP 以及全部网络接口 |

### 系统信息

- **第一层**：主机型号（设备名称 / 主板型号 / 固件版本）、系统信息（操作系统、内核、架构、桌面环境、窗口管理器）、运行信息（运行时长、内存、Swap、电池）。
- **第二层**：软件信息（软件包、Shell、字体、终端、终端字体、区域）。
- **第三层**：硬件信息（处理器、内存、显卡、硬盘、网卡、显示器）。
- 支持点击底部“复制信息”把全部信息复制到剪贴板。
- 暗色 / 亮色主题由宿主主题推断，界面整体重绘。

### IP 信息

- 内网 IPv4 / IPv6 / 接口名。
- 公网 IP、地址、运营商；国外 IP、地址、运营商（公网与国外链路独立，不互相补位）。
- 全部网络接口的 IPv4 / IPv6 / MAC 及接口类型说明。
- IP 地址与国家/地区国旗来自接口返回字段，不在本地根据地址文本猜测。
- 每张卡片旁支持单独复制对应 IP，底部支持复制全部 IP 信息。

## 数据采集说明

所有采集默认只读本机信息，不写入系统文件：

- 系统：`/etc/os-release`、DMI（`/sys/class/dmi/id`）、`/proc/uptime`、`/proc/meminfo`、`/proc/cpuinfo`、电池 `power_supply`。
- 软件：包数据库目录（pacman / dpkg / portage / xbps / flatpak）、GTK / KDE / gsettings 字体配置。
- 硬件：`lspci`、`lsblk -J`、`/sys/class/drm` + EDID、`xrandr`、`udevadm` / `/run/udev/data`。
- 网络接口：`ip -j addr` + `/sys/class/net` + `udevadm`，可识别 USB 外置网卡。
- 公网 / 国外 IP：通过 `curl` 请求公开 IP 地理服务（多端点逐级兜底）。

IP 动作需要联网查询公网 IP；其余动作均在本地完成。代码中不包含真实硬件示例数据。

## 构建与测试

插件依赖 Flick 主仓库的 `flick-plugin`、`flick-domain`、`flick-ui`（gpui feature）与 `gpui-kit`。开发阶段 `Cargo.toml` 使用相对路径依赖，插件需位于 Flick 的 `plugins/flick-plugin-host_info/` 下。

```bash
# 在插件仓库根目录
cargo test
cargo check
```

如果使用 Flick 主仓库的隔离缓存 / target 目录，可从主仓库执行：

```bash
CARGO_HOME=/path/to/flick/.cargo-home \
CARGO_TARGET_DIR=/path/to/flick/target \
cargo test -p flick-plugin-host_info
```

发布插件时应把 `Cargo.toml` 中的 `path = "../../../../crates/..."` 改回 Flick 的 GitHub git 依赖（见文件内注释）。

## 在主程序中注册

在 Flick 主仓库的 `plugins/plugins.toml` 中加入：

```toml
[plugin.flick-plugin-host_info]
path = "plugins/flick-plugin-host_info"
crate_dir = "crates/flick-plugin-host_info"
plugins = ["HostInfoPlugin"]
url = "https://github.com/greenhand520/flick-plugin-host_info.git"
enabled = true
native = true
```

`rev` 可选；不填写 `rev` 时，`cargo xtask plugins sync` 会使用插件仓库默认分支的最新提交。

## 平台支持

- **Linux**：完整实现。
- **macOS / Windows**：`platform/macos.rs`、`platform/windows.rs` 为占位实现。

## License

本仓库的 `LICENSE` 文件为准。
