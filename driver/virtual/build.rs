/// 让 wdk-build 为 com-virtual 配置 KMDF 链接参数和生成绑定。
fn main() -> Result<(), wdk_build::ConfigError> {
    wdk_build::configure_wdk_binary_build()
}
