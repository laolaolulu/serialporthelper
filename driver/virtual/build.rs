//! 模块职责：实现当前 Rust 模块的构建入口或示例流程。

/// 让 wdk-build 为 com-virtual 配置 KMDF 链接参数和生成绑定。
// 函数 main：执行该工具或示例程序的入口流程。
fn main() -> Result<(), wdk_build::ConfigError> {
    wdk_build::configure_wdk_binary_build()
}
