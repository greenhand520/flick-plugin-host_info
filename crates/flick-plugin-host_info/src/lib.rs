//! Flick 主机信息插件（外部 Rust 插件）。
//!
//! 采集完整的主机软硬件信息，并以自绘原生界面（`native.rs`）分三层展示：
//! 主机型号 / 系统信息 / 运行信息 → 软件信息 → 硬件信息，支持暗色 / 亮色主题切换。

mod capability;
mod ip;
mod native;
mod platform;
mod report;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flick_domain::{
    ActionDescriptor, ActionError, ActionId, ActionOutcome, ActionRequest, ConcurrencyPolicy,
    InputType, OperatingSystem, PluginContext, PluginKind, PluginManifest, PluginProfile,
};
use flick_plugin::{
    ActionHandler, ActionSpec, CapabilitySpec, Plugin, PluginEvents, PluginRuntimeError,
};

use crate::ip::IpReport;
use crate::report::SystemReport;

/// 插件 id。
pub const PLUGIN_ID: &str = "flick.plugin.host_info";

/// 只读主机信息能力（供其它插件调用）。
pub use capability::{
    system_report_descriptor, SystemReportCapability, SYSTEM_REPORT_CAPABILITY_ID,
    SYSTEM_REPORT_VERSION,
};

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

/// 打开 Surface 时携带的进程内快照 token。
///
/// 动作处理器与 Surface 处理器 / 原生视图运行在同一进程内，直接通过该 token
/// 取回采集结果即可，不经过任何序列化。
pub const REPORT_TOKEN_PARAM: &str = "report_token";

/// 单槽快照：只保留最近一次采集结果。
///
/// 容量为 1，因此不需要队列结构：写入即覆盖，读取比对 token 即可。
/// 同一个 token 重复写入也只会留下最新一份。
static SYSTEM_REPORT: Mutex<Option<(String, Arc<SystemReport>)>> = Mutex::new(None);

/// IP 信息快照缓存：token → 采集结果。
static IP_REPORT: Mutex<Option<(String, Arc<IpReport>)>> = Mutex::new(None);

/// 写入一条快照；覆盖上一条（同 token 也覆盖）。
fn store_snapshot<T>(slot: &Mutex<Option<(String, Arc<T>)>>, token: String, value: Arc<T>) {
    let mut guard = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = Some((token, value));
}

/// 按 token 读取快照；token 不匹配或不存在时返回 `None`。
fn load_snapshot<T>(slot: &Mutex<Option<(String, Arc<T>)>>, token: Option<&str>) -> Option<Arc<T>> {
    let token = token?;
    let guard = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    guard
        .as_ref()
        .filter(|(key, _)| key == token)
        .map(|(_, value)| Arc::clone(value))
}

/// 缓存系统信息快照。
pub(crate) fn store_system_report(token: String, report: Arc<SystemReport>) {
    store_snapshot(&SYSTEM_REPORT, token, report);
}

/// 读取系统信息快照。
pub(crate) fn system_report(token: Option<&str>) -> Option<Arc<SystemReport>> {
    load_snapshot(&SYSTEM_REPORT, token)
}

/// 缓存 IP 信息快照。
pub(crate) fn store_ip_report(token: String, report: Arc<IpReport>) {
    store_snapshot(&IP_REPORT, token, report);
}

/// 读取 IP 信息快照。
pub(crate) fn ip_report(token: Option<&str>) -> Option<Arc<IpReport>> {
    load_snapshot(&IP_REPORT, token)
}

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
        // 采集一次快照，放进进程内缓存，Surface 参数只带 token（不做 JSON 往返）。
        let token = request.invocation_id.to_string();
        store_system_report(token.clone(), Arc::new(SystemReport::collect()));
        let mut params = BTreeMap::new();
        params.insert(REPORT_TOKEN_PARAM.to_string(), token);
        Ok(ActionOutcome::open_surface_with_params(SURFACE_ID, params))
    }
}

/// 主机信息动作描述符。
pub fn host_info_descriptor() -> ActionDescriptor {
    let mut descriptor = ActionDescriptor::new(
        ActionId::from_static(HOST_INFO_ACTION_ID),
        "系统信息",
        vec![
            "sys".into(),
            "cpu".into(),
            "gpu".into(),
            "info".into(),
            "about".into(),
        ],
        ConcurrencyPolicy::Parallel,
    );
    descriptor.input_matchers = Vec::new();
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
        // 保证点击后立即弹出 Surface；结果放进进程内缓存，参数只带 token。
        let token = request.invocation_id.to_string();
        store_ip_report(
            token.clone(),
            Arc::new(IpReport::collect_quick(IP_QUICK_BUDGET)),
        );
        let mut params = BTreeMap::new();
        params.insert(REPORT_TOKEN_PARAM.to_string(), token);
        Ok(ActionOutcome::open_surface_with_params(
            IP_SURFACE_ID,
            params,
        ))
    }
}

/// IP 信息动作描述符。
pub fn ip_descriptor() -> ActionDescriptor {
    let mut descriptor = ActionDescriptor::new(
        ActionId::from_static(IP_ACTION_ID),
        "IP信息",
        vec!["ip".into(), "网络".into(), "网卡".into()],
        ConcurrencyPolicy::Parallel,
    );
    descriptor.input_matchers = Vec::new();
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
                "sys".into(),
                "host_info".into(),
                "sys_info".into(),
            ],
            profile: PluginProfile {
                description:
                    "以自绘原生界面展示主机软硬件与网络 IP 信息，支持暗色 / 亮色主题切换。".into(),
                ..Default::default()
            },
            permissions: vec![],
            plugin_dependencies: vec![],
            settings: vec![],
            supported_os: vec![OperatingSystem::Linux],
            supported_architectures: vec![],
            capabilities: vec![system_report_descriptor()],
            capability_dependencies: vec![],
            startup: flick_domain::PluginStartup::default(),
            // 进程内插件：动作处理器就在本进程里，清单这一项不参与注册。
            actions: vec![],
        }
    }

    fn actions(&self) -> Vec<ActionSpec> {
        vec![
            ActionSpec {
                remote: false,
                descriptor: host_info_descriptor(),
                handler: Arc::new(HostInfoHandler),
            },
            ActionSpec {
                remote: false,
                descriptor: ip_descriptor(),
                handler: Arc::new(IpHandler),
            },
        ]
    }

    fn capabilities(&self) -> Option<Vec<CapabilitySpec>> {
        Some(vec![CapabilitySpec {
            descriptor: system_report_descriptor(),
            handler: Arc::new(SystemReportCapability),
        }])
    }

    fn events(&self) -> Option<Arc<dyn PluginEvents>> {
        Some(Arc::new(HostInfoEvents))
    }
}

/// 生命周期与变化通知。
///
/// 主题**不在这里**：主题是界面的事，走 `NativeSurface::apply_theme` 那条路
/// （宿主把 `SetTheme` 转给插件进程的 UI 线程，窗口自己换配色）。运行时只关心
/// 「插件在不在」与「它的设置变了」。
pub struct HostInfoEvents;

#[async_trait::async_trait]
impl PluginEvents for HostInfoEvents {
    async fn on_activate(
        &self,
        _ctx: PluginContext,
    ) -> Result<(), PluginRuntimeError> {
        // 本插件没有要预热的东西：报告由动作现场采集，缓存只是单槽快照。
        Ok(())
    }

    async fn on_deactivate(&self) -> Result<(), PluginRuntimeError> {
        // 收尾时把两槽快照放掉：它们带着上一次采集的时间戳与地址，留着只会让
        // 下次开窗拿到过期数据。
        {
            let mut guard = SYSTEM_REPORT
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = None;
        }
        {
            let mut guard = IP_REPORT
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = None;
        }
        Ok(())
    }

    async fn on_settings(
        &self,
        _settings: flick_plugin::ConfigSnapshot,
    ) -> Result<(), PluginRuntimeError> {
        // 本插件不声明设置：没有值可重取，界面那侧由宿主广播
        // `HostMessage::Settings` 触发 `NativeSurface::apply_settings`。
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_declares_namespaced_action_and_surface() {
        let manifest = HostInfoPlugin.manifest();
        assert_eq!(manifest.id, PLUGIN_ID);
        let actions = HostInfoPlugin.actions();
        assert_eq!(actions.len(), 2);
        assert!(actions[0]
            .descriptor
            .id
            .as_str()
            .starts_with(&format!("{PLUGIN_ID}.")));
    }

    #[test]
    fn ip_action_id_is_namespaced() {
        let d = ip_descriptor();
        assert!(d.id.as_str().starts_with(&format!("{PLUGIN_ID}.")));
    }

    #[test]
    fn pending_flag_survives_token_snapshot() {
        // `pending` 必须能随进程内缓存完整传递，否则原生视图无法判断占位状态。
        let pending = IpReport {
            pending: true,
            ..IpReport::default()
        };
        store_ip_report("pending-token".into(), Arc::new(pending));
        assert!(ip_report(Some("pending-token")).unwrap().pending);
        let done = IpReport {
            pending: false,
            ..IpReport::default()
        };
        store_ip_report("done-token".into(), Arc::new(done));
        assert!(!ip_report(Some("done-token")).unwrap().pending);
        assert!(ip_report(Some("missing-token")).is_none());
    }

    #[test]
    fn quick_collect_with_zero_budget_marks_pending() {
        // 预算为零时必须立即返回，并把网络信息标记为待补齐。
        let started = std::time::Instant::now();
        let report = IpReport::collect_quick(Duration::ZERO);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(report.pending);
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
    }
}
