//! 跨域的基础设施：forge 根发现、目录键、项目键、通用状态机引擎、档位词表、测试缝。
//!
//! `paths` feature 启用三个路径相关模块，`machine` feature 启用引擎与词表，两组互不依赖；
//! `ports` 是两组共用的测试缝，无条件编译。

pub mod ports;

#[cfg(feature = "paths")]
pub mod forge_dirs;
#[cfg(feature = "paths")]
pub mod forge_home;
#[cfg(feature = "paths")]
pub mod project_key;
#[cfg(feature = "machine")]
pub mod status_machine;
#[cfg(feature = "machine")]
pub mod tiers;
