//! 纯逻辑测试入口：不依赖 GPUI / MSVC，只引入主包的无 UI 模块。
//!
//! 通过 `#[path]` 指向同一仓库里的原始源码，保证测的就是产品真正编译的那份代码，
//! 而不是复制出来的第二份——副本迟早会和源文件漂移。
//!
//! 运行方式（仓库根目录）：
//!
//! ```bash
//! cd testkit && cargo test
//! ```
//!
//! 或直接 `bash run-tests.sh`。

#[path = "../../src/model.rs"]
pub mod model;

/// 颜色与尺度常量。不依赖 gpui，所以数据层能引用同一个常量而不是抄副本；
/// 这里必须一起引入，否则 model.rs 里的 `crate::theme::...` 在本 crate 解析不到。
#[path = "../../src/theme.rs"]
pub mod theme;

#[path = "../../src/nl_time.rs"]
pub mod nl_time;

/// 人员档案：字段定义、脱敏、CSV 导出。无 gpui 依赖，
/// 策略②（敏感列永不进导出）的保证就在这里，必须能被独立断言。
#[path = "../../src/people.rs"]
pub mod people;

#[path = "../../src/gantt.rs"]
pub mod gantt;

#[path = "../../src/deps.rs"]
pub mod deps;

#[path = "../../src/hand.rs"]
pub mod hand;

#[path = "../../src/logic.rs"]
pub mod logic;

#[path = "../../src/views.rs"]
pub mod views;

#[path = "../../src/cli.rs"]
pub mod cli;

#[path = "../../src/files.rs"]
pub mod files;
