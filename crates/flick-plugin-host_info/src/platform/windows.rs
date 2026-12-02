//! Windows 平台采集占位实现（待实现）。
//!
//! 后续可通过 WMI（`Get-CimInstance`）、注册表与 `systeminfo` 等补齐各字段。

use std::time::Duration;

use crate::ip::IpReport;
use crate::report::SystemReport;

/// 采集 Windows 主机信息（当前仅填充平台标识，其余为默认值）。
pub(crate) fn collect() -> SystemReport {
    SystemReport {
        os_name: "Windows".to_string(),
        arch: std::env::consts::ARCH.to_string(),
        ..SystemReport::default()
    }
}

/// 采集 Windows 的 IP 信息（当前为占位，返回默认值）。
pub(crate) fn collect_ip() -> IpReport {
    IpReport::default()
}

/// 在给定预算内采集 Windows 的 IP 信息（占位实现，忽略预算）。
pub(crate) fn collect_ip_with_budget(_budget: Duration) -> IpReport {
    IpReport::default()
}
