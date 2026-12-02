//! 声明式 Surface 回退内容。
//!
//! 当宿主无法提供原生 GPUI 视图时，用纯数据的 [`SurfaceContent`] 呈现同样的三层信息，
//! 保证插件在任何宿主上都能给出结果。原生宿主会优先使用 [`crate::native`] 的自绘界面。

use flick_domain::{SurfaceContent, SurfaceNode, SURFACE_SCHEMA_VERSION};

use crate::ip::{display_address, ip_only, IpReport};
use crate::report::SystemReport;

/// 构造一个键值行节点。
fn kv(key: impl Into<String>, value: impl Into<String>) -> SurfaceNode {
    SurfaceNode::KeyValue {
        id: None,
        key: key.into(),
        value: value.into(),
    }
}

/// 构造一个文本行节点。
fn text(t: impl Into<String>, muted: bool) -> SurfaceNode {
    SurfaceNode::Text {
        id: None,
        text: t.into(),
        muted,
    }
}

/// 构造一个分区节点。
fn section(title: &str, children: Vec<SurfaceNode>) -> SurfaceNode {
    SurfaceNode::Section {
        id: None,
        title: Some(title.to_string()),
        children,
    }
}

/// 将字符串列表展开为多个文本子节点；空列表给出“未知”。
fn list_children(items: &[String]) -> Vec<SurfaceNode> {
    if items.is_empty() {
        vec![text("未知", true)]
    } else {
        items.iter().map(|s| text(s.clone(), false)).collect()
    }
}

/// 依据采集结果构造声明式回退 Surface。
pub fn fallback_surface(r: &SystemReport) -> SurfaceContent {
    // 第一层：主机 / 系统 / 运行
    let mut layer1 = vec![
        kv("主机型号", r.host_model.clone()),
        kv("厂商", r.host_vendor.clone()),
        kv("操作系统", format!("{} {}", r.os_name, r.os_version)),
        kv("内核", r.kernel.clone()),
        kv("架构", r.arch.clone()),
        kv("桌面环境", r.desktop.clone()),
        kv("窗口管理器", r.wm.clone()),
        kv("运行时长", r.uptime.clone()),
        kv(
            "内存",
            format!(
                "{:.1} / {:.1} GB ({:.0}%)",
                r.memory_used_gib, r.memory_total_gib, r.memory_percent
            ),
        ),
        kv(
            "Swap",
            format!(
                "{:.1} / {:.1} GB ({:.0}%)",
                r.swap_used_gib, r.swap_total_gib, r.swap_percent
            ),
        ),
        kv(
            "电池",
            if r.has_battery {
                format!("{:.0}% · {}", r.battery_percent, r.battery_status)
            } else {
                "无电池".to_string()
            },
        ),
    ];

    // 主板型号 / 固件版本（探测到时补充）。
    if !r.board.is_empty() {
        layer1.insert(2, kv("主板型号", r.board.clone()));
    }
    if !r.firmware.is_empty() {
        layer1.insert(2, kv("固件版本", r.firmware.clone()));
    }

    // 第二层：软件
    let software = vec![
        kv("软件包", r.packages.clone()),
        kv("Shell", r.shell.clone()),
        kv("字体", r.fonts.clone()),
        kv("终端", r.terminal.clone()),
        kv("终端字体", r.terminal_font.clone()),
        kv("区域", r.locale.clone()),
    ];

    // 第三层：硬件
    let mut hardware = vec![kv("处理器", r.cpu.clone()), kv("内存", r.memory_hw.clone())];
    let mut gpu = vec![kv("显卡", "")];
    gpu.extend(list_children(&r.gpus));
    hardware.extend(gpu);
    let mut disk = vec![kv("硬盘", "")];
    disk.extend(list_children(&r.disks));
    hardware.extend(disk);
    let mut net = vec![kv("网卡", "")];
    net.extend(list_children(&r.networks));
    hardware.extend(net);
    let mut disp = vec![kv("显示器", "")];
    disp.extend(list_children(&r.displays));
    hardware.extend(disp);

    SurfaceContent {
        schema_version: SURFACE_SCHEMA_VERSION,
        title: Some("系统信息".to_string()),
        body: vec![
            section("主机与系统", layer1),
            section("软件信息", software),
            section("硬件信息", hardware),
        ],
    }
}

/// 依据 IP 采集结果构造声明式回退 Surface（上层概览 + 下层接口列表）。
pub fn fallback_surface_ip(r: &IpReport) -> SurfaceContent {
    // 尚未拿到网络地理信息时用占位文案，避免把空字符串展示成「没有网络」。
    let placeholder = |value: &str| {
        if r.pending && value.trim().is_empty() {
            "查询中…".to_string()
        } else {
            value.to_string()
        }
    };
    // 上层：网络概览
    let mut overview = vec![
        kv("内网 IPv4", ip_only(&r.lan_ipv4)),
        kv("内网 IPv6", r.lan_ipv6.clone()),
        kv("内网接口", r.lan_interface.clone()),
        kv("公网 IP", placeholder(&r.public_ip)),
        kv(
            "公网地址",
            placeholder(&display_address(&r.public_addr, &r.public_flag)),
        ),
        kv("公网运营商", placeholder(&r.public_isp)),
        kv("国外 IP", placeholder(&r.foreign_ip)),
        kv(
            "国外地址",
            placeholder(&display_address(&r.foreign_addr, &r.foreign_flag)),
        ),
        kv("国外运营商", placeholder(&r.foreign_isp)),
    ];
    // 仍在后台补齐时补一行状态说明，完整结果不额外加噪。
    if r.pending {
        overview.push(kv("状态", "网络信息查询中…"));
    }

    // 下层：每个接口只展示 IPv4 / IPv6 / MAC，并附带接口含义。
    let mut ifaces: Vec<SurfaceNode> = Vec::new();
    for i in &r.interfaces {
        ifaces.push(kv(
            format!("{} · {} · {}", i.name, i.kind, i.state),
            i.driver.clone(),
        ));
        ifaces.push(kv(
            "IPv4",
            if i.ipv4.is_empty() {
                "未分配".to_string()
            } else {
                i.ipv4.join(", ")
            },
        ));
        ifaces.push(kv(
            "IPv6",
            if i.ipv6.is_empty() {
                "未分配".to_string()
            } else {
                i.ipv6.join(", ")
            },
        ));
        ifaces.push(kv(
            "MAC",
            if i.mac.is_empty() {
                "无".to_string()
            } else {
                i.mac.clone()
            },
        ));
        ifaces.push(SurfaceNode::Divider { id: None });
    }
    if ifaces.is_empty() {
        ifaces.push(text("未检测到网络接口", true));
    } else {
        // 去掉最后一个多余分隔线。
        ifaces.pop();
    }

    SurfaceContent {
        schema_version: SURFACE_SCHEMA_VERSION,
        title: Some("IP 信息".to_string()),
        body: vec![section("网络概览", overview), section("网络接口", ifaces)],
    }
}
