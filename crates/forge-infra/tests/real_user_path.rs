//! 真机取证：注册表存储在 `HKCU\Software\forge-studio-tests\<临时子键>` 上往返，
//! 验证值类型与 `%VAR%` 原样保留；不碰真实 `Environment\Path`。
//! `cargo test -p forge-infra --test real_user_path -- --ignored`

#![cfg(windows)]
#![expect(clippy::expect_used, reason = "取证断言失败即红，不静默降级")]

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use forge_infra::forge_home::user_path::{RegistryUserPath, disable, enable, is_enabled};
use forge_infra::ports::UserPathStore;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, RegType};
use winreg::{RegKey, RegValue};

const PARENT: &str = r"Software\forge-studio-tests";
const DIR: &str = r"E:\forge\bin";

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct ScratchKey {
    path: String,
}

impl ScratchKey {
    fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = format!(
            r"{PARENT}\{nanos}-{}",
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        );
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(&path)
            .expect("建临时子键");
        drop(key);
        Self { path }
    }

    fn seed(&self, raw: &str, vtype: RegType) {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey_with_flags(&self.path, KEY_WRITE)
            .expect("打开临时子键");
        key.set_raw_value(
            "Path",
            &RegValue {
                bytes: encode(raw).into(),
                vtype,
            },
        )
        .expect("预置 Path 值");
    }

    fn raw(&self) -> RegValue<'static> {
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(&self.path, KEY_READ)
            .expect("打开临时子键");
        key.get_raw_value("Path").expect("读 Path 值")
    }
}

impl Drop for ScratchKey {
    fn drop(&mut self) {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(&self.path);
        let _ = hkcu.delete_subkey(PARENT);
    }
}

fn encode(raw: &str) -> Vec<u8> {
    raw.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn decode(bytes: &[u8]) -> String {
    let (units, _) = bytes.as_chunks::<2>();
    let units: Vec<u16> = units.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    String::from_utf16_lossy(&units)
        .trim_end_matches('\0')
        .to_owned()
}

#[test]
#[ignore = "真机取证（写真实注册表的临时子键），仅人手工点名运行"]
fn round_trip_preserves_other_entries_and_expand_sz() {
    let scratch = ScratchKey::new();
    scratch.seed(r"%USERPROFILE%\bin;C:\Windows", RegType::REG_EXPAND_SZ);
    let store = RegistryUserPath::at(&scratch.path, "Path");

    enable(&store, std::path::Path::new(DIR)).expect("开启");
    let after_enable = scratch.raw();
    assert_eq!(
        decode(&after_enable.bytes),
        r"%USERPROFILE%\bin;C:\Windows;E:\forge\bin",
        "其余条目与 %VAR% 原样保留，只追加 CLI 目录"
    );
    assert_eq!(after_enable.vtype, RegType::REG_EXPAND_SZ, "保留原值类型");
    assert!(
        is_enabled(&store, std::path::Path::new("e:/forge/bin/")).expect("读取"),
        "大小写与分隔符不敏感"
    );
    enable(&store, std::path::Path::new(DIR)).expect("再次开启");
    assert_eq!(
        decode(&scratch.raw().bytes),
        decode(&after_enable.bytes),
        "重复开启不重复追加"
    );

    disable(&store, std::path::Path::new(DIR)).expect("关闭");
    let after_disable = scratch.raw();
    assert_eq!(
        decode(&after_disable.bytes),
        r"%USERPROFILE%\bin;C:\Windows",
        "只移除 CLI 目录"
    );
    assert_eq!(
        after_disable.vtype,
        RegType::REG_EXPAND_SZ,
        "关闭也保留原值类型"
    );
    assert!(!is_enabled(&store, std::path::Path::new(DIR)).expect("读取"));
}

#[test]
#[ignore = "真机取证（写真实注册表的临时子键），仅人手工点名运行"]
fn enable_on_missing_value_writes_expand_sz_and_disable_leaves_empty() {
    let scratch = ScratchKey::new();
    let store = RegistryUserPath::at(&scratch.path, "Path");
    assert_eq!(store.read_raw().expect("读取"), None, "值不存在视作空 PATH");

    enable(&store, std::path::Path::new(DIR)).expect("开启");
    let after_enable = scratch.raw();
    assert_eq!(decode(&after_enable.bytes), DIR, "只写 CLI 目录");
    assert_eq!(
        after_enable.vtype,
        RegType::REG_EXPAND_SZ,
        "新建值用 REG_EXPAND_SZ"
    );

    disable(&store, std::path::Path::new(DIR)).expect("关闭");
    assert_eq!(decode(&scratch.raw().bytes), "", "唯一条目移除后留空串");
}

#[test]
#[ignore = "真机取证（写真实注册表的临时子键），仅人手工点名运行"]
fn enable_preserves_reg_sz_type() {
    let scratch = ScratchKey::new();
    scratch.seed(r"C:\Windows", RegType::REG_SZ);
    let store = RegistryUserPath::at(&scratch.path, "Path");

    enable(&store, std::path::Path::new(DIR)).expect("开启");
    let after_enable = scratch.raw();
    assert_eq!(decode(&after_enable.bytes), r"C:\Windows;E:\forge\bin");
    assert_eq!(after_enable.vtype, RegType::REG_SZ, "REG_SZ 原样保留");
}
