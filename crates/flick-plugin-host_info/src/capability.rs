//! 主机信息能力：把一次完整采集结果作为 JSON 数据交给其它插件。
//!
//! 与「主机信息」动作的区别是**不打开界面**：能力调用方拿到的是
//! [`ActionOutcome::Data`]，可以自由组合进自己的输出；动作仍然走
//! Surface 展示给最终用户。

use flick_domain::{
    ActionOutcome, CapabilityDescriptor, CapabilityError, CapabilityId, CapabilityRequest,
    CapabilityResponse, CapabilityVersion, InputSchema, PluginContext,
};
use flick_plugin::CapabilityHandler;

use crate::report::SystemReport;

/// 能力 id：读取一次完整的主机信息快照。
pub const SYSTEM_REPORT_CAPABILITY_ID: &str = "com.flick.host_info.system_report";

/// 能力主版本。
pub const SYSTEM_REPORT_VERSION: u32 = 1;

/// 能力描述符。
///
/// 输入为空（不接受任何参数）：采集结果取决于运行环境而非调用方，
/// 允许传参只会诱导调用方以为能定制字段。
pub fn system_report_descriptor() -> CapabilityDescriptor {
    CapabilityDescriptor {
        id: CapabilityId::from_static(SYSTEM_REPORT_CAPABILITY_ID),
        version: CapabilityVersion {
            major: SYSTEM_REPORT_VERSION,
        },
        title: "主机信息快照".into(),
        description: "采集一次主机软硬件与网络信息，以 JSON 数据返回，不打开界面。".into(),
        input_schema: InputSchema::empty(),
        plugin_callable: true,
    }
}

/// 能力处理器：每次调用都重新采集，不缓存。
///
/// 与 IP 动作相反：这里没有「首屏预算」概念，调用方要的就是当前完整快照；
/// 慢由能力调用的 30s 超时兜底。
pub struct SystemReportCapability;

#[async_trait::async_trait]
impl CapabilityHandler for SystemReportCapability {
    async fn invoke(
        &self,
        _request: CapabilityRequest,
        _ctx: PluginContext,
    ) -> Result<CapabilityResponse, CapabilityError> {
        let report = SystemReport::collect();
        let value =
            serde_json::to_value(&report).map_err(|error| CapabilityError::InvalidInput {
                message: format!("host report is not serializable: {error}"),
            })?;
        Ok(CapabilityResponse {
            output: ActionOutcome::Data(value),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flick_plugin::Plugin;

    #[test]
    fn capability_descriptor_matches_declaration() {
        // manifest 与 capabilities() 是两套真相，必须逐字段一致，否则入表的能力
        // 与门禁读到的声明会漂移（入表读 `capabilities()`，门禁读 manifest）。
        let manifest = crate::HostInfoPlugin.manifest();
        let specs = crate::HostInfoPlugin.capabilities();
        assert_eq!(manifest.capabilities.len(), 1);
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].descriptor, manifest.capabilities[0]);
        assert_eq!(specs[0].descriptor.id.as_str(), SYSTEM_REPORT_CAPABILITY_ID);
        assert!(specs[0].descriptor.plugin_callable);
    }

    #[tokio::test]
    async fn system_report_capability_returns_json() {
        let ctx = PluginContext::new(
            flick_domain::uncancelable(),
            std::sync::Arc::new(flick_domain::HostInfo::default()),
            flick_domain::ConfigSnapshot::empty(),
            crate::PLUGIN_ID,
            std::sync::Arc::new(flick_domain::NoopPaths),
        );
        let response = SystemReportCapability
            .invoke(
                CapabilityRequest {
                    capability: CapabilityId::from_static(SYSTEM_REPORT_CAPABILITY_ID),
                    input: flick_domain::ActionInput::none(),
                },
                ctx,
            )
            .await
            .expect("host report collects");
        let ActionOutcome::Data(value) = response.output else {
            panic!("expected data output");
        };
        // 断言结构而不是具体值：内容随机器与运行环境变化。
        assert!(value.get("os_name").is_some(), "value: {value}");
        assert!(value.get("kernel").is_some(), "value: {value}");
        assert!(value.get("memory_total_gib").is_some(), "value: {value}");
    }
}
