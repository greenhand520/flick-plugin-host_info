//! 主机信息数据模型（平台无关）：结构体定义与 JSON 序列化/反序列化。
//!
//! 具体的软硬件探针实现位于 `platform/<os>.rs`，由 `platform::collect()`
//! 在编译期按目标平台分派，便于后续扩展到 macOS / Windows。

/// 主机信息的完整快照（打开面板时采样一次，非实时）。
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct SystemReport {
    /// 操作系统名称（如 `Arch Linux`）。
    pub os_name: String,
    /// 操作系统版本号（如 `rolling` / `24.04`）。
    pub os_version: String,
    /// 主机型号全称（含厂商）。
    pub host_model: String,
    /// 厂商名（如 `Dell/ASUS`）；采集自 DMI，原生视图当前未直接展示。
    #[allow(dead_code)]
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_does_not_panic() {
        // 只验证采集过程在任何环境下都不会 panic。
        let _ = SystemReport::collect();
    }
}
