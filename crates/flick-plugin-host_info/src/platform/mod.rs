//! 平台采集调度层。
//!
//! 通过 `cfg(target_os)` 在编译期选择具体实现。新增平台时只需：
//! 1. 在 `platform/` 下新增 `macos.rs` / `windows.rs` 等模块并实现 `collect()`；
//! 2. 在下方 `mod` 声明与 `collect()` 分派中补充对应分支。

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

use std::time::Duration;

use crate::ip::IpReport;
use crate::report::SystemReport;

/// 采集当前平台的主机信息。
pub(crate) fn collect() -> SystemReport {
    #[cfg(target_os = "linux")]
    {
        linux::collect()
    }
    #[cfg(target_os = "macos")]
    {
        macos::collect()
    }
    #[cfg(target_os = "windows")]
    {
        windows::collect()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        SystemReport::default()
    }
}

/// 采集当前平台的 IP 信息（完整采集，可能阻塞数秒）。
pub(crate) fn collect_ip() -> IpReport {
    #[cfg(target_os = "linux")]
    {
        linux::collect_ip()
    }
    #[cfg(target_os = "macos")]
    {
        macos::collect_ip()
    }
    #[cfg(target_os = "windows")]
    {
        windows::collect_ip()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        IpReport::default()
    }
}

/// 在给定预算内采集当前平台的 IP 信息。
///
/// 预算用尽时返回「未完成」快照（`IpReport::pending == true`），
/// 由调用方稍后在后台补齐全量数据，从而避免动作点击后长时间无响应。
pub(crate) fn collect_ip_with_budget(budget: Duration) -> IpReport {
    #[cfg(target_os = "linux")]
    {
        linux::collect_ip_with_budget(budget)
    }
    #[cfg(target_os = "macos")]
    {
        macos::collect_ip_with_budget(budget)
    }
    #[cfg(target_os = "windows")]
    {
        windows::collect_ip_with_budget(budget)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = budget;
        IpReport::default()
    }
}
