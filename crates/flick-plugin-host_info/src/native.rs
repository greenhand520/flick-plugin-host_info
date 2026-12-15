//! 主机信息原生自绘界面（基于 gpui-kit）。
//!
//! 采用现代扁平风格：三层布局，第一层三张大卡片（主机型号 / 系统信息 / 运行信息），
//! 第二层软件信息，第三层硬件信息。初始配色由宿主当前主题决定，运行中宿主切换
//! 主题时通过 `apply_theme` 回调同步重绘。所有配色以语义 token 形式集中定义。

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use flick_plugin_ui_gpui::col;
use flick_plugin_ui_gpui::{NativeSurface, NativeSurfaceFactory, NativeSurfaceInit};
use gpui_kit::component::label::Label;
use gpui_kit::*;

use crate::ip::{display_address, ip_only, IpReport, NetInterface};
use crate::report::SystemReport;
use crate::{IP_SURFACE_ID, PLUGIN_ID, SURFACE_ID};

/// 由 RGBA 四元组构成的颜色别名。
type Rgba8 = (u8, u8, u8, u8);

/// 宿主注入的 Surface 跳转回调。
///
/// 协议层的 `SurfaceHost::navigate` 不带插件 id（语义是「本插件的另一个
/// Surface」），视图要跳到指定插件时才需要目标插件；这里把宿主包成闭包，
/// 由调用方补上插件 id。
type NavigateFn = Rc<dyn Fn(&str, &str, BTreeMap<String, String>)>;

/// 判断是否应显示「跳到目标 Surface」的按钮。
///
/// 当本 Surface 就是从目标 Surface 跳转而来时隐藏按钮，避免 A→B→A 死循环；
/// 顶层打开或来自其它 Surface 时保持显示。
fn nav_visible(came_from: Option<&str>, target_surface_id: &str) -> bool {
    came_from != Some(target_surface_id)
}

/// 语义配色面板（暗色 / 亮色两套）。
#[derive(Clone, Copy)]
struct Palette {
    /// 页面背景。
    bg: Rgba8,
    /// 卡片背景。
    card: Rgba8,
    /// 主文本色。
    text: Rgba8,
    /// 次要文本色。
    muted: Rgba8,
    /// 边框色。
    border: Rgba8,
    /// 强调色。
    accent: Rgba8,
    /// 进度条轨道色。
    track: Rgba8,
    /// 成功 / 正向色。
    success: Rgba8,
    /// 警告色。
    warning: Rgba8,
}

impl Palette {
    /// 从宿主完整主题快照生成语义色板。
    fn from_snapshot(snapshot: &flick_domain::theme::ThemeSnapshot) -> Self {
        let palette = snapshot.palette();
        let color = |value: flick_domain::theme::ThemeColor| (value.r, value.g, value.b, value.a);
        Self {
            bg: color(palette.panel_bg),
            card: color(palette.surface),
            text: color(palette.text),
            muted: color(palette.text_muted),
            border: color(palette.border),
            accent: color(palette.accent),
            track: color(palette.border),
            success: color(palette.success),
            warning: color(palette.warning),
        }
    }
}

/// 创建一行文本。
fn txt(s: impl Into<String>, size: f32, color: Rgba8) -> Label {
    Label::new(s.into())
        .text_size(px(size))
        .text_color(col(color))
}

/// 标准卡片容器。
fn card(p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .p(px(16.0))
        .rounded(px(13.0))
        .bg(col(p.card))
        .border_1()
        .border_color(col(p.border))
}

/// 一行「标签 - 值」。
fn kv_row(p: &Palette, key: &str, value: &str) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .w_full()
        .child(txt(key, 11.0, p.muted))
        .child(txt(value, 12.0, p.text))
        .into_any_element()
}

/// 矩形进度条。
fn bar(p: &Palette, ratio: f32, color: Rgba8) -> AnyElement {
    let r = ratio.clamp(0.0, 1.0);
    div()
        .h(px(8.0))
        .w_full()
        .rounded(px(4.0))
        .overflow_hidden()
        .flex()
        .bg(col(p.track))
        .child(div().h_full().flex_basis(relative(r)).bg(col(color)))
        .into_any_element()
}

/// 带说明文字和进度条的运行指标行。
fn bar_row(p: &Palette, label: &str, hint: String, ratio: f32, color: Rgba8) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .w_full()
        .child(
            div()
                .flex()
                .flex_row()
                .justify_between()
                .w_full()
                .child(txt(label, 11.0, p.muted))
                .child(txt(hint, 11.0, p.muted)),
        )
        .child(bar(p, ratio, color))
        .into_any_element()
}

/// 多值列表行（左标签，右侧逐行文本）。
fn list_row(p: &Palette, key: &str, items: &[String]) -> AnyElement {
    let mut col = div().flex().flex_col().gap(px(2.0)).flex_1();
    if items.is_empty() {
        col = col.child(txt("未知", 12.0, p.muted));
    } else {
        for it in items {
            col = col.child(txt(it.clone(), 12.0, p.text));
        }
    }
    div()
        .flex()
        .flex_row()
        .items_start()
        .justify_between()
        .gap(px(16.0))
        .w_full()
        .child(div().flex_none().w(px(64.0)).child(txt(key, 11.0, p.muted)))
        .child(col)
        .into_any_element()
}

/// 硬件信息用的左对齐「标签 - 值」行（与 list_row 的键列宽度保持一致）。
fn hw_kv(p: &Palette, key: &str, value: &str) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(16.0))
        .w_full()
        .child(div().flex_none().w(px(64.0)).child(txt(key, 11.0, p.muted)))
        .child(div().flex_1().child(txt(value, 12.0, p.text)))
        .into_any_element()
}

/// 把列表项追加为一行文本。
fn push_list(out: &mut String, label: &str, items: &[String]) {
    out.push_str(label);
    out.push_str(": ");
    if items.is_empty() {
        out.push_str("未知");
    } else {
        out.push_str(&items.join(" | "));
    }
    out.push('\n');
}

/// 将完整信息拼装为纯文本，供「复制信息」按钮写入剪贴板。
fn clipboard_text(r: &SystemReport) -> String {
    let mut out = String::new();
    // 第一层：主机 / 系统 / 运行
    out.push_str(&format!("主机型号: {}\n", r.host_model));
    if !r.hostname.is_empty() {
        out.push_str(&format!("设备名称: {}\n", r.hostname));
    }
    if !r.board.is_empty() {
        out.push_str(&format!("主板型号: {}\n", r.board));
    }
    if !r.firmware.is_empty() {
        out.push_str(&format!("固件版本: {}\n", r.firmware));
    }
    out.push_str(&format!("操作系统: {} {}\n", r.os_name, r.os_version));
    out.push_str(&format!("内核: {}\n", r.kernel));
    out.push_str(&format!("架构: {}\n", r.arch));
    out.push_str(&format!("桌面环境: {}\n", r.desktop));
    out.push_str(&format!("窗口管理器: {}\n", r.wm));
    out.push_str(&format!("运行时长: {}\n", r.uptime));
    out.push_str(&format!(
        "内存: {:.1}/{:.1} GB ({:.0}%)\n",
        r.memory_used_gib, r.memory_total_gib, r.memory_percent
    ));
    out.push_str(&format!(
        "Swap: {:.1}/{:.1} GB ({:.0}%)\n",
        r.swap_used_gib, r.swap_total_gib, r.swap_percent
    ));
    if r.has_battery {
        out.push_str(&format!(
            "电池: {:.0}% · {}\n",
            r.battery_percent, r.battery_status
        ));
    } else {
        out.push_str("电池: 无电池 / 未检测到\n");
    }

    // 第二层：软件
    out.push_str("\n[软件信息]\n");
    out.push_str(&format!("软件包: {}\n", r.packages));
    out.push_str(&format!("Shell: {}\n", r.shell));
    out.push_str(&format!("字体: {}\n", r.fonts));
    out.push_str(&format!("终端: {}\n", r.terminal));
    out.push_str(&format!("终端字体: {}\n", r.terminal_font));
    out.push_str(&format!("区域: {}\n", r.locale));

    // 第三层：硬件
    out.push_str("\n[硬件信息]\n");
    out.push_str(&format!("处理器: {}\n", r.cpu));
    out.push_str(&format!("内存: {}\n", r.memory_hw));
    push_list(&mut out, "显卡", &r.gpus);
    push_list(&mut out, "硬盘", &r.disks);
    push_list(&mut out, "网卡", &r.networks);
    push_list(&mut out, "显示器", &r.displays);
    out
}

/// 主机信息原生视图。
pub struct HostInfoView {
    /// 打开面板时采样一次的信息快照。
    report: SystemReport,
    /// 当前配色（由宿主完整主题快照映射）。
    palette: Palette,
    /// 是否已点击过底部「复制信息」按钮（用于切换按钮文案）。
    copied: bool,
    /// 首份快照是否仍在后台采集中（导航进入时没有预置快照）。
    loading: bool,
    /// 宿主注入的跳转入口，用于切换到「IP 信息」Surface。
    navigate: NavigateFn,
    /// 本视图由哪个 Surface 打开；用于隐藏回跳按钮。
    came_from: Option<String>,
}

impl HostInfoView {
    /// 构造视图。
    fn new(
        report: SystemReport,
        palette: Palette,
        loading: bool,
        navigate: NavigateFn,
        came_from: Option<String>,
    ) -> Self {
        Self {
            report,
            palette,
            copied: false,
            loading,
            navigate,
            came_from,
        }
    }

    /// 切换主题（宿主主题变化时由 `apply_theme_snapshot` 回调调用）。
    fn set_palette(&mut self, palette: Palette) {
        self.palette = palette;
    }

    /// 后台采集完成后回填快照。
    fn apply_report(&mut self, report: SystemReport) {
        self.report = report;
        self.loading = false;
        self.copied = false;
    }
}

impl Render for HostInfoView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        // 首份快照还在后台采集：先给出占位，避免闪出一屏空白卡片。
        if self.loading {
            return div()
                .flex()
                .flex_col()
                .w_full()
                .p(px(6.0))
                .rounded(px(13.0))
                .overflow_hidden()
                .bg(col(p.bg))
                .child(
                    card(&p)
                        .w_full()
                        .child(txt("正在采集系统信息…", 13.0, p.muted)),
                )
                .into_any_element();
        }
        let r = &self.report;

        // 第一层：三张大卡片
        let mut card_model = card(&p)
            .flex_1()
            .child(txt("主机型号", 13.0, p.text).font_weight(FontWeight::SEMIBOLD))
            .child(txt(r.host_model.clone(), 19.0, p.text).font_weight(FontWeight::BOLD));
        if !r.hostname.is_empty() {
            card_model = card_model.child(txt(format!("设备名称 {}", r.hostname), 11.0, p.muted));
        }
        if !r.board.is_empty() {
            card_model = card_model.child(txt(format!("主板型号 {}", r.board), 11.0, p.muted));
        }
        if !r.firmware.is_empty() {
            card_model = card_model.child(txt(format!("固件版本 {}", r.firmware), 11.0, p.muted));
        }

        let card_system = card(&p)
            .flex_1()
            .child(txt("系统信息", 13.0, p.text).font_weight(FontWeight::SEMIBOLD))
            .child(kv_row(
                &p,
                "操作系统",
                &format!("{} {}", r.os_name, r.os_version),
            ))
            .child(kv_row(&p, "内核", &r.kernel))
            .child(kv_row(&p, "架构", &r.arch))
            .child(kv_row(&p, "桌面环境", &r.desktop))
            .child(kv_row(&p, "窗口管理器", &r.wm));

        let mut card_runtime = card(&p)
            .flex_1()
            .child(txt("运行信息", 13.0, p.text).font_weight(FontWeight::SEMIBOLD))
            .child(txt(r.uptime.clone(), 18.0, p.text).font_weight(FontWeight::SEMIBOLD))
            .child(bar_row(
                &p,
                "内存",
                format!(
                    "{:.1}/{:.1} GB · {:.0}%",
                    r.memory_used_gib, r.memory_total_gib, r.memory_percent
                ),
                (r.memory_percent / 100.0) as f32,
                p.accent,
            ))
            .child(bar_row(
                &p,
                "Swap",
                format!(
                    "{:.1}/{:.1} GB · {:.0}%",
                    r.swap_used_gib, r.swap_total_gib, r.swap_percent
                ),
                (r.swap_percent / 100.0) as f32,
                p.success,
            ));
        if r.has_battery {
            card_runtime = card_runtime.child(bar_row(
                &p,
                "电池",
                format!("{:.0}% · {}", r.battery_percent, r.battery_status),
                (r.battery_percent / 100.0) as f32,
                p.warning,
            ));
        } else {
            card_runtime = card_runtime.child(kv_row(&p, "电池", "无电池 / 未检测到"));
        }

        let layer1 = div()
            .flex()
            .flex_row()
            .items_stretch()
            .gap(px(12.0))
            .w_full()
            .child(card_model)
            .child(card_system)
            .child(card_runtime);

        // 第二层：软件信息（保持两列布局，两列的值均左对齐）
        let software = card(&p)
            .w_full()
            .child(txt("软件信息", 13.0, p.text).font_weight(FontWeight::SEMIBOLD))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(24.0))
                    .w_full()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .flex_1()
                            .child(hw_kv(&p, "软件包", &r.packages))
                            .child(hw_kv(&p, "Shell", &r.shell))
                            .child(hw_kv(&p, "字体", &r.fonts)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .flex_1()
                            .child(hw_kv(&p, "终端", &r.terminal))
                            .child(hw_kv(&p, "终端字体", &r.terminal_font))
                            .child(hw_kv(&p, "区域", &r.locale)),
                    ),
            );

        // 第三层：硬件信息
        let mut hardware = card(&p)
            .w_full()
            .child(txt("硬件信息", 13.0, p.text).font_weight(FontWeight::SEMIBOLD))
            .child(hw_kv(&p, "处理器", &r.cpu))
            .child(hw_kv(&p, "内存", &r.memory_hw))
            .child(list_row(&p, "显卡", &r.gpus))
            .child(list_row(&p, "硬盘", &r.disks))
            .child(list_row(&p, "网卡", &r.networks))
            .child(list_row(&p, "显示器", &r.displays));
        // 保证至少有内容（避免未使用 mut 警告在空分支时的死代码）。
        hardware = hardware.child(div().h(px(0.0)));

        // 「IP 信息」跳转按钮：放在「复制信息」之前，通过宿主导航能力切换 Surface。
        let ip_button = div()
            .id("host-nav-ip")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .px(px(14.0))
            .py(px(8.0))
            .rounded(px(10.0))
            .bg(col(p.card))
            .border_1()
            .border_color(col(p.border))
            .cursor_pointer()
            .hover(|s| s.opacity(0.9))
            .child(txt("IP 信息", 12.0, p.text))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    // 写剪贴板用的是外层的 `cx`（`on_mouse_down` 之前就算好了）。
                    let _ = cx;
                    let navigate = this.navigate.clone();
                    // 目标 Surface 打开后自行在后台采集首帧，导航链路不再附带骨架参数。
                    let params = BTreeMap::new();
                    navigate(PLUGIN_ID, IP_SURFACE_ID, params);
                }),
            );

        let to_ip = if nav_visible(self.came_from.as_deref(), IP_SURFACE_ID) {
            ip_button
        } else {
            div().id("host-nav-ip-hidden")
        };

        // 底部「复制信息」按钮：把全部信息以纯文本写入系统剪贴板。
        let footer = div()
            .flex()
            .flex_row()
            .justify_end()
            .items_center()
            .gap(px(8.0))
            .w_full()
            .child(to_ip)
            .child(
                div()
                    .id("host-copy-btn")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(14.0))
                    .py(px(8.0))
                    .rounded(px(10.0))
                    .bg(col(p.accent))
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .child(txt(
                        if self.copied {
                            "已复制 ✓"
                        } else {
                            "复制信息"
                        },
                        12.0,
                        (255, 255, 255, 255),
                    ))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _ev, _window, cx| {
                            // 写剪贴板用的是外层的 `cx`（`on_mouse_down` 之前就算好了）。
                            let _ = cx;
                            let text = clipboard_text(&this.report);
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            this.copied = true;
                            cx.notify();
                        }),
                    ),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .w_full()
            .p(px(6.0))
            .rounded(px(13.0))
            .overflow_hidden()
            .bg(col(p.bg))
            .child(layer1)
            .child(software)
            .child(hardware)
            .child(footer)
            .into_any_element()
    }
}

/// 原生视图工厂：从 Surface 参数还原信息快照并创建视图。
pub struct HostInfoFactory;

impl NativeSurfaceFactory for HostInfoFactory {
    fn create(&self, init: NativeSurfaceInit<'_>, cx: &mut App) -> NativeSurface {
        // 优先按 token 取进程内快照；导航进入时没有 token，先占位再后台补齐。
        let parsed = init
            .params
            .get(crate::REPORT_TOKEN_PARAM)
            .map(String::as_str)
            .and_then(|token| crate::system_report(Some(token)))
            .map(|report| (*report).clone());
        let loading = parsed.is_none();
        let report = parsed.unwrap_or_default();

        // 启动时按宿主完整主题快照决定初始配色；运行中由 `apply_theme_snapshot` 跟随切换。
        let palette = Palette::from_snapshot(init.theme_snapshot);
        let host = init.host.clone();
        let navigate: NavigateFn = Rc::new(move |plugin_id, surface_id, params| {
            let host = host.clone();
            let plugin_id = plugin_id.to_string();
            let surface_id = surface_id.to_string();
            // 协议只描述「跳到某个 Surface」；宿主按会话/clipboard 决定目标插件
            // 时并不需要 id，这里显式忽略，语义与旧回调的 `plugin_id` 参数一致。
            let _ = plugin_id;
            host.navigate(&surface_id, params);
        });
        let came_from = init.from_surface_id.map(str::to_string);

        let entity = cx.new(|_cx| HostInfoView::new(report, palette, loading, navigate, came_from));

        // 没有预置快照时在后台采集一次再回填（采集约 200ms，不能阻塞 UI 线程）。
        if loading {
            let weak = entity.downgrade();
            cx.spawn(async move |cx: &mut AsyncApp| {
                let report = cx
                    .background_spawn(async move { SystemReport::collect() })
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    this.apply_report(report);
                    cx.notify();
                });
            })
            .detach();
        }

        let weak = entity.downgrade();
        let mut surface = NativeSurface::new(entity.into());
        // 宿主主题变化时同步重绘（面板与独立窗口都会触发）。
        surface.apply_theme = Some(Box::new(move |cx, theme, _style| {
            let palette = Palette::from_snapshot(theme);
            let _ = weak.update(cx, |this, cx| {
                this.set_palette(palette);
                cx.notify();
            });
        }));
        surface
    }
}

/// 单行网络字段（左键名，右值）。
fn net_line(p: &Palette, key: &str, value: String) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(10.0))
        .w_full()
        .child(div().flex_none().w(px(44.0)).child(txt(key, 10.0, p.muted)))
        .child(div().flex_1().child(txt(value, 11.0, p.text)))
        .into_any_element()
}

/// 单个网络接口区块：接口名 + 含义 + 驱动 + 状态，随后 IPv4 / IPv6 / MAC。
fn iface_block(p: &Palette, i: &NetInterface) -> AnyElement {
    let state_color = if i.state == "up" { p.success } else { p.muted };
    let mut head = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .w_full()
        .child(txt(i.name.clone(), 13.0, p.text).font_weight(FontWeight::SEMIBOLD))
        .child(txt(i.kind.clone(), 11.0, p.accent));
    if !i.driver.is_empty() {
        head = head.child(txt(format!("· {}", i.driver), 11.0, p.muted));
    }
    head = head
        .child(div().flex_1())
        .child(txt(i.state.to_uppercase(), 11.0, state_color));

    let ipv4 = if i.ipv4.is_empty() {
        "未分配".to_string()
    } else {
        i.ipv4.join(", ")
    };
    let ipv6 = if i.ipv6.is_empty() {
        "未分配".to_string()
    } else {
        i.ipv6.join(", ")
    };
    let mac = if i.mac.is_empty() {
        "无".to_string()
    } else {
        i.mac.clone()
    };

    div()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .w_full()
        .pt(px(6.0))
        .child(head)
        .child(net_line(p, "IPv4", ipv4))
        .child(net_line(p, "IPv6", ipv6))
        .child(net_line(p, "MAC", mac))
        .into_any_element()
}

/// 将 IP 信息拼装为纯文本，供「复制信息」按钮写入剪贴板。
fn clipboard_text_ip(r: &IpReport) -> String {
    let mut out = String::new();
    out.push_str("[网络概览]\n");
    out.push_str(&format!("内网 IPv4: {}\n", ip_only(&r.lan_ipv4)));
    out.push_str(&format!("内网 IPv6: {}\n", r.lan_ipv6));
    out.push_str(&format!("内网接口: {}\n", r.lan_interface));
    out.push_str(&format!("公网 IP: {}\n", r.public_ip));
    out.push_str(&format!(
        "公网地址: {}\n",
        display_address(&r.public_addr, &r.public_flag)
    ));
    out.push_str(&format!("公网运营商: {}\n", r.public_isp));
    out.push_str(&format!("国外 IP: {}\n", r.foreign_ip));
    out.push_str(&format!(
        "国外地址: {}\n",
        display_address(&r.foreign_addr, &r.foreign_flag)
    ));
    out.push_str(&format!("国外运营商: {}\n", r.foreign_isp));

    out.push_str("\n[网络接口]\n");
    for i in &r.interfaces {
        out.push_str(&format!("{} · {} · {}\n", i.name, i.kind, i.state));
        if !i.driver.is_empty() {
            out.push_str(&format!("  驱动: {}\n", i.driver));
        }
        let ipv4 = if i.ipv4.is_empty() {
            "未分配".to_string()
        } else {
            i.ipv4.join(", ")
        };
        let ipv6 = if i.ipv6.is_empty() {
            "未分配".to_string()
        } else {
            i.ipv6.join(", ")
        };
        let mac = if i.mac.is_empty() {
            "无".to_string()
        } else {
            i.mac.clone()
        };
        out.push_str(&format!("  IPv4: {ipv4}\n"));
        out.push_str(&format!("  IPv6: {ipv6}\n"));
        out.push_str(&format!("  MAC: {mac}\n"));
    }
    out
}

/// 第一层卡片顶部的 IP 行：左侧大号 IP，右侧「复制」小按钮。
fn ip_card_head(
    p: &Palette,
    ip: String,
    copy_value: String,
    idx: u8,
    copied: bool,
    cx: &mut Context<IpView>,
) -> AnyElement {
    let shown = if ip.is_empty() {
        "未获取".to_string()
    } else {
        ip
    };
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .w_full()
        .child(txt(shown, 19.0, p.text).font_weight(FontWeight::BOLD));
    if !copy_value.is_empty() {
        let copy = copy_value;
        row = row.child(
            div()
                .id(format!("ip-copy-{idx}"))
                .flex()
                .flex_row()
                .items_center()
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(6.0))
                .bg(col(p.track))
                .cursor_pointer()
                .hover(|s| s.opacity(0.85))
                .child(txt(if copied { "已复制 ✓" } else { "复制" }, 10.0, p.muted))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, _window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                        this.copied = false;
                        this.copied_ip = Some(idx);
                        cx.notify();
                    }),
                ),
        );
    }
    row.into_any_element()
}

/// IP 信息原生视图。
pub struct IpView {
    /// 打开面板时采样一次的信息快照。
    report: IpReport,
    /// 当前配色（由宿主完整主题快照映射）。
    palette: Palette,
    /// 是否已点击过底部「复制信息」按钮（用于切换按钮文案）。
    copied: bool,
    /// 最近一次复制的是哪个卡片 IP（0=内网，1=公网，2=国外）。
    copied_ip: Option<u8>,
    /// 宿主注入的跳转入口，用于切换到「系统信息」Surface。
    navigate: NavigateFn,
    /// 本视图由哪个 Surface 打开；用于隐藏回跳按钮。
    came_from: Option<String>,
}

impl IpView {
    /// 构造视图。
    fn new(
        report: IpReport,
        palette: Palette,
        navigate: NavigateFn,
        came_from: Option<String>,
    ) -> Self {
        Self {
            report,
            palette,
            copied: false,
            copied_ip: None,
            navigate,
            came_from,
        }
    }

    /// 切换主题（宿主主题变化时由 `apply_theme_snapshot` 回调调用）。
    fn set_palette(&mut self, palette: Palette) {
        self.palette = palette;
    }

    /// 后台采集完成后替换快照（调用方负责触发重绘）。
    fn apply_report(&mut self, report: IpReport) {
        // 后台补全期间用户可能已经复制过内容，这里只重置复制状态，
        // 避免把「已复制」错标到新的 IP 上。
        if self.report.public_ip != report.public_ip || self.report.foreign_ip != report.foreign_ip
        {
            self.copied = false;
            self.copied_ip = None;
        }
        self.report = report;
    }
}

impl Render for IpView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let r = &self.report;

        // 网络地理信息仍在后台补齐时，用「查询中…」占位而不是展示空值。
        let pending = r.pending;
        let or_pending = |value: &str| -> String {
            if pending && value.trim().is_empty() {
                "查询中…".to_string()
            } else {
                value.to_string()
            }
        };
        let public_ip = or_pending(&r.public_ip);
        let foreign_ip = or_pending(&r.foreign_ip);

        // 上层：内网 / 公网 / 国外三张卡片，IP 旁带复制按钮。
        let lan_v4 = ip_only(&r.lan_ipv4);
        let copied_ip = self.copied_ip;
        let card_lan = card(&p)
            .flex_1()
            .child(txt("内网", 13.0, p.text).font_weight(FontWeight::SEMIBOLD))
            .child(ip_card_head(
                &p,
                lan_v4.clone(),
                lan_v4.clone(),
                0,
                copied_ip == Some(0),
                cx,
            ))
            .child(kv_row(&p, "IPv6", &r.lan_ipv6))
            .child(kv_row(&p, "接口", &r.lan_interface));

        let card_public = card(&p)
            .flex_1()
            .child(txt("公网", 13.0, p.text).font_weight(FontWeight::SEMIBOLD))
            .child(ip_card_head(
                &p,
                public_ip.clone(),
                r.public_ip.clone(),
                1,
                copied_ip == Some(1),
                cx,
            ))
            .child(kv_row(
                &p,
                "地址",
                &or_pending(&display_address(&r.public_addr, &r.public_flag)),
            ))
            .child(kv_row(&p, "运营商", &or_pending(&r.public_isp)));

        let card_foreign = card(&p)
            .flex_1()
            .child(txt("国外", 13.0, p.text).font_weight(FontWeight::SEMIBOLD))
            .child(ip_card_head(
                &p,
                foreign_ip.clone(),
                r.foreign_ip.clone(),
                2,
                copied_ip == Some(2),
                cx,
            ))
            .child(kv_row(
                &p,
                "地址",
                &or_pending(&display_address(&r.foreign_addr, &r.foreign_flag)),
            ))
            .child(kv_row(&p, "运营商", &or_pending(&r.foreign_isp)));

        let layer1 = div()
            .flex()
            .flex_row()
            .items_stretch()
            .gap(px(12.0))
            .w_full()
            .child(card_lan)
            .child(card_public)
            .child(card_foreign);

        // 下层：网络接口（仅 IPv4 / IPv6 / MAC，并解释接口含义）。
        let mut iface_card = card(&p)
            .w_full()
            .child(txt("网络接口", 13.0, p.text).font_weight(FontWeight::SEMIBOLD));
        if r.interfaces.is_empty() {
            iface_card = iface_card.child(txt("未检测到网络接口", 12.0, p.muted));
        } else {
            for (idx, iface) in r.interfaces.iter().enumerate() {
                if idx > 0 {
                    iface_card = iface_card.child(div().h(px(1.0)).w_full().bg(col(p.border)));
                }
                iface_card = iface_card.child(iface_block(&p, iface));
            }
        }

        // 「系统信息」跳转按钮：放在「复制信息」之前，通过宿主导航能力切换 Surface。
        let host_button = div()
            .id("ip-nav-host")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .px(px(14.0))
            .py(px(8.0))
            .rounded(px(10.0))
            .bg(col(p.card))
            .border_1()
            .border_color(col(p.border))
            .cursor_pointer()
            .hover(|s| s.opacity(0.9))
            .child(txt("系统信息", 12.0, p.text))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    // 写剪贴板用的是外层的 `cx`（`on_mouse_down` 之前就算好了）。
                    let _ = cx;
                    let navigate = this.navigate.clone();
                    // 目标 Surface 打开后自行在后台采集首帧，导航链路不再附带骨架参数。
                    let params = BTreeMap::new();
                    navigate(PLUGIN_ID, SURFACE_ID, params);
                }),
            );

        let to_host = if nav_visible(self.came_from.as_deref(), SURFACE_ID) {
            host_button
        } else {
            div().id("ip-nav-host-hidden")
        };

        // 底部「复制信息」按钮。
        let footer = div()
            .flex()
            .flex_row()
            .justify_end()
            .items_center()
            .gap(px(8.0))
            .w_full()
            .child(to_host)
            .child(
                div()
                    .id("ip-copy-btn")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(14.0))
                    .py(px(8.0))
                    .rounded(px(10.0))
                    .bg(col(p.accent))
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .child(txt(
                        if self.copied {
                            "已复制 ✓"
                        } else {
                            "复制信息"
                        },
                        12.0,
                        (255, 255, 255, 255),
                    ))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _ev, _window, cx| {
                            // 写剪贴板用的是外层的 `cx`（`on_mouse_down` 之前就算好了）。
                            let _ = cx;
                            let text = clipboard_text_ip(&this.report);
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            this.copied = true;
                            this.copied_ip = None;
                            cx.notify();
                        }),
                    ),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .w_full()
            .p(px(6.0))
            .rounded(px(13.0))
            .overflow_hidden()
            .bg(col(p.bg))
            .child(layer1)
            .child(iface_card)
            .child(footer)
    }
}

/// IP 信息原生视图工厂。
pub struct IpFactory;

impl NativeSurfaceFactory for IpFactory {
    fn create(&self, init: NativeSurfaceInit<'_>, cx: &mut App) -> NativeSurface {
        // 参数缺失属于异常路径，此时也不能在 UI 线程上做完整网络采集，
        // 用零预算快速快照占位，随后由下面的后台补齐逻辑填上真实数据。
        let report = init
            .params
            .get(crate::REPORT_TOKEN_PARAM)
            .map(String::as_str)
            .and_then(|token| crate::ip_report(Some(token)))
            .map(|report| (*report).clone())
            .unwrap_or_else(|| IpReport::collect_quick(Duration::ZERO));

        // 启动时按宿主完整主题快照决定初始配色；运行中由 `apply_theme_snapshot` 跟随切换。
        let palette = Palette::from_snapshot(init.theme_snapshot);
        let host = init.host.clone();
        let navigate: NavigateFn = Rc::new(move |plugin_id, surface_id, params| {
            let host = host.clone();
            let plugin_id = plugin_id.to_string();
            let surface_id = surface_id.to_string();
            // 协议只描述「跳到某个 Surface」；宿主按会话/clipboard 决定目标插件
            // 时并不需要 id，这里显式忽略，语义与旧回调的 `plugin_id` 参数一致。
            let _ = plugin_id;
            host.navigate(&surface_id, params);
        });
        let came_from = init.from_surface_id.map(str::to_string);

        // 首屏快照仍缺网络地理信息时，在后台跑一次完整采集，完成后原地刷新。
        let needs_backfill = report.pending;
        let entity = cx.new(|_cx| IpView::new(report, palette, navigate, came_from));
        if needs_backfill {
            let weak = entity.downgrade();
            cx.spawn(async move |cx: &mut AsyncApp| {
                // 采集是阻塞调用（curl / 本地命令），放到后台执行器上跑。
                let report = cx
                    .background_spawn(async move { crate::collect_full_ip() })
                    .await;
                // 视图可能已被关闭，更新失败直接忽略。
                let _ = weak.update(cx, |this, cx| {
                    this.apply_report(report);
                    cx.notify();
                });
            })
            .detach();
        }

        let weak = entity.downgrade();
        let mut surface = NativeSurface::new(entity.into());
        // 宿主主题变化时同步重绘（面板与独立窗口都会触发）。
        surface.apply_theme = Some(Box::new(move |cx, theme, _style| {
            let palette = Palette::from_snapshot(theme);
            let _ = weak.update(cx, |this, cx| {
                this.set_palette(palette);
                cx.notify();
            });
        }));
        surface
    }
}

/// 向宿主注册本插件的原生视图工厂及其元数据。
pub fn native_factories() -> Vec<(
    String,
    String,
    flick_domain::NativeSurfaceMeta,
    Arc<dyn NativeSurfaceFactory>,
)> {
    vec![
        (
            PLUGIN_ID.to_string(),
            SURFACE_ID.to_string(),
            flick_domain::NativeSurfaceMeta {
                title: "系统信息".into(),
                kind: flick_domain::SurfaceKind::Panel,
                placement: flick_domain::SurfacePlacement::BelowSearchBox,
                needs_search: false,
                search_placeholder: None,
                geometry: None,
                settings_surface: false,
                footer: false,
            },
            Arc::new(HostInfoFactory),
        ),
        (
            PLUGIN_ID.to_string(),
            IP_SURFACE_ID.to_string(),
            flick_domain::NativeSurfaceMeta {
                title: "IP 信息".into(),
                kind: flick_domain::SurfaceKind::Panel,
                placement: flick_domain::SurfacePlacement::BelowSearchBox,
                needs_search: false,
                search_placeholder: None,
                geometry: Some(flick_domain::SurfacePosition::sized(800.0, 590.0)),
                settings_surface: false,
                footer: false,
            },
            Arc::new(IpFactory),
        ),
    ]
}

#[cfg(test)]
mod nav_visibility_tests {
    use super::nav_visible;

    #[test]
    fn hides_button_when_navigated_from_target() {
        assert!(!nav_visible(
            Some("flick.plugin.host_info.ip"),
            "flick.plugin.host_info.ip"
        ));
    }

    #[test]
    fn palette_maps_snapshot_semantic_colors() {
        let snapshot = flick_domain::theme::ThemeSnapshot::builtin(flick_domain::ThemeMode::Dark);
        let palette = super::Palette::from_snapshot(&snapshot);
        assert_eq!(palette.bg, (28, 28, 31, 255));
        assert_eq!(palette.card, (46, 46, 50, 255));
        assert_eq!(palette.accent, (53, 132, 228, 255));
    }

    #[test]
    fn shows_button_for_top_level_or_other_origin() {
        assert!(nav_visible(None, "flick.plugin.host_info.ip"));
        assert!(nav_visible(
            Some("flick.plugin.host_info"),
            "flick.plugin.host_info.ip"
        ));
    }
}
