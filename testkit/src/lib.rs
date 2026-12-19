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

#[path = "../../src/nl_time.rs"]
pub mod nl_time;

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
