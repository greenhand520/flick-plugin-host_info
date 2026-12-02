//! macOS 平台采集占位实现（待实现）。
//!
//! 后续可通过 `system_profiler`、`sysctl`、`ioreg` 等只读命令补齐各字段。

use crate::report::SystemReport;

/// 采集 macOS 主机信息（当前仅填充平台标识，其余为默认值）。
pub(crate) fn collect() -> SystemReport {
    SystemReport {
        os_name: "macOS".to_string(),
        arch: std::env::consts::ARCH.to_string(),
        ..SystemReport::default()
    }
}
