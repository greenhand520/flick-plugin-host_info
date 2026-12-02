//! IP 信息数据模型（平台无关）：结构体定义与 JSON 序列化/反序列化。
//!
//! 具体的网络接口 / 公网地址探针位于 `platform/<os>.rs`，由
//! `platform::collect_ip()` 在编译期按目标平台分派，便于后续扩展。

use serde_json::{json, Value};

/// 单个网络接口的信息。
#[derive(Clone, Debug, Default)]
pub struct NetInterface {
    /// 接口名（如 `wlan0`、`eth0`、`lo`、`tun0`）。
    pub name: String,
    /// 接口类型的中文说明（如 `无线网卡`、`有线网卡`、`本机回环`、`虚拟接口（代理/隧道）`）。
    pub kind: String,
    /// 内核驱动名（如 `example_driver`），未知时为空。
    pub driver: String,
    /// 运行状态（`up` / `down` / `unknown`）。
    pub state: String,
    /// MAC 地址（大写十六进制），无则为空。
    pub mac: String,
    /// IPv4 地址列表（带前缀长度，如 `192.0.2.10/24`）。
    pub ipv4: Vec<String>,
    /// IPv6 地址列表（带前缀长度）。
    pub ipv6: Vec<String>,
}

/// 一次 IP 信息快照。
#[derive(Clone, Debug, Default)]
pub struct IpReport {
    /// 内网 IPv4 地址（多个以 `, ` 连接）。
    pub lan_ipv4: String,
    /// 内网 IPv6 地址（仅全局 / ULA，不含链路本地）。
    pub lan_ipv6: String,
    /// 内网主接口名。
    pub lan_interface: String,
    /// 公网 IP（直连 / 国内出口）。
    pub public_ip: String,
    /// 公网 IP 对应的地址（国家 省 市）。
    pub public_addr: String,
    /// 公网 IP 对应的运营商。
    pub public_isp: String,
    /// 公网地址对应的国旗 emoji（来自接口返回的国家代码 / emoji）。
    pub public_flag: String,
    /// 国外 IP（海外出口 / 代理出口）。
    pub foreign_ip: String,
    /// 国外 IP 对应的地址。
    pub foreign_addr: String,
    /// 国外 IP 对应的运营商。
    pub foreign_isp: String,
    /// 国外地址对应的国旗 emoji。
    pub foreign_flag: String,
    /// 位置描述（经纬度或地址）。
    pub location: String,
    /// 全部网络接口。
    pub interfaces: Vec<NetInterface>,
    /// 是否仍在后台补齐网络地理信息（`true` 时公网 / 国外字段尚不可信）。
    pub pending: bool,
}

impl IpReport {
    /// 采集当前主机的 IP 信息（按编译目标分派到对应平台实现）。
    ///
    /// 会阻塞到公网 / 国外两条网络链路都结束或超时，适合放在后台线程调用。
    pub fn collect() -> Self {
        crate::platform::collect_ip()
    }

    /// 在给定预算内尽量采集 IP 信息，超时即返回「未完成」快照。
    ///
    /// 网络接口来自本地命令（通常 <10ms），一定返回；公网 / 国外地理信息
    /// 最多等待 `budget`，超时则置 [`IpReport::pending`] 为 `true`，由调用方
    /// 稍后在后台补齐全量数据。这样点击动作后可以立刻弹出 Surface。
    pub fn collect_quick(budget: std::time::Duration) -> Self {
        crate::platform::collect_ip_with_budget(budget)
    }

    /// 序列化为 `serde_json::Value`，用于经 Surface 参数传递给原生视图。
    pub fn to_json(&self) -> Value {
        let interfaces: Vec<Value> = self
            .interfaces
            .iter()
            .map(|i| {
                json!({
                    "name": i.name,
                    "kind": i.kind,
                    "driver": i.driver,
                    "state": i.state,
                    "mac": i.mac,
                    "ipv4": i.ipv4,
                    "ipv6": i.ipv6,
                })
            })
            .collect();
        json!({
            "lan_ipv4": self.lan_ipv4,
            "lan_ipv6": self.lan_ipv6,
            "lan_interface": self.lan_interface,
            "public_ip": self.public_ip,
            "public_addr": self.public_addr,
            "public_isp": self.public_isp,
            "public_flag": self.public_flag,
            "foreign_ip": self.foreign_ip,
            "foreign_addr": self.foreign_addr,
            "foreign_isp": self.foreign_isp,
            "foreign_flag": self.foreign_flag,
            "location": self.location,
            "interfaces": interfaces,
            "pending": self.pending,
        })
    }

    /// 从 `serde_json::Value` 还原快照。
    pub fn from_json(v: &Value) -> Self {
        fn s(v: &Value, k: &str) -> String {
            v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
        }
        fn arr(v: &Value, k: &str) -> Vec<String> {
            v.get(k)
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default()
        }
        let interfaces = v
            .get("interfaces")
            .and_then(|x| x.as_array())
            .map(|a| {
                a.iter()
                    .map(|o| NetInterface {
                        name: s(o, "name"),
                        kind: s(o, "kind"),
                        driver: s(o, "driver"),
                        state: s(o, "state"),
                        mac: s(o, "mac"),
                        ipv4: arr(o, "ipv4"),
                        ipv6: arr(o, "ipv6"),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            lan_ipv4: s(v, "lan_ipv4"),
            lan_ipv6: s(v, "lan_ipv6"),
            lan_interface: s(v, "lan_interface"),
            public_ip: s(v, "public_ip"),
            public_addr: s(v, "public_addr"),
            public_isp: s(v, "public_isp"),
            public_flag: s(v, "public_flag"),
            foreign_ip: s(v, "foreign_ip"),
            foreign_addr: s(v, "foreign_addr"),
            foreign_isp: s(v, "foreign_isp"),
            foreign_flag: s(v, "foreign_flag"),
            location: s(v, "location"),
            interfaces,
            pending: v.get("pending").and_then(|x| x.as_bool()).unwrap_or(false),
        }
    }
}

/// 根据接口名、链路类型与是否 USB 设备推断接口的人话含义。
pub(crate) fn classify_interface(name: &str, link_type: &str, is_usb: bool) -> &'static str {
    let n = name.to_ascii_lowercase();
    if n == "lo" || link_type == "loopback" {
        return "本机回环";
    }
    if n.starts_with("wl") || n.contains("wifi") || n.contains("wi-fi") {
        return "无线网卡";
    }
    if n.starts_with("docker")
        || n.starts_with("veth")
        || n.starts_with("br-")
        || n.starts_with("virbr")
        || n.starts_with("vmnet")
        || n.starts_with("vboxnet")
        || n.starts_with("cni")
        || n.starts_with("flannel")
        || n.starts_with("cali")
        || n.starts_with("podman")
    {
        return "容器 / 虚拟网桥";
    }
    if n == "meta"
        || n.starts_with("tun")
        || n.starts_with("tap")
        || n.starts_with("utun")
        || n.starts_with("wg")
        || n.starts_with("tailscale")
        || n.starts_with("zt")
        || n.starts_with("nordlynx")
        || n.starts_with("proton")
    {
        return "虚拟接口（代理 / 隧道）";
    }
    if n.starts_with("ppp") || n.starts_with("wwan") || n.starts_with("rmnet") {
        return "移动网络接口";
    }
    if is_usb {
        return "USB 网卡";
    }
    if n.starts_with("en") || n.starts_with("eth") || n.starts_with("wl") || n.starts_with("em") {
        return "有线网卡";
    }
    "网络接口"
}

/// 把两位国家/地区代码转换为国旗 emoji（如 `US` → 🇺🇸）。
fn flag_emoji(code: &str) -> String {
    let letters: Vec<char> = code
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if letters.len() != 2 {
        return String::new();
    }
    letters
        .iter()
        .filter_map(|c| char::from_u32(0x1F1E6 + (*c as u32 - 'A' as u32)))
        .collect()
}

/// 由接口返回的国家代码 / 国家名称 / emoji 生成国旗，优先使用接口给的 emoji。
///
/// 参考 JS 实现：`wan_has_proxy` 中直接使用 ipgeolocation 返回的 `country_emoji`，
/// 这里同样以接口字段为准；只有接口只给国家名称时才做名称 → 代码映射。
pub(crate) fn flag_from_geo_fields(code: &str, name: &str, emoji: &str) -> String {
    if !emoji.trim().is_empty() {
        return emoji.trim().to_string();
    }
    let mut code = code.trim().to_uppercase();
    if code.len() != 2 || !code.chars().all(|c| c.is_ascii_alphabetic()) {
        code = country_code_from_name(name);
    }
    flag_emoji(&code)
}

/// 国家/地区名称 → 两位国家代码（只做固定名称映射，不从地址文本猜测）。
fn country_code_from_name(name: &str) -> String {
    let n = name.trim().to_lowercase();
    if n.is_empty() {
        return String::new();
    }
    const NAMES: &[(&str, &str)] = &[
        ("中国香港", "HK"),
        ("香港", "HK"),
        ("中国台湾", "TW"),
        ("台湾", "TW"),
        ("中国澳门", "MO"),
        ("澳门", "MO"),
        ("中国", "CN"),
        ("中华人民共和国", "CN"),
        ("china", "CN"),
        ("美国", "US"),
        ("united states", "US"),
        ("日本", "JP"),
        ("japan", "JP"),
        ("韩国", "KR"),
        ("korea", "KR"),
        ("英国", "GB"),
        ("united kingdom", "GB"),
        ("德国", "DE"),
        ("germany", "DE"),
        ("法国", "FR"),
        ("france", "FR"),
        ("加拿大", "CA"),
        ("canada", "CA"),
        ("澳大利亚", "AU"),
        ("australia", "AU"),
        ("新加坡", "SG"),
        ("singapore", "SG"),
        ("俄罗斯", "RU"),
        ("russia", "RU"),
        ("印度", "IN"),
        ("india", "IN"),
        ("巴西", "BR"),
        ("brazil", "BR"),
        ("荷兰", "NL"),
        ("netherlands", "NL"),
        ("瑞士", "CH"),
        ("switzerland", "CH"),
        ("意大利", "IT"),
        ("italy", "IT"),
        ("西班牙", "ES"),
        ("spain", "ES"),
        ("瑞典", "SE"),
        ("sweden", "SE"),
        ("挪威", "NO"),
        ("norway", "NO"),
        ("芬兰", "FI"),
        ("finland", "FI"),
        ("波兰", "PL"),
        ("poland", "PL"),
        ("土耳其", "TR"),
        ("turkey", "TR"),
        ("泰国", "TH"),
        ("thailand", "TH"),
        ("越南", "VN"),
        ("vietnam", "VN"),
        ("马来西亚", "MY"),
        ("malaysia", "MY"),
        ("印度尼西亚", "ID"),
        ("indonesia", "ID"),
        ("菲律宾", "PH"),
        ("philippines", "PH"),
        ("阿联酋", "AE"),
        ("united arab emirates", "AE"),
        ("沙特", "SA"),
        ("saudi", "SA"),
        ("以色列", "IL"),
        ("israel", "IL"),
        ("墨西哥", "MX"),
        ("mexico", "MX"),
        ("阿根廷", "AR"),
        ("argentina", "AR"),
        ("南非", "ZA"),
        ("south africa", "ZA"),
        ("埃及", "EG"),
        ("egypt", "EG"),
        ("乌克兰", "UA"),
        ("ukraine", "UA"),
    ];
    for (key, code) in NAMES {
        if n.contains(key) {
            return (*code).to_string();
        }
    }
    String::new()
}

/// 去掉 IPv4 地址的前缀长度（`192.0.2.10/24, 198.51.100.2/24` → `192.0.2.10, 198.51.100.2`）。
pub fn ip_only(value: &str) -> String {
    let parts: Vec<String> = value
        .split(',')
        .map(|item| {
            item.trim()
                .split('/')
                .next()
                .unwrap_or("")
                .trim()
                .to_string()
        })
        .filter(|item| !item.is_empty())
        .collect();
    if parts.is_empty() {
        value.trim().to_string()
    } else {
        parts.join(", ")
    }
}

/// 返回带国旗前缀的地址文本（`flag` 为空时原样返回）。
pub fn display_address(addr: &str, flag: &str) -> String {
    let addr = addr.trim();
    if flag.trim().is_empty() || addr.is_empty() {
        addr.to_string()
    } else {
        format!("{} {}", flag.trim(), addr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_keeps_fields() {
        // 使用中性示例数据，避免泄漏任何真实网络信息。
        let mut r = IpReport::default();
        r.lan_ipv4 = "192.0.2.10".into();
        r.public_ip = "203.0.113.7".into();
        r.interfaces.push(NetInterface {
            name: "example0".into(),
            kind: "有线网卡".into(),
            driver: "example".into(),
            state: "up".into(),
            mac: "02:00:00:00:00:01".into(),
            ipv4: vec!["192.0.2.10/24".into()],
            ipv6: vec![],
        });
        let back = IpReport::from_json(&r.to_json());
        assert_eq!(back.lan_ipv4, "192.0.2.10");
        assert_eq!(back.interfaces.len(), 1);
        assert_eq!(back.interfaces[0].ipv4[0], "192.0.2.10/24");
    }

    #[test]
    fn collect_ip_does_not_panic() {
        let r = IpReport::collect();
        // 只验证采集过程不 panic，且可正常序列化。
        assert!(r.to_json().is_object());
    }

    #[test]
    fn ip_only_strips_prefix_len() {
        assert_eq!(ip_only("192.0.2.10/24"), "192.0.2.10");
        assert_eq!(
            ip_only("192.0.2.10/24, 198.51.100.2/24"),
            "192.0.2.10, 198.51.100.2"
        );
        assert_eq!(ip_only("未分配"), "未分配");
    }

    #[test]
    fn address_flag_uses_api_country_fields() {
        // 优先使用接口返回的 country_emoji。
        assert_eq!(flag_from_geo_fields("", "", "🇺🇸"), "🇺🇸");
        // 其次使用接口返回的 country_code。
        assert_eq!(flag_from_geo_fields("US", "United States", ""), "🇺🇸");
        assert_eq!(flag_from_geo_fields("GB", "", ""), "🇬🇧");
        // 只给国家名称时做固定名称映射。
        assert_eq!(flag_from_geo_fields("", "中国", ""), "🇨🇳");
        assert_eq!(flag_from_geo_fields("", "未知地区", ""), "");
        assert_eq!(
            display_address("中国 示例省 示例市", "🇨🇳"),
            "🇨🇳 中国 示例省 示例市"
        );
    }

    #[test]
    fn classify_interface_recognises_common_kind() {
        assert_eq!(classify_interface("lo", "loopback", false), "本机回环");
        assert_eq!(classify_interface("wlan0", "ether", false), "无线网卡");
        assert_eq!(
            classify_interface("docker0", "ether", false),
            "容器 / 虚拟网桥"
        );
        assert_eq!(
            classify_interface("tun0", "none", false),
            "虚拟接口（代理 / 隧道）"
        );
        assert_eq!(classify_interface("eth1", "ether", true), "USB 网卡");
    }
}
