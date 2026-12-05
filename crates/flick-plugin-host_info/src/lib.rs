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

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flick_domain::{
    ActionDescriptor, ActionError, ActionId, ActionOutcome, ActionRequest, ConcurrencyPolicy,
    InputType, OperatingSystem, OutputType, PluginContext, PluginKind, PluginManifest,
    PluginProfile, SurfaceContent, SurfaceEventKind, SurfaceKind, SurfacePlacement, UiSurfaceDecl,
};
use flick_plugin::{
    ActionHandler, ActionSpec, Plugin, SurfaceError, SurfaceHandler, SurfaceSession,
};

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

/// 打开 Surface 时携带的进程内快照 token。
///
/// 动作处理器与 Surface 处理器 / 原生视图运行在同一进程内，直接通过该 token
/// 取回采集结果即可，不经过任何序列化。
pub const REPORT_TOKEN_PARAM: &str = "report_token";

/// 进程内快照最多保留条数（只缓存最近几次打开的结果，避免无限增长）。
const SNAPSHOT_CAPACITY: usize = 8;

/// 系统信息快照缓存：token → 采集结果。
static SYSTEM_REPORTS: Mutex<VecDeque<(String, Arc<SystemReport>)>> = Mutex::new(VecDeque::new());

/// IP 信息快照缓存：token → 采集结果。
static IP_REPORTS: Mutex<VecDeque<(String, Arc<IpReport>)>> = Mutex::new(VecDeque::new());

/// 写入一条快照；同 token 覆盖，超出容量时丢弃最旧一条。
fn store_snapshot<T>(slot: &Mutex<VecDeque<(String, Arc<T>)>>, token: String, value: Arc<T>) {
    let mut guard = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.retain(|(key, _)| key != &token);
    guard.push_back((token, value));
    while guard.len() > SNAPSHOT_CAPACITY {
        guard.pop_front();
    }
}

/// 按 token 读取快照；不存在时返回 `None`。
fn load_snapshot<T>(
    slot: &Mutex<VecDeque<(String, Arc<T>)>>,
    token: Option<&str>,
) -> Option<Arc<T>> {
    let token = token?;
    let guard = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    guard
        .iter()
        .rev()
        .find(|(key, _)| key == token)
        .map(|(_, value)| Arc::clone(value))
}

/// 缓存系统信息快照。
pub(crate) fn store_system_report(token: String, report: Arc<SystemReport>) {
    store_snapshot(&SYSTEM_REPORTS, token, report);
}

/// 读取系统信息快照。
pub(crate) fn system_report(token: Option<&str>) -> Option<Arc<SystemReport>> {
    load_snapshot(&SYSTEM_REPORTS, token)
}

/// 缓存 IP 信息快照。
pub(crate) fn store_ip_report(token: String, report: Arc<IpReport>) {
    store_snapshot(&IP_REPORTS, token, report);
}

/// 读取 IP 信息快照。
pub(crate) fn ip_report(token: Option<&str>) -> Option<Arc<IpReport>> {
    load_snapshot(&IP_REPORTS, token)
}

/// 原生视图导航到另一个 Surface 时附带的标记参数。
///
/// 带该标记说明目标 Surface 的首帧由原生视图自行在后台异步采集，
/// 处理器无需在导航链路上阻塞采集（否则每次跳转都要等上百毫秒）。
/// 声明式宿主（没有原生视图）永远不传该参数，此时处理器必须返回真实内容。
pub const NATIVE_VIEW_PARAM: &str = "native_view";

/// 构造导航进入目标 Surface 时的「高度骨架」内容。
///
/// 导航按钮只存在于原生视图里，因此这条路径只发生在原生宿主上：该声明式内容
/// **不会被真正展示**，唯一用途是让宿主按节点数估算面板高度
/// （`estimate_height` 只数 body 节点）。若返回单行占位，估算出的高度极小，
/// 面板会瞬间塌缩变矮。所以这里返回与真实界面同结构的骨架：
/// - 系统信息用 `SystemReport::default()` 的固定字段结构（不同步采集，避免 ~237ms 卡顿）；
/// - IP 信息用零预算的 `collect_quick`，只跑本地 `ip -j addr`（实测约 2ms），
///   接口数量与真实结果一致，公网字段标记为「查询中…」。
fn navigation_skeleton(surface_id: &str) -> SurfaceContent {
    if surface_id == IP_SURFACE_ID {
        surface::fallback_surface_ip(&IpReport::collect_quick(Duration::ZERO))
    } else {
        surface::fallback_surface(&SystemReport::default())
    }
}

/// Surface 交互处理器。
///
/// 主要有两个职责：
/// 1. 让「另一个 Surface」可以被导航打开（宿主 `open_surface` 要求插件提供 handler）；
/// 2. 给没有原生视图的声明式宿主渲染回退内容。
pub struct HostInfoSurfaceHandler;

impl HostInfoSurfaceHandler {
    /// 按 Surface id 与打开参数生成声明式回退内容。
    ///
    /// `params["report_token"]` 指向进程内缓存的采集结果；导航进入时通常没有 token：
    /// 走 [`navigation_skeleton`] 返回与真实界面同结构的骨架（仅供宿主估算高度，
    /// 原生视图自理首帧）。声明式宿主不会导航，故其无快照分支现场采集一次。
    fn content(surface_id: &str, params: &BTreeMap<String, String>) -> SurfaceContent {
        let token = params.get(REPORT_TOKEN_PARAM).map(String::as_str);
        if surface_id == IP_SURFACE_ID {
            if let Some(report) = ip_report(token) {
                return surface::fallback_surface_ip(&report);
            }
            if params.contains_key(NATIVE_VIEW_PARAM) {
                navigation_skeleton(surface_id)
            } else {
                surface::fallback_surface_ip(&IpReport::collect_quick(IP_QUICK_BUDGET))
            }
        } else if let Some(report) = system_report(token) {
            surface::fallback_surface(&report)
        } else if params.contains_key(NATIVE_VIEW_PARAM) {
            navigation_skeleton(surface_id)
        } else {
            surface::fallback_surface(&SystemReport::collect())
        }
    }
}

#[async_trait::async_trait]
impl SurfaceHandler for HostInfoSurfaceHandler {
    async fn on_event(
        &self,
        session: &SurfaceSession,
        _event: SurfaceEventKind,
        _ctx: PluginContext,
    ) -> Result<SurfaceContent, SurfaceError> {
        Ok(Self::content(session.surface_id.as_str(), &session.params))
    }

    async fn render(
        &self,
        session: &SurfaceSession,
        params: &BTreeMap<String, String>,
        _ctx: PluginContext,
    ) -> Result<SurfaceContent, SurfaceError> {
        Ok(Self::content(session.surface_id.as_str(), params))
    }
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
                    needs_search: false,
                    search_placeholder: None,
                },
                UiSurfaceDecl {
                    id: IP_SURFACE_ID.into(),
                    title: "IP 信息".into(),
                    kind: SurfaceKind::Panel,
                    default_placement: SurfacePlacement::BelowSearchBox,
                    needs_search: false,
                    search_placeholder: None,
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

    /// 两个 Surface 共用一个处理器：`surface_handlers()` 的默认实现会把它
    /// 注册到 manifest 声明的每一个 Surface 上。
    fn surface_handler(&self) -> Option<Arc<dyn SurfaceHandler>> {
        Some(Arc::new(HostInfoSurfaceHandler))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flick_domain::SURFACE_SCHEMA_VERSION;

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

    #[test]
    fn plugin_registers_surface_handler_for_both_surfaces() {
        // 两个 Surface 都必须有处理器，否则宿主 `open_surface` 无法解析导航目标。
        let handlers = HostInfoPlugin.surface_handlers();
        assert_eq!(handlers.len(), 2);
        assert!(handlers.iter().any(|(id, _)| id == SURFACE_ID));
        assert!(handlers.iter().any(|(id, _)| id == IP_SURFACE_ID));
    }

    #[test]
    fn surface_handler_renders_from_token_snapshot_without_collecting() {
        // 带快照 token 时必须直接渲染，不能再做一次耗时采集或序列化解析。
        let report = SystemReport {
            host_model: "Test Model".to_string(),
            ..SystemReport::default()
        };
        store_system_report("render-token".into(), Arc::new(report));
        let params = BTreeMap::from([(REPORT_TOKEN_PARAM.to_string(), "render-token".to_string())]);

        let started = std::time::Instant::now();
        let content = HostInfoSurfaceHandler::content(SURFACE_ID, &params);
        assert!(started.elapsed() < Duration::from_millis(50));
        assert!(!content.body.is_empty());
        assert_eq!(content.schema_version, SURFACE_SCHEMA_VERSION);
    }

    #[test]
    fn surface_handler_navigation_returns_height_skeleton_without_blocking() {
        // 原生视图导航只带标记参数：处理器必须立即返回与真实界面同结构的骨架，
        // 既不能阻塞采集，也不能退回单行占位（否则面板高度会估算过小、瞬间变矮）。
        let params = BTreeMap::from([(NATIVE_VIEW_PARAM.to_string(), "1".to_string())]);
        for surface_id in [SURFACE_ID, IP_SURFACE_ID] {
            let started = std::time::Instant::now();
            let content = HostInfoSurfaceHandler::content(surface_id, &params);
            assert!(
                started.elapsed() < Duration::from_millis(100),
                "{surface_id} 导航骨架不应阻塞采集"
            );
            assert!(
                content.body.len() >= 2,
                "{surface_id} 应返回多层骨架而非单行占位（实际 {} 层）",
                content.body.len()
            );
        }
    }
}
