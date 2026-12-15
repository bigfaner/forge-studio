//! forge 根四级发现契约测试：假探针按级命中驱动。

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use forge_infra::forge_home::{FoundLevel, discover_forge_home};
use forge_infra::ports::EnvProbe;

struct FakeProbe {
    vars: BTreeMap<&'static str, String>,
    existing: Vec<PathBuf>,
    home: PathBuf,
}

impl FakeProbe {
    fn with_home(home: &Path) -> Self {
        FakeProbe {
            vars: BTreeMap::from([("USERPROFILE", home.to_string_lossy().into_owned())]),
            existing: Vec::new(),
            home: home.to_path_buf(),
        }
    }

    fn set_var(&mut self, name: &'static str, value: &str) {
        self.vars.insert(name, value.to_owned());
    }

    fn mark_db(&mut self, root: &Path) {
        self.existing
            .push(root.join("db").join("forge").join("forge.db"));
    }
}

impl EnvProbe for FakeProbe {
    fn env_var(&self, name: &str) -> Option<String> {
        self.vars.get(name).cloned()
    }

    fn path_exists(&self, path: &Path) -> bool {
        self.existing.iter().any(|p| p == path)
    }

    fn cwd(&self) -> PathBuf {
        self.home.clone()
    }
}

fn build_level1(probe: &mut FakeProbe, home: &Path) -> PathBuf {
    let root = home.join("candidate-level1");
    probe.set_var("FORGE_HOME", &root.to_string_lossy());
    root
}

fn build_level2(probe: &mut FakeProbe, home: &Path) -> PathBuf {
    let root = home.join("candidate-level2").join("forge");
    probe.set_var("DSH_HOME", &home.join("candidate-level2").to_string_lossy());
    root
}

fn build_level3(probe: &mut FakeProbe, home: &Path) -> PathBuf {
    let root = home
        .join("candidate-level3")
        .join("dsh-desktop")
        .join("harness")
        .join("forge");
    probe.set_var("APPDATA", &home.join("candidate-level3").to_string_lossy());
    root
}

#[test]
fn forge_home_env_hit_takes_first_level() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let root = build_level1(&mut probe, tmp.path());
    probe.mark_db(&root);
    let result = discover_forge_home(&probe).expect("forge 根发现应成功");
    assert_eq!(result.root, root);
    assert_eq!(result.level, FoundLevel::EnvForgeHome);
    assert!(!result.created);
    Ok(())
}

#[test]
fn level1_without_db_falls_to_level2() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let level1 = build_level1(&mut probe, tmp.path());
    let level2 = build_level2(&mut probe, tmp.path());
    probe.mark_db(&level2);
    let result = discover_forge_home(&probe).expect("forge 根发现应成功");
    assert_ne!(result.root, level1, "库文件不在的前一级不得命中");
    assert_eq!(result.root, level2);
    assert_eq!(result.level, FoundLevel::EnvDshHome);
    assert!(!result.created);
    Ok(())
}

#[test]
fn level2_without_db_falls_to_appdata_level() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let _level1 = build_level1(&mut probe, tmp.path());
    let _level2 = build_level2(&mut probe, tmp.path());
    let level3 = build_level3(&mut probe, tmp.path());
    probe.mark_db(&level3);
    let result = discover_forge_home(&probe).expect("forge 根发现应成功");
    assert_eq!(result.root, level3);
    assert_eq!(result.level, FoundLevel::AppData);
    assert!(!result.created);
    Ok(())
}

#[test]
fn no_level_hits_falls_to_user_default_and_creates() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let _level1 = build_level1(&mut probe, tmp.path());
    let _level2 = build_level2(&mut probe, tmp.path());
    let _level3 = build_level3(&mut probe, tmp.path());
    let expected = tmp.path().join(".dsh").join("forge");
    let result = discover_forge_home(&probe).expect("forge 根发现应成功");
    assert_eq!(result.root, expected);
    assert_eq!(result.level, FoundLevel::UserDefault);
    assert!(result.created, "兜底级应新建目录树");
    let db_dir = fs::metadata(expected.join("db").join("forge")).expect("库文件目录应已创建");
    assert!(db_dir.is_dir(), "db/forge 应为目录而非普通文件");
    Ok(())
}

#[test]
fn missing_env_vars_are_skipped() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let level3 = build_level3(&mut probe, tmp.path());
    probe.mark_db(&level3);
    let result = discover_forge_home(&probe).expect("forge 根发现应成功");
    assert_eq!(result.root, level3);
    assert_eq!(result.level, FoundLevel::AppData);
    Ok(())
}

#[test]
fn empty_env_var_is_treated_as_missing() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let level2 = build_level2(&mut probe, tmp.path());
    probe.set_var("FORGE_HOME", "   ");
    probe.mark_db(&level2);
    let result = discover_forge_home(&probe).expect("forge 根发现应成功");
    assert_eq!(result.root, level2);
    assert_eq!(result.level, FoundLevel::EnvDshHome);
    Ok(())
}

#[test]
fn create_dir_failure_returns_error_with_reason() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let _level1 = build_level1(&mut probe, tmp.path());
    let _level2 = build_level2(&mut probe, tmp.path());
    let _level3 = build_level3(&mut probe, tmp.path());
    fs::create_dir_all(tmp.path().join(".dsh").join("forge").join("db"))?;
    fs::write(
        tmp.path()
            .join(".dsh")
            .join("forge")
            .join("db")
            .join("forge"),
        "占用文件",
    )?;
    let error = discover_forge_home(&probe).expect_err("库目录建不出应带原因报错");
    assert_eq!(
        error.kind(),
        std::io::ErrorKind::AlreadyExists,
        "失败原因应为建目录撞上占位文件，而非折叠成布尔：{error}"
    );
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn macos_application_support_hits_appdata_level() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    probe.set_var("HOME", &tmp.path().to_string_lossy());
    let root = tmp
        .path()
        .join("Library")
        .join("Application Support")
        .join("dsh-desktop")
        .join("harness")
        .join("forge");
    probe.mark_db(&root);
    let result = discover_forge_home(&probe).expect("macOS Application Support 应命中 AppData 级");
    assert_eq!(result.root, root);
    assert_eq!(result.level, FoundLevel::AppData);
    assert!(!result.created);
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn linux_xdg_config_hits_appdata_level() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    probe.set_var("XDG_CONFIG_HOME", &tmp.path().join("xdg").to_string_lossy());
    let root = tmp
        .path()
        .join("xdg")
        .join("dsh-desktop")
        .join("harness")
        .join("forge");
    probe.mark_db(&root);
    let result = discover_forge_home(&probe).expect("Linux XDG_CONFIG_HOME 应命中 AppData 级");
    assert_eq!(result.root, root);
    assert_eq!(result.level, FoundLevel::AppData);
    assert!(!result.created);
    Ok(())
}
