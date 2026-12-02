//! 主机信息数据模型（平台无关）：结构体定义与 JSON 序列化/反序列化。
//!
//! 具体的软硬件探针实现位于 `platform/<os>.rs`，由 `platform::collect()`
//! 在编译期按目标平台分派，便于后续扩展到 macOS / Windows。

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
    /// 采集当前主机信息（按编译目标分派到对应平台实现）。
    pub fn collect() -> Self {
        crate::platform::collect()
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
