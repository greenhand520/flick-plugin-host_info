# Flick 主机信息插件（flick-plugin-host_info）

Flick 的进程外插件，采集主机软硬件与网络信息，并用原生 GPUI 自绘界面展示。配色使用暗色 / 亮色两套语义 token，风格与 Flick 主面板一致。

> 插件 id：`flick.plugin.host_info`　形态：`SubProcess`（插件在自己的进程里渲染界面）

## 功能

插件提供两个动作与一个能力：

| 动作 | Action id | Surface id | 说明 |
| --- | --- | --- | --- |
| 系统信息 | `flick.plugin.host_info.info` | `info` | 三层展示主机型号、系统 / 运行信息、软件信息、硬件信息 |
| IP 信息 | `flick.plugin.host_info.ip` | `ip` | 展示内网、公网、国外 IP 以及全部网络接口 |

| 能力 | Capability id | 说明 |
| --- | --- | --- |
| 主机信息快照 | `com.flick.host_info.system_report` | 采集一次主机软硬件与网络信息，以 JSON 数据返回，不打开界面（供其它插件调用） |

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

## 运行形态

**进程外插件**：动作、能力处理器与两张自绘 Surface 全部跑在插件自己的进程里
（入口 `src/main.rs` → `flick_plugin_runner::run`），生命周期完全由宿主控制。
宿主读随包分发的 `manifest.toml` 发现动作与能力：

- 动作调用经 `PluginCall::RunAction` 送进来执行，执行完打开对应 Surface；
- 能力调用经 `PluginCall::RunCapability` 送进来执行，由 `SystemReportCapability`
  返回 JSON 快照（内置探针 `flick.builtin.probe` 是已知调用方）；
- 界面由插件进程自己开窗渲染，宿主只收 `Hello` 里的 Surface 元数据。

两槽采集快照（系统信息 / IP 信息）都是**进程内**传递的：动作执行时把结果按
token 放进单槽缓存，Surface 参数只带 token，视图开窗后直接取回，不走 JSON 往返。

## 构建与测试

依赖全部在本仓库内（`flick_plugin/crates/*`）：只 clone 本仓库就能写完这个进程插件。

```bash
# 在插件目录（plugins/flick-plugin-host_info/）
cargo test --features ui
cargo build --features ui          # 产物 target/debug/flick-plugin-host_info
cargo build --release --features ui
```

`ui` 特性打开 gpui 视图（bin 必需）；只消费清单 / 动作 / 能力时可以不切。

打包脚本在仓库根的 `scripts/pack-plugin.sh`（`--debug` / `--release`），
产出 `dist/<插件 id>-<版本>-<profile>.fp`，包内形状 `<id>/<id>` + `<id>/manifest.toml`。

## 安装

装到宿主配置目录下，与 `manifest.toml` 同目录放同名可执行文件：

```text
<config>/plugins/sub_process/flick.plugin.host_info/
├── flick.plugin.host_info     # 可执行文件
└── manifest.toml
```

## 平台支持

- **Linux**：完整实现。
- **macOS / Windows**：`platform/macos.rs`、`platform/windows.rs` 为占位实现。

## License

本仓库的 `LICENSE` 文件为准。
