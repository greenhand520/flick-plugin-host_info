//! 主机信息采集：只依赖标准库与 `serde_json`。
//!
//! 通过读取 `/proc`、`/sys` 以及调用若干只读系统命令（lspci/lsblk/xrandr/
//! gsettings/pacman 等），尽量在不依赖 root 的前提下采集完整的软硬件信息。
//! 任一探针失败时回退为安全默认值，保证界面始终可渲染。
//! 参考项目：https://github.com/l1a/retch.git

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

/// 主机信息的完整快照（打开面板时采样一次，非实时）。
#[derive(Clone, Debug, Default)]
pub struct SystemReport {
    /// 操作系统名称（如 `Arch Linux`）。
    pub os_name: String,
    /// 操作系统版本号（如 `rolling` / `24.04`）。
    pub os_version: String,
    /// 主机型号全称（含厂商）。
    pub host_model: String,
    /// 厂商名（如 `Dell/ASUS`）。
    pub host_vendor: String,
    /// 设备名称（主机名）。
    pub hostname: String,
    /// 内核版本。
    pub kernel: String,
    /// 架构（如 `x86_64`）。
    pub arch: String,
    /// 主板型号。
    pub board: String,
    /// 固件 / BIOS 版本。
    pub firmware: String,
    /// 桌面环境（如 `GNOME`）。
    pub desktop: String,
    /// 窗口管理器（如 `Mutter`）。
    pub wm: String,
    /// 登录 Shell。
    pub shell: String,
    /// 软件包概览（如 `1111 (pacman)`）。
    pub packages: String,
    /// 界面字体（如 `Adwaita Sans (11pt) [GTK2/3/4]`）。
    pub fonts: String,
    /// 终端程序（如 `Ptyxis 50.1`）。
    pub terminal: String,
    /// 终端等宽字体（如 `Adwaita Mono (11pt)`）。
    pub terminal_font: String,
    /// 区域设置（如 `zh_CN.UTF-8`）。
    pub locale: String,
    /// 运行时长的人类可读文本。
    pub uptime: String,
    /// 已用内存（GiB）。
    pub memory_used_gib: f64,
    /// 内存总量（GiB）。
    pub memory_total_gib: f64,
    /// 内存占用百分比（0-100）。
    pub memory_percent: f64,
    /// 已用 Swap（GiB）。
    pub swap_used_gib: f64,
    /// Swap 总量（GiB）。
    pub swap_total_gib: f64,
    /// Swap 占用百分比（0-100）。
    pub swap_percent: f64,
    /// 是否检测到电池。
    pub has_battery: bool,
    /// 电池电量百分比（0-100）。
    pub battery_percent: f64,
    /// 电池状态（Charging / Discharging / Full 等）。
    pub battery_status: String,
    /// 处理器描述（如 `AMD Core i7 8840HS (32) @ 5.14 GHz`）。
    pub cpu: String,
    /// 内存硬件描述（如 `64GB DDR5 6000MT/s(32GB+32GB)`）。
    pub memory_hw: String,
    /// 显卡列表（每项形如 `GPU 1: NVIDIA ... [Discrete]`）。
    pub gpus: Vec<String>,
    /// 硬盘列表。
    pub disks: Vec<String>,
    /// 网卡列表。
    pub networks: Vec<String>,
    /// 显示器列表。
    pub displays: Vec<String>,
}

impl SystemReport {
    /// 采集当前主机信息。
    pub fn collect() -> Self {
        let (os_name, os_version) = os_release();
        // 整机厂商：先按 DMI 占位串过滤，再规范品牌名（如 DELL→Dell）。
        let host_vendor_raw = dmi_field("sys_vendor").unwrap_or_default();
        let host_vendor = normalize_vendor(&host_vendor_raw);
        let hostname = hostname();
        // 整机型号：优先 product_version（营销名），无效则回退 product_name。
        let host_model = dmi_field("product_version")
            .or_else(|| dmi_field("product_name"))
            .unwrap_or_default();
        let host_model_full = compose_vendor_model(&host_vendor, &host_model);
        let kernel = read_file("/proc/sys/kernel/osrelease")
            .unwrap_or_default()
            .trim()
            .to_string();
        // 架构取自编译目标三元组中的 ARCH。
        let arch = env::consts::ARCH.to_string();
        // 主板型号：优先拼接厂商 + 型号，缺失则为空。
        let board = {
            let vendor = dmi_field("board_vendor").unwrap_or_default();
            let name = dmi_field("board_name").unwrap_or_default();
            format!("{vendor} {name}").trim().to_string()
        };
        // 固件 / BIOS：厂商 + 版本 (+ 日期) [UEFI]。
        let firmware = firmware_info();
        let (desktop, wm) = desktop_and_wm();
        let shell = shell_name();
        let packages = packages();
        let fonts = fonts();
        let terminal = terminal();
        let terminal_font = terminal_font();
        let locale = locale();
        let uptime = uptime();

        let mem = meminfo_map();
        let total_kb = *mem.get("MemTotal").unwrap_or(&0) as f64;
        let avail_kb = *mem.get("MemAvailable").unwrap_or(&0) as f64;
        let memory_total_gib = total_kb / 1024.0 / 1024.0;
        let memory_used_gib = ((total_kb - avail_kb) / 1024.0 / 1024.0).max(0.0);
        let memory_percent = if total_kb > 0.0 {
            (memory_used_gib / memory_total_gib * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        let swap_total_kb = *mem.get("SwapTotal").unwrap_or(&0) as f64;
        let swap_free_kb = *mem.get("SwapFree").unwrap_or(&0) as f64;
        let swap_total_gib = swap_total_kb / 1024.0 / 1024.0;
        let swap_used_gib = ((swap_total_kb - swap_free_kb) / 1024.0 / 1024.0).max(0.0);
        let swap_percent = if swap_total_kb > 0.0 {
            (swap_used_gib / swap_total_gib * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        let (has_battery, battery_percent, battery_status) = battery();

        Self {
            os_name,
            os_version,
            host_model: if host_model_full.is_empty() {
                "未知".to_string()
            } else {
                host_model_full
            },
            host_vendor,
            hostname,
            kernel,
            arch,
            board,
            firmware,
            desktop,
            wm,
            shell,
            packages,
            fonts,
            terminal,
            terminal_font,
            locale,
            uptime,
            memory_used_gib,
            memory_total_gib,
            memory_percent,
            swap_used_gib,
            swap_total_gib,
            swap_percent,
            has_battery,
            battery_percent,
            battery_status,
            cpu: cpu_info(),
            memory_hw: memory_hw(memory_total_gib),
            gpus: gpus(),
            disks: disks(),
            networks: networks(),
            displays: displays(),
        }
    }

    /// 序列化为 `serde_json::Value`，用于经 Surface 参数传递给原生视图。
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "os_name": self.os_name,
            "os_version": self.os_version,
            "host_model": self.host_model,
            "host_vendor": self.host_vendor,
            "hostname": self.hostname,
            "kernel": self.kernel,
            "arch": self.arch,
            "board": self.board,
            "firmware": self.firmware,
            "desktop": self.desktop,
            "wm": self.wm,
            "shell": self.shell,
            "packages": self.packages,
            "fonts": self.fonts,
            "terminal": self.terminal,
            "terminal_font": self.terminal_font,
            "locale": self.locale,
            "uptime": self.uptime,
            "memory_used_gib": self.memory_used_gib,
            "memory_total_gib": self.memory_total_gib,
            "memory_percent": self.memory_percent,
            "swap_used_gib": self.swap_used_gib,
            "swap_total_gib": self.swap_total_gib,
            "swap_percent": self.swap_percent,
            "has_battery": self.has_battery,
            "battery_percent": self.battery_percent,
            "battery_status": self.battery_status,
            "cpu": self.cpu,
            "memory_hw": self.memory_hw,
            "gpus": self.gpus,
            "disks": self.disks,
            "networks": self.networks,
            "displays": self.displays,
        })
    }

    /// 从 `serde_json::Value` 还原；缺失字段回退为空/零值。
    pub fn from_json(v: &serde_json::Value) -> Self {
        fn s(v: &serde_json::Value, k: &str) -> String {
            v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
        }
        fn f(v: &serde_json::Value, k: &str) -> f64 {
            v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0)
        }
        fn b(v: &serde_json::Value, k: &str) -> bool {
            v.get(k).and_then(|x| x.as_bool()).unwrap_or(false)
        }
        fn arr(v: &serde_json::Value, k: &str) -> Vec<String> {
            v.get(k)
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default()
        }
        Self {
            os_name: s(v, "os_name"),
            os_version: s(v, "os_version"),
            host_model: s(v, "host_model"),
            host_vendor: s(v, "host_vendor"),
            hostname: s(v, "hostname"),
            kernel: s(v, "kernel"),
            arch: s(v, "arch"),
            board: s(v, "board"),
            firmware: s(v, "firmware"),
            desktop: s(v, "desktop"),
            wm: s(v, "wm"),
            shell: s(v, "shell"),
            packages: s(v, "packages"),
            fonts: s(v, "fonts"),
            terminal: s(v, "terminal"),
            terminal_font: s(v, "terminal_font"),
            locale: s(v, "locale"),
            uptime: s(v, "uptime"),
            memory_used_gib: f(v, "memory_used_gib"),
            memory_total_gib: f(v, "memory_total_gib"),
            memory_percent: f(v, "memory_percent"),
            swap_used_gib: f(v, "swap_used_gib"),
            swap_total_gib: f(v, "swap_total_gib"),
            swap_percent: f(v, "swap_percent"),
            has_battery: b(v, "has_battery"),
            battery_percent: f(v, "battery_percent"),
            battery_status: s(v, "battery_status"),
            cpu: s(v, "cpu"),
            memory_hw: s(v, "memory_hw"),
            gpus: arr(v, "gpus"),
            disks: arr(v, "disks"),
            networks: arr(v, "networks"),
            displays: arr(v, "displays"),
        }
    }
}

/// 读取文本文件并去除尾部空白。
/// 读取设备名称（主机名）：优先 `hostname` 命令，其次 `HOSTNAME` 环境变量，最后 `/etc/hostname`。
fn hostname() -> String {
    if let Some(h) = run("hostname", &[]) {
        let h = h.trim().to_string();
        if !h.is_empty() {
            return h;
        }
    }
    if let Ok(h) = env::var("HOSTNAME") {
        let h = h.trim().to_string();
        if !h.is_empty() {
            return h;
        }
    }
    read_file("/etc/hostname")
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn read_file(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

/// 读取二进制文件（用于 EDID）。
fn read_bytes(path: impl AsRef<Path>) -> Option<Vec<u8>> {
    fs::read(path).ok()
}

/// 运行只读命令，成功时返回去除首尾空白的标准输出。
fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(cmd).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

/// 解析 `/etc/os-release`，返回 `(名称, 版本号)`。
fn os_release() -> (String, String) {
    let mut name = String::new();
    let mut version = String::new();
    let mut pretty = String::new();
    if let Ok(text) = fs::read_to_string("/etc/os-release") {
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                let v = v.trim().trim_matches('"').to_string();
                match k.trim() {
                    "NAME" => name = v,
                    "VERSION_ID" => version = v,
                    "PRETTY_NAME" => pretty = v,
                    _ => {}
                }
            }
        }
    }
    if name.is_empty() {
        name = pretty;
    }
    if name.is_empty() {
        name = "Linux".to_string();
    }
    (name, version)
}

/// 读取并校验一个 DMI 字段；占位串（如 `Default string`）视为缺失。
fn dmi_field(name: &str) -> Option<String> {
    let raw = read_file(format!("/sys/devices/virtual/dmi/id/{name}"))?;
    let trimmed = raw.trim();
    if is_valid_dmi_field(trimmed) {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// 判断 DMI 字符串是否为有效值（过滤常见占位串，逻辑参考项目 retch）。
fn is_valid_dmi_field(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty()
        && !matches!(
            t.to_ascii_lowercase().as_str(),
            "default string"
                | "to be filled by o.e.m."
                | "system product name"
                | "system version"
                | "none"
                | "n/a"
                | "unknown"
                | "not specified"
                | "not applicable"
        )
}

/// 组合厂商与型号；型号已以厂商名开头时不重复添加厂商。
fn compose_vendor_model(vendor: &str, model: &str) -> String {
    let v = vendor.trim();
    let m = model.trim();
    match (v.is_empty(), m.is_empty()) {
        (true, true) => String::new(),
        (true, false) => m.to_string(),
        (false, true) => v.to_string(),
        (false, false) => {
            if m.to_lowercase().starts_with(&v.to_lowercase()) {
                m.to_string()
            } else {
                format!("{v} {m}")
            }
        }
    }
}

/// 汇总 BIOS/固件信息：`厂商 版本 (日期) [UEFI]`（日期与 UEFI 标记按可用性追加）。
fn firmware_info() -> String {
    let vendor = dmi_field("bios_vendor").unwrap_or_default();
    let version = dmi_field("bios_version").unwrap_or_default();
    let date = dmi_field("bios_date").unwrap_or_default();
    let is_uefi = std::path::Path::new("/sys/firmware/efi").exists();

    let mut out = format!("{vendor} {version}").trim().to_string();
    if !date.is_empty() {
        if out.is_empty() {
            out = date;
        } else {
            out = format!("{out} ({date})");
        }
    }
    if is_uefi {
        out.push_str(" [UEFI]");
    }
    out
}

/// 将 DMI 厂商字符串规范化为简短品牌名。
fn normalize_vendor(raw: &str) -> String {
    let lower = raw.to_lowercase();
    if lower.contains("lenovo") {
        "Lenovo".to_string()
    } else if lower.contains("asus") {
        "ASUS".to_string()
    } else if lower.contains("dell") {
        "Dell".to_string()
    } else if lower.contains("hewlett") || lower.contains("hp") {
        "HP".to_string()
    } else if lower.contains("acer") {
        "Acer".to_string()
    } else if lower.contains("micro-star") || lower.contains("msi") {
        "MSI".to_string()
    } else if lower.contains("apple") {
        "Apple".to_string()
    } else {
        let trimmed = raw.trim();
        let mut chars = trimmed.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            None => String::new(),
        }
    }
}

/// 根据环境变量推断桌面环境与窗口管理器。
fn desktop_and_wm() -> (String, String) {
    let raw = env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| env::var("XDG_SESSION_DESKTOP").ok().filter(|s| !s.is_empty()))
        .or_else(|| env::var("DESKTOP_SESSION").ok().filter(|s| !s.is_empty()))
        .unwrap_or_default();
    let lower = raw.to_lowercase();
    let (desktop, wm) = if lower.contains("gnome") || lower.contains("unity") {
        ("GNOME", "Mutter")
    } else if lower.contains("kde") || lower.contains("plasma") {
        ("KDE Plasma", "KWin")
    } else if lower.contains("xfce") {
        ("XFCE", "Xfwm4")
    } else if lower.contains("cinnamon") {
        ("Cinnamon", "Muffin")
    } else if lower.contains("mate") {
        ("MATE", "Marco")
    } else if lower.contains("budgie") {
        ("Budgie", "Mutter")
    } else if lower.contains("hyprland") {
        ("Hyprland", "Hyprland")
    } else if lower.contains("sway") {
        ("Sway", "Sway")
    } else if lower.contains("i3") {
        ("i3", "i3")
    } else if lower.contains("lxqt") {
        ("LXQt", "Openbox")
    } else if lower.contains("deepin") {
        ("Deepin", "KWin")
    } else {
        ("", "")
    };
    if desktop.is_empty() {
        // 回退：尝试 wmctrl 读取窗口管理器。
        let fallback = run("wmctrl", &["-m"])
            .and_then(|out| {
                out.lines()
                    .find(|l| l.to_lowercase().contains("name:"))
                    .map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string())
            })
            .unwrap_or_default();
        let d = if raw.is_empty() {
            "未知".to_string()
        } else {
            raw.clone()
        };
        let w = if fallback.is_empty() {
            if d == "未知" {
                "未知".to_string()
            } else {
                d.clone()
            }
        } else {
            fallback
        };
        return (d, w);
    }
    // 尽量补上桌面环境的版本号（如 `GNOME 46.2`）。
    let desktop_full = match desktop_version(desktop) {
        Some(v) => format!("{desktop} {v}"),
        None => desktop.to_string(),
    };
    (desktop_full, wm.to_string())
}

/// 探测桌面环境的版本号。
fn desktop_version(desktop: &str) -> Option<String> {
    let (cmd, args): (&str, &[&str]) = match desktop {
        "GNOME" => ("gnome-shell", &["--version"]),
        "KDE Plasma" => ("plasmashell", &["--version"]),
        "XFCE" => ("xfce4-session", &["--version"]),
        "Cinnamon" => ("cinnamon", &["--version"]),
        "MATE" => ("mate-session", &["--version"]),
        "Budgie" => ("budgie-desktop", &["--version"]),
        _ => return None,
    };
    run(cmd, args)
        .and_then(|out| out.lines().next().map(|l| l.trim().to_string()))
        .and_then(|line| extract_version(&line))
}

/// 登录 Shell 名称。
fn shell_name() -> String {
    env::var("SHELL")
        .ok()
        .and_then(|s| {
            Path::new(&s)
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "未知".to_string())
}

/// 统计目录下的可见子目录数量（跳过隐藏项）。
fn count_visible_dirs(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(|e| e.ok())
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .count()
}

/// 判断 Flatpak 部署目录是否为活跃安装（存在 `current` 链接或 `<arch>/<branch>/active`）。
fn is_active_flatpak_entry(id_dir: &Path) -> bool {
    if id_dir.join("current").symlink_metadata().is_ok() {
        return true;
    }
    let Ok(archs) = fs::read_dir(id_dir) else {
        return false;
    };
    for arch in archs.flatten() {
        let Ok(branches) = fs::read_dir(arch.path()) else {
            continue;
        };
        for branch in branches.flatten() {
            if branch.path().join("active").symlink_metadata().is_ok() {
                return true;
            }
        }
    }
    false
}

/// 统计 Flatpak 活跃安装数量（跳过卸载残留）。
fn count_active_flatpaks(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(|e| e.ok())
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter(|e| is_active_flatpak_entry(&e.path()))
        .count()
}

/// 将各包管理器计数格式化为概览，如 `1563 (pacman)` 或 `191 (183 pacman, 8 flatpak)`。
fn format_package_counts(counts: &[(&str, usize)]) -> Option<String> {
    let active: Vec<(&str, usize)> = counts.iter().copied().filter(|(_, c)| *c > 0).collect();
    match active.as_slice() {
        [] => None,
        [(mgr, count)] => Some(format!("{count} ({mgr})")),
        many => {
            let total: usize = many.iter().map(|(_, c)| *c).sum();
            let detail: Vec<String> = many.iter().map(|(m, c)| format!("{c} {m}")).collect();
            Some(format!("{total} ({})", detail.join(", ")))
        }
    }
}

/// 软件包数量与所用包管理器。
///
/// 参考 retch 的做法：优先直接统计各包管理器本地数据库目录，而不是调用
/// `pacman -Q` 之类的命令——无需子进程、无需 sudo，且对应二进制缺失时仍可用。
fn packages() -> String {
    let mut counts: Vec<(&str, usize)> = Vec::new();

    // pacman（Arch）：/var/lib/pacman/local 下每个已安装包对应一个目录。
    let pacman = count_visible_dirs(Path::new("/var/lib/pacman/local"));
    if pacman > 0 {
        counts.push(("pacman", pacman));
    }
    // dpkg（Debian/Ubuntu）：/var/lib/dpkg/info 下每个包对应一个 .list 文件。
    if let Ok(entries) = fs::read_dir("/var/lib/dpkg/info") {
        let n = entries
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.path()
                    .extension()
                    .is_some_and(|ext| ext == std::ffi::OsStr::new("list"))
            })
            .count();
        if n > 0 {
            counts.push(("dpkg", n));
        }
    }
    // portage（Gentoo）：/var/db/pkg/<category>/<pkg>。
    if let Ok(entries) = fs::read_dir("/var/db/pkg") {
        let n: usize = entries
            .filter_map(|e| e.ok())
            .map(|e| count_visible_dirs(&e.path()))
            .sum();
        if n > 0 {
            counts.push(("portage", n));
        }
    }
    // xbps（Void）：/var/db/xbps 下的 *.plist（排除 pkgdb-*）。
    if let Ok(entries) = fs::read_dir("/var/db/xbps") {
        let n = entries
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.path()
                    .extension()
                    .is_some_and(|ext| ext == std::ffi::OsStr::new("plist"))
                    && !e.file_name().to_string_lossy().starts_with("pkgdb-")
            })
            .count();
        if n > 0 {
            counts.push(("xbps", n));
        }
    }
    // rpm（Fedora/RHEL/openSUSE）：本地 sqlite 读取需额外依赖，回退到 `rpm -qa`。
    if Path::new("/var/lib/rpm").exists() {
        if let Some(out) = run("rpm", &["-qa"]) {
            let n = out.lines().filter(|l| !l.trim().is_empty()).count();
            if n > 0 {
                counts.push(("rpm", n));
            }
        }
    }
    // flatpak：系统级 + 用户级 app/runtime 的活跃部署。
    let mut flatpak = count_active_flatpaks(Path::new("/var/lib/flatpak/app"))
        + count_active_flatpaks(Path::new("/var/lib/flatpak/runtime"));
    if let Ok(home) = env::var("HOME") {
        let user_fp = Path::new(&home).join(".local/share/flatpak");
        flatpak += count_active_flatpaks(&user_fp.join("app"))
            + count_active_flatpaks(&user_fp.join("runtime"));
    }
    if flatpak > 0 {
        counts.push(("flatpak", flatpak));
    }

    format_package_counts(&counts).unwrap_or_else(|| "未知".to_string())
}

/// 将 gsettings / GTK 字体值（如 `Adwaita Sans 11`）解析为 `Adwaita Sans (11pt)`。
fn parse_gsettings_font(raw: &str) -> Option<String> {
    let v = raw.trim().trim_matches('\'').trim_matches('"').trim();
    if v.is_empty() {
        return None;
    }
    if let Some((family, size)) = v.rsplit_once(' ') {
        if !size.is_empty() && size.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return Some(format!("{family} ({size}pt)"));
        }
    }
    Some(v.to_string())
}

/// 从 INI 文本中读取指定键的值（去除首尾引号）。
fn parse_ini_key(contents: &str, key: &str) -> Option<String> {
    for line in contents.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(rest) = line.strip_prefix(key) {
            if let Some(v) = rest.trim_start().strip_prefix('=') {
                let v = v.trim().trim_matches('"').trim_matches('\'').trim();
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

/// 读取 GTK 设置（依次尝试 gtk-4.0/3.0/2.0 的 settings.ini 与 ~/.gtkrc-2.0）。
///
/// 相比仅用 `gsettings`，此方式在非 GNOME 的 GTK 桌面（XFCE/Cinnamon/MATE 等）同样有效。
fn get_gtk_setting(key: &str) -> Option<String> {
    let home = env::var("HOME").ok()?;
    let home = std::path::PathBuf::from(home);
    let paths = [
        home.join(".config/gtk-4.0/settings.ini"),
        home.join(".config/gtk-3.0/settings.ini"),
        home.join(".config/gtk-2.0/settings.ini"),
        home.join(".gtkrc-2.0"),
    ];
    for path in &paths {
        if let Some(contents) = read_file(path) {
            if let Some(v) = parse_ini_key(&contents, key) {
                return Some(v);
            }
        }
    }
    None
}

/// 读取 kdeglobals 中某个字体键并格式化为 `Name (Sizept)`（如 `Noto Sans,10,...`）。
fn get_kde_font_key(key: &str) -> Option<String> {
    let home = env::var("HOME").ok()?;
    let contents = read_file(Path::new(&home).join(".config/kdeglobals"))?;
    let raw = parse_ini_key(&contents, key)?;
    let mut parts = raw.split(',');
    let name = parts.next()?.trim();
    let size = parts.next().map(|s| s.trim().to_string());
    if name.is_empty() {
        return None;
    }
    match size {
        Some(s) if !s.is_empty() => Some(format!("{name} ({s}pt)")),
        _ => Some(name.to_string()),
    }
}

/// 当前桌面环境是否为 KDE/Plasma（决定字体组合的优先顺序）。
fn is_kde_session() -> bool {
    let de = env::var("XDG_CURRENT_DESKTOP")
        .or_else(|_| env::var("DESKTOP_SESSION"))
        .unwrap_or_default()
        .to_lowercase();
    de.contains("kde") || de.contains("plasma")
}

/// 界面字体：GTK（settings.ini，回退 gsettings）与 Qt（kdeglobals）双通道，跨桌面环境有效。
fn fonts() -> String {
    let gtk_font = get_gtk_setting("gtk-font-name")
        .and_then(|r| parse_gsettings_font(&r))
        .or_else(|| {
            run(
                "gsettings",
                &["get", "org.gnome.desktop.interface", "font-name"],
            )
            .and_then(|r| parse_gsettings_font(&r))
        });
    let qt_font = get_kde_font_key("font");

    let gtk_label = gtk_font.map(|f| format!("{f} [GTK2/3/4]"));
    let qt_label = qt_font.map(|f| format!("{f} [Qt]"));

    match (is_kde_session(), gtk_label, qt_label) {
        (_, None, None) => "未知".to_string(),
        (true, g, q) => [q, g]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", "),
        (false, g, q) => [g, q]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// 终端等宽字体：gsettings → kdeglobals(`fixed`) → fc-match monospace 逐级回退。
fn terminal_font() -> String {
    if let Some(f) = run(
        "gsettings",
        &["get", "org.gnome.desktop.interface", "monospace-font-name"],
    )
    .and_then(|r| parse_gsettings_font(&r))
    {
        return f;
    }
    if let Some(f) = get_kde_font_key("fixed") {
        return f;
    }
    if let Some(out) = run("fc-match", &["monospace"]) {
        if let Some(start) = out.find('"') {
            if let Some(end) = out[start + 1..].find('"') {
                let fam = &out[start + 1..start + 1 + end];
                if !fam.is_empty() {
                    return fam.to_string();
                }
            }
        }
    }
    "未知".to_string()
}

/// 从任意字符串中提取第一个版本号片段。
fn extract_version(s: &str) -> Option<String> {
    for tok in s.split_whitespace() {
        if tok.chars().any(|c| c.is_ascii_digit()) {
            let clean: String = tok
                .trim_matches(|c: char| !c.is_ascii_digit() && c != '.')
                .to_string();
            if !clean.is_empty() && clean.chars().any(|c| c.is_ascii_digit()) {
                return Some(clean);
            }
        }
    }
    None
}

/// 常见终端进程名到展示名的映射。
fn terminal_display_name(comm: &str) -> Option<&'static str> {
    let c = comm.to_lowercase();
    let name = if c.starts_with("ptyxis") {
        "Ptyxis"
    } else if c.starts_with("gnome-terminal") {
        "GNOME Terminal"
    } else if c.starts_with("konsole") {
        "Konsole"
    } else if c.starts_with("kitty") {
        "Kitty"
    } else if c.starts_with("alacritty") {
        "Alacritty"
    } else if c.starts_with("foot") {
        "Foot"
    } else if c.starts_with("wezterm") {
        "WezTerm"
    } else if c.starts_with("tilix") {
        "Tilix"
    } else if c.starts_with("xfce4-terminal") {
        "Xfce Terminal"
    } else if c.starts_with("lxterminal") {
        "LXTerminal"
    } else if c.starts_with("xterm") {
        "XTerm"
    } else {
        return None;
    };
    Some(name)
}

/// 沿进程祖先链查找识别到的终端程序，返回 `(展示名, 可执行名)`。
fn detect_terminal_by_ancestors() -> Option<(&'static str, String)> {
    let mut pid = std::process::id();
    for _ in 0..10 {
        let comm = read_file(format!("/proc/{pid}/comm"))?;
        if let Some(name) = terminal_display_name(&comm) {
            return Some((name, comm.to_lowercase()));
        }
        let status = read_file(format!("/proc/{pid}/status"))?;
        let ppid = status
            .lines()
            .find_map(|l| l.strip_prefix("PPid:"))
            .and_then(|v| v.trim().parse::<u32>().ok())?;
        if ppid <= 1 || ppid == pid {
            break;
        }
        pid = ppid;
    }
    None
}

/// 终端程序名与版本。
fn terminal() -> String {
    // 1) 优先使用显式环境变量。
    if let Some(p) = env::var("TERM_PROGRAM").ok().filter(|s| !s.is_empty()) {
        let version = run(&p, &["--version"])
            .or_else(|| run(&p.to_lowercase(), &["--version"]))
            .and_then(|out| out.lines().next().map(|l| l.trim().to_string()))
            .and_then(|line| extract_version(&line));
        return match version {
            Some(v) => format!("{p} {v}"),
            None => p,
        };
    }
    // 2) 沿进程祖先链识别常见终端程序。
    if let Some((name, exe)) = detect_terminal_by_ancestors() {
        let version = run(&exe, &["--version"])
            .and_then(|out| out.lines().next().map(|l| l.trim().to_string()))
            .and_then(|line| extract_version(&line));
        return match version {
            Some(v) => format!("{name} {v}"),
            None => name.to_string(),
        };
    }
    // 3) 退化到 $TERM。
    match env::var("TERM") {
        Ok(t) if !t.is_empty() => t,
        _ => "未知".to_string(),
    }
}

/// 区域设置。
fn locale() -> String {
    env::var("LC_ALL")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| env::var("LANG").ok().filter(|s| !s.is_empty()))
        .or_else(|| env::var("LANGUAGE").ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "未知".to_string())
}

/// 运行时长的人类可读文本。
fn uptime() -> String {
    if let Some(t) = read_file("/proc/uptime") {
        if let Some(secs) = t
            .split_whitespace()
            .next()
            .and_then(|x| x.parse::<f64>().ok())
        {
            let total = secs as u64;
            let d = total / 86400;
            let h = (total % 86400) / 3600;
            let m = (total % 3600) / 60;
            if d > 0 {
                return format!("{d} 天 {h} 小时 {m} 分");
            }
            if h > 0 {
                return format!("{h} 小时 {m} 分");
            }
            return format!("{m} 分");
        }
    }
    "未知".to_string()
}

/// 解析 `/proc/meminfo` 为「字段 => kB」映射。
fn meminfo_map() -> HashMap<String, u64> {
    let mut map = HashMap::new();
    if let Ok(text) = fs::read_to_string("/proc/meminfo") {
        for line in text.lines() {
            if let Some((k, v)) = line.split_once(':') {
                let kb = v
                    .trim()
                    .split_whitespace()
                    .next()
                    .and_then(|x| x.parse::<u64>().ok())
                    .unwrap_or(0);
                map.insert(k.trim().to_string(), kb);
            }
        }
    }
    map
}

/// 电池信息：`(是否存在, 电量百分比, 状态)`。
fn battery() -> (bool, f64, String) {
    if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
        for entry in entries.flatten() {
            let p = entry.path();
            let ty = read_file(p.join("type")).unwrap_or_default();
            if ty != "Battery" {
                continue;
            }
            let cap = read_file(p.join("capacity"))
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.0);
            let status = read_file(p.join("status")).unwrap_or_default();
            return (true, cap, status);
        }
    }
    (false, 0.0, "无电池".to_string())
}

/// 处理器描述：型号、线程数、最大频率。
fn cpu_info() -> String {
    let model = read_file("/proc/cpuinfo")
        .and_then(|t| {
            t.lines().find_map(|l| {
                let (k, v) = l.split_once(':')?;
                if k.trim() == "model name" {
                    // 去掉 “with Radeon Graphics” 之类的后缀，仅保留型号主干。
                    let raw = v.trim();
                    let short = raw.split(" with ").next().unwrap_or(raw).trim();
                    Some(short.to_string())
                } else {
                    None
                }
            })
        })
        .unwrap_or_else(|| "未知处理器".to_string());
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);
    let freq = read_file("/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq")
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| {
            read_file("/sys/devices/system/cpu/cpu0/cpufreq/scaling_max_freq")
                .and_then(|s| s.parse::<f64>().ok())
        })
        .map(|khz| khz / 1_000_000.0);
    match freq {
        Some(f) => format!("{model} ({threads}) @ {f:.2} GHz"),
        None => format!("{model} ({threads})"),
    }
}

/// 内存硬件描述：优先 dmidecode（需要权限），失败时回退到容量概览。
/// 单条内存信息。
struct DimmSlot {
    /// 容量（MiB）。
    size_mb: u64,
    /// 内存类型（如 `DDR5` / `LPDDR5`）。
    mem_type: String,
    /// 标称频率（MT/s）。
    speed_mt: Option<u64>,
    /// 实际运行频率（MT/s）。
    configured_speed_mt: Option<u64>,
    /// 厂商。
    vendor: Option<String>,
}

/// 清理内存厂商串，过滤占位值（全 0/F 填充、Unknown、Not Specified 等）。
fn clean_memory_vendor(raw: &str) -> Option<String> {
    let v = raw.trim();
    if v.is_empty()
        || v.eq_ignore_ascii_case("unknown")
        || v.eq_ignore_ascii_case("not specified")
        || v.eq_ignore_ascii_case("no dimm")
        || v.eq_ignore_ascii_case("empty")
        || v.chars().all(|c| c == '0' || c == 'F' || c == 'f')
    {
        None
    } else {
        Some(v.to_string())
    }
}

/// 解析 systemd-udev 的 `/run/udev/data/+dmi:id` 内存数据库为内存条列表。
///
/// 该文件由 udev 的 `memory_id` builtin 在启动时写入、对普通用户可读，
/// 因此无需 root、也无需 fork `dmidecode`（与参考项目 retch 一致）。
fn parse_udev_dmi_memory(content: &str) -> Vec<DimmSlot> {
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Raw {
        present: Option<bool>,
        size_bytes: Option<u64>,
        mem_type: String,
        speed_mt: Option<u64>,
        configured_speed_mt: Option<u64>,
        vendor: Option<String>,
    }

    let mut devices: BTreeMap<u32, Raw> = BTreeMap::new();
    for line in content.lines() {
        let Some(rest) = line.trim().strip_prefix("E:MEMORY_DEVICE_") else {
            continue;
        };
        let Some((idx_str, prop)) = rest.split_once('_') else {
            continue;
        };
        let Ok(idx) = idx_str.parse::<u32>() else {
            continue;
        };
        let Some((key, val)) = prop.split_once('=') else {
            continue;
        };
        let val = val.trim();
        let entry = devices.entry(idx).or_default();
        match key {
            "PRESENT" => entry.present = Some(val != "0"),
            "SIZE" | "VOLATILE_SIZE" => {
                if entry.size_bytes.is_none() {
                    if let Ok(bytes) = val.parse::<u64>() {
                        if bytes > 0 {
                            entry.size_bytes = Some(bytes);
                        }
                    }
                }
            }
            "TYPE" => {
                if !val.is_empty() && !val.eq_ignore_ascii_case("unknown") {
                    entry.mem_type = val.to_string();
                }
            }
            "SPEED_MTS" => entry.speed_mt = val.parse::<u64>().ok().filter(|&v| v > 0),
            "CONFIGURED_SPEED_MTS" => {
                entry.configured_speed_mt = val.parse::<u64>().ok().filter(|&v| v > 0)
            }
            "MANUFACTURER" => entry.vendor = clean_memory_vendor(val),
            _ => {}
        }
    }

    devices
        .into_values()
        .filter_map(|dev| {
            if dev.present == Some(false) {
                return None;
            }
            let size_mb = dev.size_bytes? / (1024 * 1024);
            if size_mb == 0 {
                return None;
            }
            Some(DimmSlot {
                size_mb,
                mem_type: dev.mem_type,
                speed_mt: dev.speed_mt,
                configured_speed_mt: dev.configured_speed_mt,
                vendor: dev.vendor,
            })
        })
        .collect()
}

/// 将内存条列表格式化为 `厂商 总容量 类型 频率(每槽容量...)`。
///
/// 例：`16GB DDR4 3200MHz(8GB+8GB)`。
fn format_dimm_slots(slots: &[DimmSlot]) -> Option<String> {
    if slots.is_empty() {
        return None;
    }
    let total_mb: u64 = slots.iter().map(|s| s.size_mb).sum();
    let total_gb = total_mb / 1024;
    let mem_type = slots
        .iter()
        .map(|s| s.mem_type.trim())
        .find(|t| !t.is_empty())
        .unwrap_or("");
    // 实际运行频率优先，缺失再用标称频率。
    let speed = slots
        .iter()
        .find_map(|s| s.configured_speed_mt.or(s.speed_mt));
    let vendor = slots
        .iter()
        .find_map(|s| s.vendor.as_deref().map(str::trim))
        .filter(|v| !v.is_empty());
    let per_slot = slots
        .iter()
        .map(|s| format!("{}GB", (s.size_mb as f64 / 1024.0).round() as u64))
        .collect::<Vec<_>>()
        .join("+");

    let mut out = String::new();
    if let Some(v) = vendor {
        out.push_str(v);
        out.push(' ');
    }
    out.push_str(&format!("{total_gb}GB"));
    if !mem_type.is_empty() {
        out.push(' ');
        out.push_str(mem_type);
    }
    if let Some(mt) = speed {
        out.push_str(&format!(" {mt}MHz"));
    }
    if slots.len() > 1 {
        out.push('(');
        out.push_str(&per_slot);
        out.push(')');
    }
    Some(out.trim().to_string())
}

/// 检查能否读取 DMI 表（否则 fork dmidecode 只会失败，白耗时间）。
fn can_read_dmi_tables() -> bool {
    std::fs::File::open("/sys/firmware/dmi/tables/DMI").is_ok()
        || std::fs::File::open("/dev/mem").is_ok()
}

/// 内存硬件描述：优先无 root 的 udev 数据库，回退 dmidecode，最后用 meminfo 容量估算。
fn memory_hw(total_gib: f64) -> String {
    // 1) 无需 root：systemd-udev 的 DMI 内存数据库（含厂商/频率/每槽容量）。
    if let Ok(content) = std::fs::read_to_string("/run/udev/data/+dmi:id") {
        let slots = parse_udev_dmi_memory(&content);
        if let Some(s) = format_dimm_slots(&slots) {
            return s;
        }
    }
    // 2) 回退 dmidecode（需要 root；仅在可读 DMI 表时尝试，避免无谓 fork）。
    if can_read_dmi_tables() {
        let out = run("dmidecode", &["-t", "memory"])
            .or_else(|| run("sudo", &["-n", "dmidecode", "-t", "memory"]));
        if let Some(out) = out {
            let mut dimm_type = String::new();
            let mut speed = String::new();
            let mut manufacturer = String::new();
            let mut sizes: Vec<u64> = Vec::new();
            for line in out.lines() {
                let Some((k, v)) = line.split_once(':') else {
                    continue;
                };
                let k = k.trim();
                let v = v.trim();
                if k == "Manufacturer"
                    && manufacturer.is_empty()
                    && !v.is_empty()
                    && v != "Unknown"
                    && !v.contains("NO DIAGNOSTIC")
                {
                    manufacturer = v.to_string();
                }
                if k == "Type" && v.starts_with("DDR") && dimm_type.is_empty() {
                    dimm_type = v.to_string();
                }
                // 实际运行频率优先于标称频率：Configured Memory Speed 覆盖 Speed。
                if (k == "Configured Memory Speed" || k == "Speed")
                    && (v.contains("MT/s") || v.contains("MHz"))
                {
                    if k == "Configured Memory Speed" || speed.is_empty() {
                        speed = v.to_string();
                    }
                }
                if k == "Size" && v.ends_with("GB") {
                    if let Ok(g) = v.trim_end_matches("GB").trim().parse::<u64>() {
                        sizes.push(g);
                    }
                }
            }
            if !sizes.is_empty() {
                let total: u64 = sizes.iter().sum();
                let parts = sizes
                    .iter()
                    .map(|g| format!("{g}GB"))
                    .collect::<Vec<_>>()
                    .join("+");
                let mut s = manufacturer;
                s.push_str(&format!("{total}GB"));
                if !dimm_type.is_empty() {
                    s.push(' ');
                    s.push_str(&dimm_type);
                }
                if !speed.is_empty() {
                    // 统一展示为 MHz。
                    s.push(' ');
                    s.push_str(&speed.replace("MT/s", "MHz"));
                }
                if sizes.len() > 1 {
                    s.push('(');
                    s.push_str(&parts);
                    s.push(')');
                }
                return s;
            }
        }
    }
    // 3) 无法读取 DMI 时，按 meminfo 容量向上取整到 4GB 的整数倍（如 62.5 → 64）。
    if total_gib > 0.0 {
        let cap = (total_gib / 4.0).ceil() * 4.0;
        format!("{cap:.0}GB")
    } else {
        "未知".to_string()
    }
}

/// 提取方括号内的短名称（如 `[Vendor Model Name]`）。
fn bracket(s: &str) -> Option<String> {
    let start = s.find('[')?;
    let end = s[start..].find(']')? + start;
    Some(s[start + 1..end].trim().to_string())
}

/// 显卡列表（通过 lspci 探测，标注集显/独显）。
fn gpus() -> Vec<String> {
    let mut out = Vec::new();
    if let Some(text) = run("lspci", &[]) {
        for line in text.lines() {
            let lower = line.to_lowercase();
            if !(lower.contains("vga compatible controller")
                || lower.contains("3d controller")
                || lower.contains("display controller"))
            {
                continue;
            }
            let rest = line
                .split_once("controller: ")
                .map(|(_, r)| r.to_string())
                .or_else(|| line.splitn(2, ": ").nth(1).map(|s| s.to_string()))
                .unwrap_or_else(|| line.to_string());
            let rest = match rest.find(" (rev ") {
                Some(idx) => rest[..idx].to_string(),
                None => rest,
            };
            let vendor = if rest.contains("NVIDIA") {
                "NVIDIA"
            } else if rest.contains("AMD") || rest.contains("ATI") {
                "AMD"
            } else if rest.contains("Intel") {
                "Intel"
            } else {
                ""
            };
            let model = if rest.contains("NVIDIA") {
                bracket(&rest).unwrap_or_else(|| rest.clone())
            } else if rest.contains("AMD") || rest.contains("ATI") {
                rest.rsplit(']').next().unwrap_or(&rest).trim().to_string()
            } else if rest.contains("Intel") {
                rest.trim_start_matches("Intel Corporation").trim().to_string()
            } else {
                rest.clone()
            };
            let name = format!("{vendor} {model}").trim().to_string();
            let kind = if vendor == "NVIDIA" {
                "Discrete"
            } else if vendor == "AMD" {
                if model.contains("RX") {
                    "Discrete"
                } else {
                    "Integrated"
                }
            } else {
                ""
            };
            let idx = out.len() + 1;
            if kind.is_empty() {
                out.push(format!("GPU {idx}: {name}"));
            } else {
                out.push(format!("GPU {idx}: {name} [{kind}]"));
            }
        }
    }
    out
}

/// 硬盘列表（通过 lsblk 的 JSON 输出解析）。
fn disks() -> Vec<String> {
    let mut out = Vec::new();
    if let Some(text) = run("lsblk", &["-J", "-b", "-d", "-o", "NAME,MODEL,SIZE,TYPE"]) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(arr) = v.get("blockdevices").and_then(|x| x.as_array()) {
                for d in arr {
                    let ty = d.get("type").and_then(|x| x.as_str()).unwrap_or("");
                    if ty != "disk" {
                        continue;
                    }
                    let name = d.get("name").and_then(|x| x.as_str()).unwrap_or("");
                    if name.starts_with("loop")
                        || name.starts_with("zram")
                        || name.starts_with("sr")
                    {
                        continue;
                    }
                    let model = d
                        .get("model")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let size = d
                        .get("size")
                        .and_then(|x| {
                            x.as_u64()
                                .or_else(|| x.as_str().and_then(|s| s.parse::<u64>().ok()))
                        })
                        .unwrap_or(0);
                    let size_gb = size as f64 / 1_000_000_000.0;
                    let prefix = if name.starts_with("nvme") {
                        "NVMe "
                    } else if name.starts_with("sd") {
                        "SATA "
                    } else {
                        ""
                    };
                    let model = if model.is_empty() {
                        name.to_string()
                    } else {
                        model
                    };
                    out.push(format!("{prefix}{model} ({size_gb:.0}GB)"));
                }
            }
        }
    }
    out
}

/// 网卡列表（通过 lspci 探测）。
fn networks() -> Vec<String> {
    let mut out = Vec::new();
    if let Some(text) = run("lspci", &[]) {
        for line in text.lines() {
            let lower = line.to_lowercase();
            if !(lower.contains("ethernet controller")
                || lower.contains("network controller"))
            {
                continue;
            }
            let rest = line
                .split_once("controller: ")
                .map(|(_, r)| r.to_string())
                .or_else(|| line.splitn(2, ": ").nth(1).map(|s| s.to_string()))
                .unwrap_or_default();
            let cleaned = rest
                .replace("Intel Corporation ", "")
                .replace("Advanced Micro Devices, Inc. ", "")
                .replace("Realtek Semiconductor Co., Ltd. ", "")
                .replace("Qualcomm Atheros ", "");
            let cleaned = cleaned.trim().to_string();
            if !cleaned.is_empty() && !out.contains(&cleaned) {
                out.push(cleaned);
            }
        }
    }
    out
}

/// 从 EDID 字节中解析显示器型号名称（描述符 0xFC）。
fn read_edid(edid: &[u8]) -> Option<String> {
    if edid.len() < 60 {
        return None;
    }
    let mut i = 54; // 详细描述符从第 54 字节开始
    while i + 5 <= edid.len() {
        if edid[i] == 0 && edid[i + 1] == 0 && edid[i + 2] == 0 && edid[i + 3] == 0xFC && edid[i + 4] == 0 {
            let end = (i + 5 + 13).min(edid.len());
            let name: String = edid[i + 5..end]
                .iter()
                .take_while(|&&b| b != 0x0a && b != 0)
                .map(|&b| b as char)
                .collect::<String>()
                .trim()
                .to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
        i += 18; // 每个详细描述符 18 字节
    }
    None
}

/// 显示器列表（优先 xrandr，回退 /sys/class/drm）。
/// 规范化显示输出名，抹平 xrandr 与 sysfs 命名差异（如 `HDMI-A-1` ↔ `HDMI-1`）。
fn canon_display(name: &str) -> String {
    let mut s = name.to_string();
    for seg in ["-A", "-B", "-C", "-D", "-E"] {
        s = s.replace(&format!("{seg}-"), "-");
    }
    s
}

/// 读取 EDID 的物理尺寸并换算对角线英寸。
fn edid_inches(edid: &[u8]) -> Option<f64> {
    if edid.len() < 23 {
        return None;
    }
    let cm_w = edid[21] as f64;
    let cm_h = edid[22] as f64;
    if cm_w > 0.0 && cm_h > 0.0 {
        Some(((cm_w * cm_w + cm_h * cm_h).sqrt() / 2.54).round())
    } else {
        None
    }
}

/// 解析 xrandr 输出，建立“输出名 → (宽, 高, 刷新率)”映射（用于补充当前模式）。
fn xrandr_modes() -> HashMap<String, (u32, u32, Option<f64>)> {
    let mut map = HashMap::new();
    if let Some(text) = run("xrandr", &["--query"]) {
        for line in text.lines() {
            if !line.contains(" connected") {
                continue;
            }
            let rest: Vec<&str> = line.split_whitespace().collect();
            let Some(output) = rest.first().copied() else {
                continue;
            };
            let geo = rest
                .iter()
                .find(|t| t.contains('x') && t.contains('+'))
                .copied();
            let (w, h) = geo
                .and_then(|g| {
                    let base = g.split('+').next().unwrap_or(g);
                    let mut p = base.split('x');
                    let w = p.next()?.parse::<u32>().ok()?;
                    let h = p.next()?.parse::<u32>().ok()?;
                    Some((w, h))
                })
                .unwrap_or((0, 0));
            let hz = rest.iter().find(|t| t.contains('*')).and_then(|t| {
                let num: String = t
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                    .collect();
                num.parse::<f64>().ok()
            });
            if w > 0 {
                map.insert(canon_display(output), (w, h, hz));
            }
        }
    }
    map
}

/// 显示器列表：以 `/sys/class/drm` 为准枚举全部已连接输出（含内置屏），
/// 再尽量用 xrandr 的当前分辨率 / 刷新率补充。允许重复（两台同型外接屏各计一条）。
fn displays() -> Vec<String> {
    let xrandr = xrandr_modes();
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let full = entry.file_name().to_string_lossy().to_string();
            // 仅连接器条目形如 card0-HDMI-A-1。
            let Some((_, output)) = full.split_once('-') else {
                continue;
            };
            let p = entry.path();
            if !read_file(p.join("status"))
                .map(|s| s == "connected")
                .unwrap_or(false)
            {
                continue;
            }
            let edid = read_bytes(p.join("edid"));
            let model = edid
                .as_deref()
                .and_then(read_edid)
                .unwrap_or_else(|| output.to_string());
            let inches = edid.as_deref().and_then(edid_inches);
            // 分辨率 / 刷新率优先取 xrandr 当前值，其次取 EDID 首选模式。
            let (w, h, hz) = xrandr
                .get(&canon_display(output))
                .copied()
                .filter(|(w, _, _)| *w > 0)
                .or_else(|| {
                    let modes = read_file(p.join("modes")).unwrap_or_default();
                    let first = modes.lines().next().unwrap_or("");
                    let mut it = first.split('x');
                    let w = it.next()?.parse::<u32>().ok()?;
                    let h = it.next()?.parse::<u32>().ok()?;
                    Some((w, h, None))
                })
                .unwrap_or((0, 0, None));
            let external = !(output.starts_with("eDP")
                || output.starts_with("LVDS")
                || output.starts_with("DSI"));
            let mut s = format!("{model}: {w}x{h}");
            if let Some(i) = inches {
                s.push_str(&format!(" in {i}\""));
            }
            if let Some(hz) = hz {
                s.push_str(&format!(", {hz:.0} Hz"));
            }
            s.push_str(if external { " [External]" } else { " [Internal]" });
            out.push(s);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_keeps_fields() {
        // 使用中性示例数据，避免泄漏任何真实硬件信息。
        let mut r = SystemReport::default();
        r.os_name = "Example Linux".into();
        r.host_model = "Example Laptop 14".into();
        r.memory_total_gib = 32.0;
        r.gpus = vec!["GPU 1: Example GPU [Discrete]".into()];
        let json = r.to_json();
        let back = SystemReport::from_json(&json);
        assert_eq!(back.os_name, "Example Linux");
        assert_eq!(back.host_model, "Example Laptop 14");
        assert_eq!(back.memory_total_gib, 32.0);
        assert_eq!(back.gpus.len(), 1);
    }

    #[test]
    fn collect_does_not_panic() {
        // 只验证采集过程在任何环境下都不会 panic，且序列化可用。
        let r = SystemReport::collect();
        let json = r.to_json();
        assert!(json.is_object());
    }
}
