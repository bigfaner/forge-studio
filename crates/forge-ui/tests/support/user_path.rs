#![allow(dead_code, reason = "共用支撑模块，各测试目标按需取用")]

//! 测试侧用户 PATH 存储：内存原值 + 写入计数，可切换为写入失败；经全局
//! `UserPathStoreOverride` 注入，正式装配恒走注册表。

use std::io;
use std::sync::Mutex;

use forge_infra::ports::{UserPathError, UserPathStore};

#[derive(Debug, Default)]
pub(crate) struct MemoryUserPath {
    raw: Mutex<Option<String>>,
    writes: Mutex<usize>,
    fail_writes: bool,
}

impl MemoryUserPath {
    pub(crate) fn new(raw: Option<String>) -> Self {
        Self {
            raw: Mutex::new(raw),
            ..Self::default()
        }
    }

    pub(crate) fn failing() -> Self {
        Self {
            fail_writes: true,
            ..Self::default()
        }
    }

    pub(crate) fn raw(&self) -> Option<String> {
        self.raw.lock().expect("锁").clone()
    }

    pub(crate) fn writes(&self) -> usize {
        *self.writes.lock().expect("锁")
    }
}

impl UserPathStore for MemoryUserPath {
    fn read_raw(&self) -> Result<Option<String>, UserPathError> {
        Ok(self.raw())
    }

    fn write_raw(&self, raw: &str) -> Result<(), UserPathError> {
        *self.writes.lock().expect("锁") += 1;
        if self.fail_writes {
            return Err(UserPathError::Write(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "denied",
            )));
        }
        *self.raw.lock().expect("锁") = Some(raw.to_owned());
        Ok(())
    }
}
