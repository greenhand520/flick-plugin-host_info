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

/// 采集当前平台的 IP 信息。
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
