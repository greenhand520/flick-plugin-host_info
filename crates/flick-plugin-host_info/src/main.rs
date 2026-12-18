//! 主机信息插件进程入口。
//!
//! 连接宿主、自我介绍、起协议线程、开 gpui 主循环——这些每个进程外插件都要
//! 做一遍的事全在 [`flick_plugin_runner::run`] 里。这里只交代「我是谁、我有什么
//! Surface、我提供哪些动作与能力」，其余交给运行时。
//!
//! 由宿主拉起时通过 `--socket` 拿到一条已 bind 好的 UNIX socket；直接用终端跑
//! 它（不给 `--socket`）是用法错误，运行时会报错并以非零码退出。

fn main() {
    flick_plugin_runner::run(
        flick_plugin_runner::Plugin::new(
            flick_plugin_host_info::PLUGIN_ID,
            flick_plugin_host_info::register_surface,
            flick_plugin_host_info::surface_actions,
        )
        // 能力提供方：宿主把 `com.flick.host_info.system_report` 的调用经
        // `PluginCall::RunCapability` 送进来，由插件进程里的处理器执行。
        .with_capabilities(flick_plugin_host_info::capability_specs)
        // 生命周期：停用时把两槽快照放掉。
        .with_lifecycle(flick_plugin_host_info::lifecycle()),
    );
}
