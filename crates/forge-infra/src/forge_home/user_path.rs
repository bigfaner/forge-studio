//! 用户级 PATH 只动 Forge CLI 所在目录这一项：其余条目、顺序与 `%VAR%` 原样保留。

use std::path::Path;

use crate::ports::{UserPathError, UserPathStore};

#[cfg(windows)]
pub use registry::RegistryUserPath;

pub fn is_enabled(
    store: &(impl UserPathStore + ?Sized),
    cli_dir: &Path,
) -> Result<bool, UserPathError> {
    Ok(store.read_raw()?.is_some_and(|raw| contains(&raw, cli_dir)))
}

/// 追加 `cli_dir`；已含则不写，值不存在时只写这一项。
pub fn enable(store: &(impl UserPathStore + ?Sized), cli_dir: &Path) -> Result<(), UserPathError> {
    let Some(raw) = store.read_raw()? else {
        return store.write_raw(&cli_dir.display().to_string());
    };
    if contains(&raw, cli_dir) {
        return Ok(());
    }
    let dir = cli_dir.display().to_string();
    let next = if raw.is_empty() {
        dir
    } else {
        format!("{raw};{dir}")
    };
    store.write_raw(&next)
}

/// 移除所有指向 `cli_dir` 的条目；没有命中时不写。
pub fn disable(store: &(impl UserPathStore + ?Sized), cli_dir: &Path) -> Result<(), UserPathError> {
    let Some(raw) = store.read_raw()? else {
        return Ok(());
    };
    let dir = cli_dir.display().to_string();
    let mut removed = false;
    let remaining: Vec<&str> = raw
        .split(';')
        .filter(|entry| {
            let keep = !same_entry(entry, &dir);
            removed |= !keep;
            keep
        })
        .collect();
    if removed {
        store.write_raw(&remaining.join(";"))
    } else {
        Ok(())
    }
}

fn contains(raw: &str, cli_dir: &Path) -> bool {
    let dir = cli_dir.display().to_string();
    raw.split(';').any(|entry| same_entry(entry, &dir))
}

/// Windows 路径相等：忽略大小写、分隔符写法与首尾空白，末尾分隔符不计。
fn same_entry(entry: &str, dir: &str) -> bool {
    normalize(entry) == normalize(dir)
}

fn normalize(text: &str) -> String {
    let slashed = text.trim().replace('/', "\\");
    let trimmed = if slashed.len() > 3 && slashed.ends_with('\\') {
        slashed[..slashed.len() - 1].to_owned()
    } else {
        slashed
    };
    trimmed.to_lowercase()
}

#[cfg(windows)]
mod registry {
    use std::io;

    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, RegType};
    use winreg::{RegKey, RegValue};

    use crate::ports::{UserPathError, UserPathStore};

    /// `HKEY_CURRENT_USER` 下的一个字符串值；生产指向 `Environment\Path`。
    #[derive(Debug)]
    pub struct RegistryUserPath {
        subkey: String,
        value: String,
    }

    impl RegistryUserPath {
        #[must_use]
        pub fn user_environment() -> Self {
            Self::at("Environment", "Path")
        }

        #[must_use]
        pub fn at(subkey: &str, value: &str) -> Self {
            Self {
                subkey: subkey.to_owned(),
                value: value.to_owned(),
            }
        }
    }

    impl UserPathStore for RegistryUserPath {
        fn read_raw(&self) -> Result<Option<String>, UserPathError> {
            let key = match RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey_with_flags(&self.subkey, KEY_READ)
            {
                Ok(key) => key,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(UserPathError::Open(e)),
            };
            match key.get_raw_value(&self.value) {
                Ok(raw) => Ok(Some(decode(&raw.bytes))),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(UserPathError::Read(e)),
            }
        }

        fn write_raw(&self, raw: &str) -> Result<(), UserPathError> {
            let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
                .create_subkey_with_flags(&self.subkey, KEY_READ | KEY_WRITE)
                .map_err(UserPathError::Open)?;
            let vtype = match key.get_raw_value(&self.value) {
                Ok(raw) => raw.vtype,
                Err(e) if e.kind() == io::ErrorKind::NotFound => RegType::REG_EXPAND_SZ,
                Err(e) => return Err(UserPathError::Read(e)),
            };
            key.set_raw_value(
                &self.value,
                &RegValue {
                    bytes: encode(raw).into(),
                    vtype,
                },
            )
            .map_err(UserPathError::Write)
        }
    }

    fn decode(bytes: &[u8]) -> String {
        let (units, _) = bytes.as_chunks::<2>();
        let units: Vec<u16> = units.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        String::from_utf16_lossy(&units)
            .trim_end_matches('\0')
            .to_owned()
    }

    fn encode(raw: &str) -> Vec<u8> {
        raw.encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[derive(Debug, Default)]
    struct MemoryStore {
        raw: Mutex<Option<String>>,
        writes: Mutex<usize>,
    }

    impl UserPathStore for MemoryStore {
        fn read_raw(&self) -> Result<Option<String>, UserPathError> {
            Ok(self.raw.lock().expect("锁").clone())
        }

        fn write_raw(&self, raw: &str) -> Result<(), UserPathError> {
            *self.writes.lock().expect("锁") += 1;
            *self.raw.lock().expect("锁") = Some(raw.to_owned());
            Ok(())
        }
    }

    fn memory(raw: Option<&str>) -> MemoryStore {
        MemoryStore {
            raw: Mutex::new(raw.map(str::to_owned)),
            writes: Mutex::new(0),
        }
    }

    fn raw(store: &MemoryStore) -> Option<String> {
        store.raw.lock().expect("锁").clone()
    }

    fn writes(store: &MemoryStore) -> usize {
        *store.writes.lock().expect("锁")
    }

    const DIR: &str = r"E:\forge\bin";

    #[test]
    fn enable_appends_after_existing_entries() {
        let store = memory(Some(r"C:\Windows;D:\tools"));
        enable(&store, Path::new(DIR)).expect("写入");
        assert_eq!(
            raw(&store).as_deref(),
            Some(r"C:\Windows;D:\tools;E:\forge\bin")
        );
    }

    #[test]
    fn enable_is_idempotent_ignoring_case_and_separators() {
        let store = memory(Some(r"C:\Tools\Forge\bin;D:\"));
        enable(&store, Path::new("c:/tools/forge/bin/")).expect("写入");
        assert_eq!(raw(&store).as_deref(), Some(r"C:\Tools\Forge\bin;D:\"));
        assert_eq!(writes(&store), 0, "已含则不写");
        assert!(is_enabled(&store, Path::new("C:/TOOLS/FORGE/BIN")).expect("读取"));
    }

    #[test]
    fn enable_on_missing_or_empty_value_writes_only_cli_dir() {
        let missing = memory(None);
        enable(&missing, Path::new(DIR)).expect("写入");
        assert_eq!(raw(&missing).as_deref(), Some(DIR));
        let empty = memory(Some(""));
        enable(&empty, Path::new(DIR)).expect("写入");
        assert_eq!(raw(&empty).as_deref(), Some(DIR), "空值不加前导分隔符");
    }

    #[test]
    fn disable_removes_only_matching_entries() {
        let store = memory(Some(&format!(r"A;{DIR};B")));
        disable(&store, Path::new("e:/forge/bin")).expect("写入");
        assert_eq!(raw(&store).as_deref(), Some("A;B"));
        assert!(!is_enabled(&store, Path::new(DIR)).expect("读取"));
    }

    #[test]
    fn disable_without_match_does_not_write() {
        let store = memory(Some(r"A;B"));
        disable(&store, Path::new(DIR)).expect("写入");
        assert_eq!(raw(&store).as_deref(), Some(r"A;B"));
        assert_eq!(writes(&store), 0, "未命中不写");
        let missing = memory(None);
        disable(&missing, Path::new(DIR)).expect("写入");
        assert_eq!(writes(&missing), 0, "值不存在不写");
    }

    #[test]
    fn disable_leaves_empty_value_when_only_entry_removed() {
        let store = memory(Some(DIR));
        disable(&store, Path::new(DIR)).expect("写入");
        assert_eq!(raw(&store).as_deref(), Some(""));
    }
}
