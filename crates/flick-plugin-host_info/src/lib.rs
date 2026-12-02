//! Flick 主机信息插件（外部 Rust 插件）。
//!
//! 采集完整的主机软硬件信息，并以自绘原生界面（`native.rs`）分三层展示：
//! 主机型号 / 系统信息 / 运行信息 → 软件信息 → 硬件信息，支持暗色 / 亮色主题切换。
//! 同时提供声明式 Surface 回退内容（`surface.rs`），保证在任何宿主上都有结果。

mod ip;
mod native;
mod platform;
mod report;
mod surface;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use flick_domain::{
    ActionDescriptor, ActionError, ActionId, ActionOutcome, ActionRequest, ConcurrencyPolicy,
    InputType, OperatingSystem, OutputType, PluginContext, PluginKind, PluginManifest,
    PluginProfile, SurfaceKind, SurfacePlacement, UiSurfaceDecl,
};
use flick_plugin::{ActionHandler, ActionSpec, Plugin};

use crate::ip::IpReport;
use crate::report::SystemReport;

/// 插件 id。
pub const PLUGIN_ID: &str = "flick.plugin.host_info";

/// 主界面 Surface id。
pub const SURFACE_ID: &str = "info";

/// 主机信息动作 id（必须带插件 id 前缀）。
pub const HOST_INFO_ACTION_ID: &str = "flick.plugin.host_info.info";

/// IP 信息界面 Surface id。
pub const IP_SURFACE_ID: &str = "ip";

/// IP 信息动作 id（必须带插件 id 前缀）。
pub const IP_ACTION_ID: &str = "flick.plugin.host_info.ip";

/// 首屏采集预算：超过这个时间就先弹出 Surface，网络信息在后台补齐。
const IP_QUICK_BUDGET: Duration = Duration::from_millis(250);

/// 完整采集一次 IP 信息（供原生视图后台补齐使用）。
///
/// 这里不做任何缓存：网络出口、局域网地址都可能随时变化，
/// 缓存只会让用户看到过期的「未获取」或旧 IP，代价远大于重新采集。
pub(crate) fn collect_full_ip() -> IpReport {
    IpReport::collect()
}

// 转出给生成代码使用的原生视图工厂注册函数。
pub use native::native_factories;

/// 主机信息动作处理器。
pub struct HostInfoHandler;

#[async_trait::async_trait]
impl ActionHandler for HostInfoHandler {
    async fn invoke(
        &self,
        request: ActionRequest,
        _ctx: PluginContext,
    ) -> Result<ActionOutcome, ActionError> {
        // 本动作不接受任何输入。
        if !matches!(request.input.kind, InputType::None) {
            return Err(ActionError::InvalidInput {
                // 错误信息使用英文，便于日志检索。
                message: "host_info action does not accept input".into(),
            });
        }
        // 采集一次快照，序列化后经 Surface 参数交给原生视图。
        let report = SystemReport::collect();
        let mut params = BTreeMap::new();
        params.insert("report".to_string(), report.to_json().to_string());
        let content = surface::fallback_surface(&report);
        Ok(ActionOutcome::open_surface_with_params(
            SURFACE_ID, content, params,
        ))
    }
}

/// 主机信息动作描述符。
pub fn host_info_descriptor() -> ActionDescriptor {
    let mut descriptor = ActionDescriptor::new(
        ActionId::from_static(HOST_INFO_ACTION_ID),
        "系统信息",
        vec!["host".into(), "系统信息".into(), "sysinfo".into()],
        ConcurrencyPolicy::Parallel,
    );
    descriptor.supported_inputs = vec![InputType::None];
    descriptor.output_types = vec![OutputType::Surface];
    descriptor
}

/// IP 信息动作处理器。
pub struct IpHandler;

#[async_trait::async_trait]
impl ActionHandler for IpHandler {
    async fn invoke(
        &self,
        request: ActionRequest,
        _ctx: PluginContext,
    ) -> Result<ActionOutcome, ActionError> {
        // 本动作不接受任何输入。
        if !matches!(request.input.kind, InputType::None) {
            return Err(ActionError::InvalidInput {
                // 错误信息使用英文，便于日志检索。
                message: "ip action does not accept input".into(),
            });
        }
        // 首屏只做短预算采集，网络信息缺失时由原生视图在后台补齐，
        // 保证点击后立即弹出 Surface。
        let report = IpReport::collect_quick(IP_QUICK_BUDGET);
        let mut params = BTreeMap::new();
        params.insert("report".to_string(), report.to_json().to_string());
        let content = surface::fallback_surface_ip(&report);
        Ok(ActionOutcome::open_surface_with_params(
            IP_SURFACE_ID,
            content,
            params,
        ))
    }
}

/// IP 信息动作描述符。
pub fn ip_descriptor() -> ActionDescriptor {
    let mut descriptor = ActionDescriptor::new(
        ActionId::from_static(IP_ACTION_ID),
        "IP 信息",
        vec![
            "ip".into(),
            "ipv4".into(),
            "ipv6".into(),
            "网络".into(),
            "网卡".into(),
            "地址".into(),
        ],
        ConcurrencyPolicy::Parallel,
    );
    descriptor.supported_inputs = vec![InputType::None];
    descriptor.output_types = vec![OutputType::Surface];
    descriptor
}

/// 插件本体。
pub struct HostInfoPlugin;

impl Plugin for HostInfoPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: PLUGIN_ID.into(),
            name: "主机信息".into(),
            author: "flick".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            kind: PluginKind::ExtRust,
            icon: None,
            keywords: vec![
                "host".into(),
                "系统信息".into(),
                "sysinfo".into(),
                "fastfetch".into(),
            ],
            profile: PluginProfile {
                description:
                    "以自绘原生界面展示主机软硬件与网络 IP 信息，支持暗色 / 亮色主题切换。".into(),
                ..Default::default()
            },
            permissions: vec![],
            plugin_dependencies: vec![],
            settings: vec![],
            surfaces: vec![
                UiSurfaceDecl {
                    id: SURFACE_ID.into(),
                    title: "系统信息".into(),
                    kind: SurfaceKind::Panel,
                    default_placement: SurfacePlacement::BelowSearchBox,
                },
                UiSurfaceDecl {
                    id: IP_SURFACE_ID.into(),
                    title: "IP 信息".into(),
                    kind: SurfaceKind::Panel,
                    default_placement: SurfacePlacement::BelowSearchBox,
                },
            ],
            supported_os: vec![OperatingSystem::Linux],
            supported_architectures: vec![],
            needs_search: false,
            capabilities: vec![],
            capability_dependencies: vec![],
        }
    }

    fn actions(&self) -> Vec<ActionSpec> {
        vec![
            ActionSpec {
                descriptor: host_info_descriptor(),
                handler: Arc::new(HostInfoHandler),
            },
            ActionSpec {
                descriptor: ip_descriptor(),
                handler: Arc::new(IpHandler),
            },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_declares_namespaced_action_and_surface() {
        let manifest = HostInfoPlugin.manifest();
        assert_eq!(manifest.id, PLUGIN_ID);
        assert_eq!(manifest.surfaces.len(), 2);
        assert_eq!(manifest.surfaces[0].id, SURFACE_ID);
        assert_eq!(manifest.surfaces[1].id, IP_SURFACE_ID);
        let actions = HostInfoPlugin.actions();
        assert_eq!(actions.len(), 2);
        assert!(actions[0]
            .descriptor
            .id
            .as_str()
            .starts_with(&format!("{PLUGIN_ID}.")));
    }

    #[test]
    fn fallback_surface_has_three_layers() {
        let report = SystemReport::default();
        let content = surface::fallback_surface(&report);
        assert_eq!(content.body.len(), 3);
    }

    #[test]
    fn ip_fallback_surface_has_two_layers() {
        let report = IpReport::default();
        let content = surface::fallback_surface_ip(&report);
        assert_eq!(content.body.len(), 2);
    }

    #[test]
    fn ip_action_id_is_namespaced() {
        let d = ip_descriptor();
        assert!(d.id.as_str().starts_with(&format!("{PLUGIN_ID}.")));
    }

    #[test]
    fn pending_flag_roundtrips_through_json() {
        // `pending` 必须能经 Surface 参数完整往返，否则原生视图无法判断占位状态。
        let pending = IpReport {
            pending: true,
            ..IpReport::default()
        };
        assert!(IpReport::from_json(&pending.to_json()).pending);
        let done = IpReport {
            pending: false,
            ..IpReport::default()
        };
        assert!(!IpReport::from_json(&done.to_json()).pending);
        // 旧版本参数没有该字段时按「已完成」处理，保持向后兼容。
        let legacy = serde_json::json!({ "lan_ipv4": "192.0.2.10" });
        assert!(!IpReport::from_json(&legacy).pending);
    }

    #[test]
    fn quick_collect_with_zero_budget_marks_pending() {
        // 预算为零时必须立即返回，并把网络信息标记为待补齐。
        let started = std::time::Instant::now();
        let report = IpReport::collect_quick(Duration::ZERO);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(report.pending);
        assert!(report.to_json().is_object());
    }

    #[test]
    fn quick_collect_respects_budget() {
        // 首屏采集必须严格遵守预算，否则点击后仍会出现明显卡顿。
        let started = std::time::Instant::now();
        let report = IpReport::collect_quick(IP_QUICK_BUDGET);
        let elapsed = started.elapsed();
        assert!(
            elapsed < IP_QUICK_BUDGET + Duration::from_millis(400),
            "quick collect took {elapsed:?}"
        );
        // 预算内拿不到两条链路时一定标记为待补齐。
        assert!(report.pending);
    }

    #[test]
    fn full_collect_returns_non_pending_report() {
        // 后台补齐路径不做缓存，但必须给出「已完成」的快照，
        // 否则原生视图会一直停留在「查询中…」。
        let report = collect_full_ip();
        assert!(!report.pending);
        assert!(report.to_json().is_object());
    }
}
