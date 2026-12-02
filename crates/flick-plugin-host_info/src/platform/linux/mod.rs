//! Linux 平台采集实现。
//!
//! 按职责拆分为两个子模块：`system` 负责主机软硬件信息，`ip` 负责网络 IP 信息。
//! 两者都导出到平台调度层，由 `platform::collect()` / `collect_ip()` 调用。

mod ip;
mod system;

pub(crate) use ip::{collect_ip, collect_ip_with_budget};
pub(crate) use system::collect;
