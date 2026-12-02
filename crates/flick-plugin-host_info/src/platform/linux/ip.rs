//! Linux 平台的 IP 信息采集实现。
//!
//! 网络接口来自 `ip -j addr`（本地只读命令），公网 / 国外 IP 通过 `curl`
//! 访问多个公共服务并逐级兜底。与主机信息采集（`system.rs`）拆分，便于维护。

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::system::{driver_name, read_file, run};
use crate::ip::{classify_interface, flag_from_geo_fields, IpReport, NetInterface};

// ===== IP 信息采集 =====

/// 一次外部地理信息查询的结果。
#[derive(Clone, Debug, Default)]
struct GeoInfo {
    /// IP 地址。
    ip: String,
    /// 地址（国家 省 市，尽量去重）。
    addr: String,
    /// 运营商 / 组织。
    isp: String,
    /// 接口返回的国家/地区代码（ISO 3166-1 alpha-2，如 `US`）。
    country_code: String,
    /// 接口返回的国家/地区名称。
    country_name: String,
    /// 接口返回的国旗 emoji（ipgeolocation 等会直接给出）。
    country_emoji: String,
    /// 位置（经纬度优先，其次地址）。
    location: String,
}

/// 单条地理信息链路的总时限：链内地址并行竞速，取最先返回的成功结果。
const GEO_CHAIN_TIMEOUT: Duration = Duration::from_millis(3500);

/// 公网 / 国外两条网络链路的标识，用于从共享 channel 区分结果来源。
#[derive(Clone, Copy)]
enum Link {
    /// 国内直连出口。
    Public,
    /// 海外 / 代理出口。
    Foreign,
}

/// 采集 Linux 的 IP 信息（完整采集，仅受单链路总时限约束）。
pub(crate) fn collect_ip() -> IpReport {
    collect_ip_with_budget(Duration::from_secs(8))
}

/// 在 `budget` 内采集 IP 信息，超时未完成的地理信息由 `pending` 标记。
///
/// 网络接口来自本地 `ip -j addr`（通常 <10ms），一定会返回；公网 / 国外
/// 两条网络链路最多等待 `budget`，任一未完成即置 `pending = true`，
/// 由调用方稍后在后台补齐全量数据。
pub(crate) fn collect_ip_with_budget(budget: Duration) -> IpReport {
    let started = Instant::now();

    // 公网 / 国外查询走网络，放到后台线程并行执行，结果经 channel 回传，
    // 这样主线程可以按预算超时放弃等待，而不是 join 到两条链全部结束。
    // 每条链路无论成功与否都会回传一个结果，便于区分「查完了但没有」
    // 与「还在查」：前者应展示「未获取」，后者应展示「查询中」。
    let (tx, rx) = mpsc::channel::<(Link, Option<GeoInfo>)>();
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send((Link::Public, fetch_public_geo()));
        });
    }
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send((Link::Foreign, fetch_foreign_geo()));
        });
    }
    // 主线程不参与发送，及时释放，避免 channel 永不关闭。
    drop(tx);

    // 网络接口来自 `ip -j addr`，本地命令、无需联网。
    let interfaces = run("ip", &["-j", "addr"])
        .map(|s| interfaces_from_ip_json(&s))
        .unwrap_or_default();
    let (lan_ipv4, lan_ipv6, lan_interface) = choose_lan(&interfaces);

    // 按剩余预算收取两条链路的结果，先到先收，不做固定顺序等待。
    let deadline = started + budget;
    let mut public: Option<GeoInfo> = None;
    let mut foreign: Option<GeoInfo> = None;
    let mut public_done = false;
    let mut foreign_done = false;
    while !public_done || !foreign_done {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match rx.recv_timeout(remaining) {
            Ok((Link::Public, geo)) => {
                public = geo;
                public_done = true;
            }
            Ok((Link::Foreign, geo)) => {
                foreign = geo;
                foreign_done = true;
            }
            // 预算内没等到结果：标记未完成，稍后由调用方在后台补齐。
            Err(mpsc::RecvTimeoutError::Timeout) => break,
            // 发送端全部退出，说明两条链路都已有结论（可能为空）。
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    // 只有「链路还没给结论」才算未完成；查完但没有结果是真实结果。
    let pending = !(public_done && foreign_done);
    let public = public.unwrap_or_default();
    let foreign = foreign.unwrap_or_default();

    // 位置优先取国内直连出口的地理信息；没有时退回国外出口的位置。
    let location = if !public.location.is_empty() {
        public.location.clone()
    } else {
        foreign.location.clone()
    };
    // 公网与国外是两条独立链路，互不补位，保证「公网」「国外」分别展示。
    let public_ip = public.ip.clone();
    let public_addr = public.addr.clone();
    let public_isp = public.isp.clone();
    // 国旗以接口返回的国家代码 / emoji 为准，不在本地根据地址文本猜测。
    let public_flag = flag_from_geo_fields(
        &public.country_code,
        &public.country_name,
        &public.country_emoji,
    );
    let foreign_flag = flag_from_geo_fields(
        &foreign.country_code,
        &foreign.country_name,
        &foreign.country_emoji,
    );

    IpReport {
        lan_ipv4,
        lan_ipv6,
        lan_interface,
        public_ip,
        public_addr,
        public_isp,
        public_flag,
        foreign_ip: foreign.ip,
        foreign_addr: foreign.addr,
        foreign_isp: foreign.isp,
        foreign_flag,
        location,
        interfaces,
        pending,
    }
}

/// 执行一次 HTTP GET，返回响应正文（curl 不可用或为空时返回 `None`）。
fn http_get(url: &str) -> Option<String> {
    let output = Command::new("curl")
        .args([
            "-sL",
            "--connect-timeout",
            "2",
            "--max-time",
            "3",
            "-A",
            "curl/8.1.2",
            url,
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

/// 从 JSON 对象中按键顺序取第一个非空字符串。
fn pick(v: &serde_json::Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(s) = v.get(*k).and_then(|x| x.as_str()) {
            let t = s.trim();
            if !t.is_empty() {
                return t.to_string();
            }
        }
    }
    String::new()
}

/// 从 JSON 对象中按键顺序取第一个非空数值（转成字符串）。
fn pick_num(v: &serde_json::Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(x) = v.get(*k) {
            if let Some(n) = x.as_f64() {
                return format!("{n}");
            }
            if let Some(s) = x.as_str() {
                if !s.trim().is_empty() {
                    return s.trim().to_string();
                }
            }
        }
    }
    String::new()
}

/// 按顺序拼接非空片段并去重（忽略大小写）。
fn join_unique(parts: &[String]) -> String {
    let mut out: Vec<String> = Vec::new();
    for p in parts {
        let p = p.trim();
        if p.is_empty() || out.iter().any(|x| x.eq_ignore_ascii_case(p)) {
            continue;
        }
        out.push(p.to_string());
    }
    out.join(" ")
}

/// 解析地理信息 JSON。兼容 `{data:{...}}` 包裹的返回（如 my.ip.cn）。
fn parse_geo_value(v: &serde_json::Value) -> Option<GeoInfo> {
    let ip = pick(v, &["ip", "ip_addr", "query"]);
    if ip.is_empty() {
        return None;
    }
    let raw_country = pick(v, &["country", "country_name", "nation"]);
    let mut country_code = pick(
        v,
        &[
            "country_code",
            "country_code2",
            "country_iso",
            "country_iso_code",
            "countryCode",
        ],
    );
    let mut country_name = raw_country.clone();
    // 有些接口（如 ipinfo）把 `country` 直接给成两位国家代码。
    if country_code.is_empty()
        && raw_country.len() == 2
        && raw_country.chars().all(|c| c.is_ascii_alphabetic())
    {
        country_code = raw_country.clone();
        country_name.clear();
    }
    let country_emoji = pick(v, &["country_emoji"]);
    let country = if country_name.is_empty() {
        raw_country
    } else {
        country_name.clone()
    };
    let region = pick(
        v,
        &["region", "region_name", "province", "state_prov", "state"],
    );
    let city = pick(v, &["city"]);
    let district = pick(v, &["district", "area"]);
    let addr = join_unique(&[country, region, city, district]);
    let isp = pick(
        v,
        &[
            "isp",
            "org",
            "organization",
            "asn_organization",
            "as",
            "company",
        ],
    );

    let mut location = String::new();
    if let Some(loc) = v.get("loc").and_then(|x| x.as_str()) {
        if loc.contains(',') {
            location = loc.replace(',', ", ");
        }
    }
    if location.is_empty() {
        let lat = pick_num(v, &["latitude", "lat"]);
        let lon = pick_num(v, &["longitude", "lon", "lng"]);
        if !lat.is_empty() && !lon.is_empty() {
            location = format!("{lat}, {lon}");
        }
    }

    Some(GeoInfo {
        ip,
        addr,
        isp,
        country_code,
        country_name,
        country_emoji,
        location,
    })
}

/// 解析纯文本形式的返回（如 `myip.ipip.net` 的「当前 IP：x 来自于：中国 示例省 示例市 联通」）。
fn parse_plain_geo(body: &str) -> Option<GeoInfo> {
    // 从空白分隔的 token 中提取第一个合法 IP（容忍前缀标点，如 `IP：<ip>`）。
    let ip = body
        .split_whitespace()
        .map(|t| t.trim_matches(|c: char| !(c.is_ascii_hexdigit() || c == '.' || c == ':')))
        .find_map(|t| t.parse::<std::net::IpAddr>().ok())?;

    let mut addr = String::new();
    let mut isp = String::new();
    let mut country_name = String::new();
    for sep in [
        "来自于：",
        "来自于:",
        "来自：",
        "来自:",
        "归属地：",
        "归属地:",
        "地址：",
        "地址:",
    ] {
        if let Some(pos) = body.find(sep) {
            let rest = body[pos + sep.len()..].lines().next().unwrap_or("").trim();
            let mut parts: Vec<String> = rest
                .split_whitespace()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if let Some(last) = parts.last() {
                if ["电信", "联通", "移动", "铁通", "广电", "教育网"]
                    .iter()
                    .any(|k| last.contains(k))
                {
                    isp = parts.pop().unwrap_or_default();
                }
            }
            country_name = parts.first().cloned().unwrap_or_default();
            addr = parts.join(" ");
            break;
        }
    }
    Some(GeoInfo {
        ip: ip.to_string(),
        addr,
        isp,
        country_code: String::new(),
        country_name,
        country_emoji: String::new(),
        location: String::new(),
    })
}

/// 解析任意响应正文：JSON 走 [`parse_geo_value`]，纯文本走 [`parse_plain_geo`]。
fn parse_geo_body(body: &str) -> Option<GeoInfo> {
    let body = body.trim();
    if body.starts_with('{') {
        let v: serde_json::Value = serde_json::from_str(body).ok()?;
        // my.ip.cn / qifu 等把结果放在 data 字段里。
        if let Some(data) = v.get("data").filter(|d| d.is_object()) {
            return parse_geo_value(data);
        }
        return parse_geo_value(&v);
    }
    parse_plain_geo(body)
}

/// 国内直连出口候选地址（返回「当前 IP / 归属地」）。
const PUBLIC_GEO_URLS: &[&str] = &[
    "https://myip.ipip.net",
    "https://my.ip.cn/json/",
    "https://qifu-api.baidubce.com/ip/local/geo/v1/district?ip=",
    "https://ip.3322.net",
    // 最后兜底：拿得到 IP，但没有归属地。
    "https://api.ipify.org?format=json",
];

/// 海外 / 代理出口候选地址。
///
/// 这些地址在中国大陆网络下可用性差异极大，实测结果：
/// `ip-api.com` 稳定 0.6–0.7s 命中；`ipwho.is` / `api.ip.sb` 偶发超时但多数可用；
/// `ifconfig.co` 抖动明显；`ipinfo.io` 对 curl UA 直接返回 406、`api.myip.com`
/// 始终连不通，已从候选列表中移除，避免白白占用并发线程。
const FOREIGN_GEO_URLS: &[&str] = &[
    "http://ip-api.com/json/?lang=zh-CN",
    "https://ipwho.is/",
    "https://api.ip.sb/geoip",
    "https://ifconfig.co/json",
];

/// 并行请求一组地址，返回最先解析成功的非空结果。
///
/// 这些公共服务各自都有概率超时或被限流，串行兜底会把多个超时累加起来；
/// 并行竞速后总耗时约等于「最快的那个」，稳定性也由「任一成功」保证。
fn fetch_first(urls: &[&str], timeout: Duration) -> Option<GeoInfo> {
    let (tx, rx) = mpsc::channel::<GeoInfo>();
    for url in urls {
        let tx = tx.clone();
        let url = (*url).to_string();
        std::thread::spawn(move || {
            if let Some(body) = http_get(&url) {
                if let Some(geo) = parse_geo_body(&body) {
                    if !geo.ip.is_empty() {
                        let _ = tx.send(geo);
                    }
                }
            }
        });
    }
    // 主线程不参与发送，全部失败时 channel 会断开，`recv_timeout` 立即返回。
    drop(tx);
    rx.recv_timeout(timeout).ok()
}

/// 查询公网 IP（国内直连出口，优先不经过代理的国内服务）。
fn fetch_public_geo() -> Option<GeoInfo> {
    fetch_first(PUBLIC_GEO_URLS, GEO_CHAIN_TIMEOUT)
}

/// 查询国外（海外 / 代理出口）IP 与地理位置。
fn fetch_foreign_geo() -> Option<GeoInfo> {
    fetch_first(FOREIGN_GEO_URLS, GEO_CHAIN_TIMEOUT)
}

/// 从 `ip -j addr` 的 JSON 输出解析全部网络接口。
fn interfaces_from_ip_json(text: &str) -> Vec<NetInterface> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    let Some(items) = v.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for o in items {
        let name = o.get("ifname").and_then(|x| x.as_str()).unwrap_or("");
        if name.is_empty() {
            continue;
        }
        let name = name.to_string();
        let link_type = o.get("link_type").and_then(|x| x.as_str()).unwrap_or("");
        let base = format!("/sys/class/net/{name}");
        // device 的 canonical 路径含 `/usb` 即视为 USB 外置网卡。
        let is_usb = fs::canonicalize(format!("{base}/device"))
            .map(|p| p.to_string_lossy().contains("/usb"))
            .unwrap_or(false);
        let kind = classify_interface(&name, link_type, is_usb).to_string();
        let driver = driver_name(Path::new(&base)).unwrap_or_default();
        let state = read_file(format!("{base}/operstate"))
            .or_else(|| {
                o.get("operstate")
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_default();
        let mac = o
            .get("address")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_uppercase();

        let mut ipv4 = Vec::new();
        let mut ipv6 = Vec::new();
        if let Some(addrs) = o.get("addr_info").and_then(|x| x.as_array()) {
            for a in addrs {
                let fam = a.get("family").and_then(|x| x.as_str()).unwrap_or("");
                let local = a.get("local").and_then(|x| x.as_str()).unwrap_or("");
                if local.is_empty() {
                    continue;
                }
                let val = match a.get("prefixlen").and_then(|x| x.as_u64()) {
                    Some(p) => format!("{local}/{p}"),
                    None => local.to_string(),
                };
                match fam {
                    "inet" => ipv4.push(val),
                    "inet6" => ipv6.push(val),
                    _ => {}
                }
            }
        }
        out.push(NetInterface {
            name,
            kind,
            driver,
            state,
            mac,
            ipv4,
            ipv6,
        });
    }
    out
}

/// 是否为可用的全局 IPv4（排除回环与链路本地）。
fn is_global_v4(addr: &str) -> bool {
    let ip = addr.split('/').next().unwrap_or("");
    !(ip.is_empty() || ip.starts_with("127.") || ip.starts_with("169.254.") || ip == "0.0.0.0")
}

/// 是否为可用的全局 IPv6（排除回环与链路本地）。
fn is_global_v6(addr: &str) -> bool {
    let ip = addr.split('/').next().unwrap_or("").to_ascii_lowercase();
    !(ip.is_empty() || ip == "::1" || ip.starts_with("fe80") || ip.starts_with("::"))
}

/// 用分隔符拼接列表，空列表给出兜底文案。
fn join_or(items: Vec<String>, fallback: &str) -> String {
    if items.is_empty() {
        fallback.to_string()
    } else {
        items.join(", ")
    }
}

/// 选出内网主接口，并提取其全局 IPv4 / IPv6。
fn choose_lan(ifaces: &[NetInterface]) -> (String, String, String) {
    let mut best: Option<(&NetInterface, i32)> = None;
    for i in ifaces {
        // 跳过回环与虚拟接口，优先真实物理网卡。
        if matches!(
            i.kind.as_str(),
            "本机回环" | "容器 / 虚拟网桥" | "虚拟接口（代理 / 隧道）"
        ) {
            continue;
        }
        let mut score = 0i32;
        if matches!(i.kind.as_str(), "无线网卡" | "有线网卡" | "USB 网卡") {
            score += 50;
        }
        if i.state == "up" {
            score += 30;
        }
        if i.ipv4.iter().any(|a| is_global_v4(a)) {
            score += 40;
        }
        if i.ipv4.iter().any(|a| a.starts_with("192.168.")) {
            score += 15;
        }
        if best.as_ref().map(|(_, s)| score > *s).unwrap_or(true) {
            best = Some((i, score));
        }
    }

    let chosen = best
        .map(|(i, _)| i)
        .or_else(|| ifaces.iter().find(|i| i.name != "lo"));

    if let Some(i) = chosen {
        let v4: Vec<String> = i.ipv4.iter().filter(|a| is_global_v4(a)).cloned().collect();
        let v6: Vec<String> = i.ipv6.iter().filter(|a| is_global_v6(a)).cloned().collect();
        (join_or(v4, "未分配"), join_or(v6, "未分配"), i.name.clone())
    } else {
        ("未获取".to_string(), "未获取".to_string(), String::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_chinese_ip_response() {
        let g = parse_plain_geo("当前 IP：203.0.113.7  来自于：中国 示例省 示例市  联通").unwrap();
        assert_eq!(g.ip, "203.0.113.7");
        assert_eq!(g.addr, "中国 示例省 示例市");
        assert_eq!(g.isp, "联通");
    }

    #[test]
    fn parses_data_wrapped_json_response() {
        let g = parse_geo_body(
            r#"{"code":0,"data":{"ip":"203.0.113.8","country":"中国","prov":"上海","city":"上海市","isp":"电信"}}"#,
        )
        .unwrap();
        assert_eq!(g.ip, "203.0.113.8");
        assert!(g.addr.contains("中国"));
        assert_eq!(g.isp, "电信");
    }
}
