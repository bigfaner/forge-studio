//! forge 根四级发现、Forge CLI 五级定位与落位、studio-settings 读写与 ~/.zshrc PATH 开关的契约测试。

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;

use forge_infra::forge_home::settings::{self, FILE_NAME, StudioSettings};
use forge_infra::forge_home::zshrc::{self, MARKER, ZshrcError};
use forge_infra::forge_home::{
    ForgeCliLevel, ForgeDbCandidate, FoundLevel, PlaceErrorCode, PlacementState,
    ast_grep_bundled_source, ast_grep_path, clear_global_pointer, detect_forge_db_candidates,
    discover_forge_home, forge_cli_path, forge_cli_sibling, forge_db_path, global_pointer_path,
    locate_forge_cli, pathext_candidates, place_ast_grep, place_forge_cli, preview_forge_home_root,
    read_global_pointer, user_default_root, validate_explicit, write_global_pointer,
};
use forge_infra::ports::EnvProbe;
use serde_json::json;

struct FakeProbe {
    vars: BTreeMap<&'static str, String>,
    existing: Vec<PathBuf>,
    without_exec_bit: Vec<PathBuf>,
    home: PathBuf,
    login_shell_path: Option<String>,
    probed: Mutex<Vec<PathBuf>>,
}

impl FakeProbe {
    fn with_home(home: &Path) -> Self {
        FakeProbe {
            vars: BTreeMap::from([("USERPROFILE", home.to_string_lossy().into_owned())]),
            existing: Vec::new(),
            without_exec_bit: Vec::new(),
            home: home.to_path_buf(),
            login_shell_path: None,
            probed: Mutex::new(Vec::new()),
        }
    }

    fn set_login_shell_path(&mut self, value: &str) {
        self.login_shell_path = Some(value.to_owned());
    }

    fn set_var(&mut self, name: &'static str, value: &str) {
        self.vars.insert(name, value.to_owned());
    }

    fn mark_db(&mut self, root: &Path) {
        self.existing
            .push(root.join("db").join("forge").join("forge.db"));
    }

    fn clear_var(&mut self, name: &'static str) {
        self.vars.remove(name);
    }

    fn mark_existing(&mut self, path: &Path) {
        self.existing.push(path.to_path_buf());
    }

    fn forget(&mut self, path: &Path) {
        self.existing.retain(|existing| existing != path);
    }

    fn strip_exec_bit(&mut self, path: &Path) {
        self.without_exec_bit.push(path.to_path_buf());
    }

    fn probed_paths(&self) -> Vec<PathBuf> {
        match self.probed.lock() {
            Ok(log) => log.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }
}

impl EnvProbe for FakeProbe {
    fn env_var(&self, name: &str) -> Option<String> {
        self.vars.get(name).cloned()
    }

    fn path_exists(&self, path: &Path) -> bool {
        if let Ok(mut log) = self.probed.lock() {
            log.push(path.to_path_buf());
        }
        self.existing.iter().any(|p| p == path)
    }

    fn path_is_executable(&self, path: &Path) -> bool {
        self.path_exists(path) && !self.without_exec_bit.iter().any(|p| p == path)
    }

    fn login_shell_path(&self) -> Option<String> {
        self.login_shell_path.clone()
    }

    fn cwd(&self) -> PathBuf {
        self.home.clone()
    }
}

fn build_env_forge_home(probe: &mut FakeProbe, home: &Path) -> PathBuf {
    let root = home.join("candidate-env");
    probe.set_var("FORGE_HOME", &root.to_string_lossy());
    root
}

fn build_pointer_root(probe: &FakeProbe, home: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let root = home.join("candidate-pointer");
    write_global_pointer(probe, &root)?;
    Ok(root)
}

fn build_appdata_root(probe: &mut FakeProbe, home: &Path) -> PathBuf {
    let root = home
        .join("candidate-appdata")
        .join("dsh-desktop")
        .join("harness")
        .join("forge");
    probe.set_var("APPDATA", &home.join("candidate-appdata").to_string_lossy());
    root
}

#[test]
fn forge_home_env_hit_takes_first_level() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let env_root = build_env_forge_home(&mut probe, tmp.path());
    let pointer_root = build_pointer_root(&probe, tmp.path())?;
    let user_default = user_default_root(&probe);
    let appdata_root = build_appdata_root(&mut probe, tmp.path());
    probe.mark_db(&env_root);
    probe.mark_db(&pointer_root);
    probe.mark_db(&user_default);
    probe.mark_db(&appdata_root);
    let result = discover_forge_home(&probe).expect("forge 根发现应成功");
    assert_eq!(result.root, env_root);
    assert_eq!(result.level, FoundLevel::EnvForgeHome);
    assert!(!result.created);
    Ok(())
}

#[test]
fn env_without_db_creates_under_env_root_without_fallback() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let env_root = build_env_forge_home(&mut probe, tmp.path());
    let pointer_root = build_pointer_root(&probe, tmp.path())?;
    let user_default = user_default_root(&probe);
    probe.mark_db(&pointer_root);
    probe.mark_db(&user_default);
    let result = discover_forge_home(&probe).expect("forge 根发现应成功");
    assert_eq!(result.root, env_root);
    assert_eq!(result.level, FoundLevel::EnvForgeHome);
    assert!(result.created);
    assert!(
        fs::metadata(env_root.join("db").join("forge"))?.is_dir(),
        "显式 FORGE_HOME 尚无库时应直接在其下创建 db/forge"
    );
    Ok(())
}

#[test]
fn global_pointer_without_db_creates_under_pointer_without_fallback() -> Result<(), Box<dyn Error>>
{
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let pointer_root = build_pointer_root(&probe, tmp.path())?;
    let user_default = user_default_root(&probe);
    let appdata_root = build_appdata_root(&mut probe, tmp.path());
    probe.mark_db(&user_default);
    probe.mark_db(&appdata_root);
    let result = discover_forge_home(&probe).expect("forge 根发现应成功");
    assert_eq!(result.root, pointer_root);
    assert_eq!(result.level, FoundLevel::GlobalPointer);
    assert!(result.created);
    assert!(
        fs::metadata(pointer_root.join("db").join("forge"))?.is_dir(),
        "显式全局根指针指向新目录时应直接在其下创建 db/forge，不得回落旧库"
    );
    Ok(())
}

#[test]
fn global_pointer_with_db_hits_without_recreating() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let pointer_root = build_pointer_root(&probe, tmp.path())?;
    let user_default = user_default_root(&probe);
    probe.mark_db(&pointer_root);
    probe.mark_db(&user_default);
    let result = discover_forge_home(&probe).expect("forge 根发现应成功");
    assert_eq!(result.root, pointer_root);
    assert_eq!(result.level, FoundLevel::GlobalPointer);
    assert!(!result.created);
    Ok(())
}

#[test]
fn user_default_beats_appdata_when_both_exist() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let user_default = user_default_root(&probe);
    let appdata_root = build_appdata_root(&mut probe, tmp.path());
    probe.mark_db(&user_default);
    probe.mark_db(&appdata_root);
    let result = discover_forge_home(&probe).expect("forge 根发现应成功");
    assert_eq!(result.root, user_default);
    assert_eq!(result.level, FoundLevel::UserDefault);
    assert!(!result.created);
    Ok(())
}

#[test]
fn user_default_without_db_falls_to_appdata_level() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let appdata_root = build_appdata_root(&mut probe, tmp.path());
    probe.mark_db(&appdata_root);
    let result = discover_forge_home(&probe).expect("forge 根发现应成功");
    assert_eq!(result.root, appdata_root);
    assert_eq!(result.level, FoundLevel::AppData);
    assert!(!result.created);
    Ok(())
}

#[test]
fn no_level_hits_falls_to_user_default_and_creates() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let _appdata_root = build_appdata_root(&mut probe, tmp.path());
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
    let appdata_root = build_appdata_root(&mut probe, tmp.path());
    probe.mark_db(&appdata_root);
    let result = discover_forge_home(&probe).expect("forge 根发现应成功");
    assert_eq!(result.root, appdata_root);
    assert_eq!(result.level, FoundLevel::AppData);
    Ok(())
}

#[test]
fn empty_env_var_is_treated_as_missing() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let pointer_root = build_pointer_root(&probe, tmp.path())?;
    probe.set_var("FORGE_HOME", "   ");
    probe.mark_db(&pointer_root);
    let result = discover_forge_home(&probe).expect("forge 根发现应成功");
    assert_eq!(result.root, pointer_root);
    assert_eq!(result.level, FoundLevel::GlobalPointer);
    Ok(())
}

#[test]
fn create_dir_failure_returns_error_with_reason() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let _appdata_root = build_appdata_root(&mut probe, tmp.path());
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
        io::ErrorKind::AlreadyExists,
        "失败原因应为建目录撞上占位文件，而非折叠成布尔：{error}"
    );
    Ok(())
}

#[test]
fn global_pointer_read_write_clear_roundtrip() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let probe = FakeProbe::with_home(tmp.path());
    let pointer = global_pointer_path(&probe);
    assert_eq!(pointer, tmp.path().join(".dsh").join("forge-home"));
    assert_eq!(read_global_pointer(&probe)?, None);

    let first = tmp.path().join("first-root");
    write_global_pointer(&probe, &first)?;
    assert_eq!(read_global_pointer(&probe)?, Some(first));
    assert_eq!(
        dir_entries(&tmp.path().join(".dsh"))?,
        vec!["forge-home".to_owned()],
        "原子写入后不得残留临时文件"
    );

    let second = tmp.path().join("second-root");
    write_global_pointer(&probe, &second)?;
    assert_eq!(read_global_pointer(&probe)?, Some(second));

    let err = write_global_pointer(&probe, Path::new("relative/root"))
        .expect_err("相对路径不得写入全局根指针");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

    fs::write(&pointer, "   \n")?;
    assert_eq!(read_global_pointer(&probe)?, None);

    fs::write(&pointer, "relative/root\n")?;
    assert_eq!(read_global_pointer(&probe)?, None);

    clear_global_pointer(&probe)?;
    assert!(!pointer.exists());
    clear_global_pointer(&probe)?;
    Ok(())
}

#[test]
fn detect_forge_db_candidates_lists_all_existing_in_priority_order() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let env_root = build_env_forge_home(&mut probe, tmp.path());
    let pointer_root = build_pointer_root(&probe, tmp.path())?;
    let user_default = user_default_root(&probe);
    let appdata_root = build_appdata_root(&mut probe, tmp.path());
    probe.mark_db(&env_root);
    probe.mark_db(&pointer_root);
    probe.mark_db(&user_default);
    probe.mark_db(&appdata_root);

    let candidates = detect_forge_db_candidates(&probe);
    assert_eq!(
        candidates,
        vec![
            ForgeDbCandidate {
                db_path: forge_db_path(&env_root),
                root: env_root,
                level: FoundLevel::EnvForgeHome,
            },
            ForgeDbCandidate {
                db_path: forge_db_path(&pointer_root),
                root: pointer_root,
                level: FoundLevel::GlobalPointer,
            },
            ForgeDbCandidate {
                db_path: forge_db_path(&user_default),
                root: user_default,
                level: FoundLevel::UserDefault,
            },
            ForgeDbCandidate {
                db_path: forge_db_path(&appdata_root),
                root: appdata_root,
                level: FoundLevel::AppData,
            },
        ]
    );
    Ok(())
}

#[test]
fn detect_forge_db_candidates_deduplicates_same_db_path() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let user_default = user_default_root(&probe);
    let appdata_root = build_appdata_root(&mut probe, tmp.path());
    write_global_pointer(&probe, &user_default)?;
    probe.mark_db(&user_default);

    let single = detect_forge_db_candidates(&probe);
    assert_eq!(
        single,
        vec![ForgeDbCandidate {
            db_path: forge_db_path(&user_default),
            root: user_default.clone(),
            level: FoundLevel::GlobalPointer,
        }]
    );

    write_global_pointer(&probe, &appdata_root)?;
    probe.mark_db(&appdata_root);
    let both = detect_forge_db_candidates(&probe);
    assert_eq!(
        both,
        vec![
            ForgeDbCandidate {
                db_path: forge_db_path(&appdata_root),
                root: appdata_root,
                level: FoundLevel::GlobalPointer,
            },
            ForgeDbCandidate {
                db_path: forge_db_path(&user_default),
                root: user_default,
                level: FoundLevel::UserDefault,
            },
        ]
    );
    Ok(())
}

#[test]
fn detect_forge_db_candidates_empty_when_no_db_exists() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let _env_root = build_env_forge_home(&mut probe, tmp.path());
    let _pointer_root = build_pointer_root(&probe, tmp.path())?;
    let _appdata_root = build_appdata_root(&mut probe, tmp.path());
    assert_eq!(detect_forge_db_candidates(&probe), Vec::new());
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

fn forge_file_name() -> String {
    format!("forge{}", std::env::consts::EXE_SUFFIX)
}

struct CliCandidates {
    explicit: PathBuf,
    env: PathBuf,
    forge_home: PathBuf,
    root_bin: PathBuf,
    studio_dir: PathBuf,
    studio_sibling: PathBuf,
    path_dir: PathBuf,
    path_hit: PathBuf,
}

fn place_forge_in(probe: &mut FakeProbe, dir: &Path) -> Result<PathBuf, Box<dyn Error>> {
    fs::create_dir_all(dir)?;
    let file = forge_cli_sibling(dir);
    fs::write(&file, b"forge")?;
    probe.mark_existing(&file);
    Ok(file)
}

fn all_levels(probe: &mut FakeProbe, home: &Path) -> Result<CliCandidates, Box<dyn Error>> {
    let forge_home = home.join("forge-root");
    let studio_dir = home.join("studio");
    let path_dir = home.join("path-bin");
    let candidates = CliCandidates {
        explicit: place_forge_in(probe, &home.join("explicit"))?,
        env: place_forge_in(probe, &home.join("env"))?,
        root_bin: place_forge_in(probe, &forge_home.join("bin"))?,
        forge_home,
        studio_sibling: place_forge_in(probe, &studio_dir)?,
        studio_dir,
        path_hit: place_forge_in(probe, &path_dir)?,
        path_dir,
    };
    probe.set_var("FORGE_CLI_PATH", &candidates.env.to_string_lossy());
    probe.set_var("PATH", &candidates.path_dir.to_string_lossy());
    Ok(candidates)
}

fn assert_never_probed(probe: &FakeProbe, skipped: &[&Path]) {
    let probed = probe.probed_paths();
    for path in skipped {
        assert!(
            !probed.iter().any(|probed| probed.as_path() == *path),
            "前一级已命中后不得再探测 {}",
            path.display()
        );
    }
}

#[test]
fn explicit_hits_first_and_stops_probing_lower_levels() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let c = all_levels(&mut probe, tmp.path())?;
    let found = locate_forge_cli(
        Some(&c.explicit),
        &c.forge_home,
        &probe,
        Some(&c.studio_dir),
    )
    .expect("explicit 候选存在时应命中");
    assert_eq!(found.path, c.explicit);
    assert_eq!(found.level, ForgeCliLevel::Explicit);
    assert_never_probed(
        &probe,
        &[&c.env, &c.root_bin, &c.studio_sibling, &c.path_hit],
    );
    Ok(())
}

#[test]
fn env_forge_cli_path_hits_when_no_explicit() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let c = all_levels(&mut probe, tmp.path())?;
    let found = locate_forge_cli(None, &c.forge_home, &probe, Some(&c.studio_dir))
        .expect("FORGE_CLI_PATH 候选存在时应命中");
    assert_eq!(found.path, c.env);
    assert_eq!(found.level, ForgeCliLevel::EnvForgeCliPath);
    assert_never_probed(
        &probe,
        &[&c.explicit, &c.root_bin, &c.studio_sibling, &c.path_hit],
    );
    Ok(())
}

#[test]
fn forge_root_bin_hits_when_no_user_candidates() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let c = all_levels(&mut probe, tmp.path())?;
    probe.clear_var("FORGE_CLI_PATH");
    let found = locate_forge_cli(None, &c.forge_home, &probe, Some(&c.studio_dir))
        .expect("forge 根 bin 候选存在时应命中");
    assert_eq!(found.path, forge_cli_path(&c.forge_home));
    assert_eq!(found.level, ForgeCliLevel::ForgeRootBin);
    assert_never_probed(&probe, &[&c.studio_sibling, &c.path_hit]);
    Ok(())
}

#[test]
fn studio_dir_hits_when_higher_levels_absent() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let c = all_levels(&mut probe, tmp.path())?;
    probe.clear_var("FORGE_CLI_PATH");
    probe.clear_var("PATH");
    fs::remove_file(&c.root_bin)?;
    probe.forget(&c.root_bin);
    let found = locate_forge_cli(None, &c.forge_home, &probe, Some(&c.studio_dir))
        .expect("Studio 同目录候选在更高层级皆空时应命中");
    assert_eq!(found.path, forge_cli_sibling(&c.studio_dir));
    assert_eq!(found.level, ForgeCliLevel::StudioDir);
    Ok(())
}

#[test]
fn process_path_hits_before_studio_dir() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let c = all_levels(&mut probe, tmp.path())?;
    probe.clear_var("FORGE_CLI_PATH");
    fs::remove_file(&c.root_bin)?;
    probe.forget(&c.root_bin);
    let found = locate_forge_cli(None, &c.forge_home, &probe, Some(&c.studio_dir))
        .expect("PATH 上有 forge 时应先于 Studio 同目录命中");
    assert_eq!(found.path, forge_cli_sibling(&c.path_dir));
    assert_eq!(found.level, ForgeCliLevel::ProcessPath);
    assert_never_probed(&probe, &[&c.studio_sibling]);
    Ok(())
}

#[test]
fn no_candidate_returns_none() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let probe = FakeProbe::with_home(tmp.path());
    let forge_home = tmp.path().join("forge-root");
    let studio_dir = tmp.path().join("studio");
    let found = locate_forge_cli(None, &forge_home, &probe, Some(&studio_dir));
    assert!(found.is_none(), "各级皆未命中时应返回 None");
    let mut expected = vec![forge_cli_path(&forge_home)];
    if cfg!(windows) {
        expected.push(
            tmp.path()
                .join(".cargo")
                .join("bin")
                .join(forge_file_name()),
        );
    }
    expected.push(forge_cli_sibling(&studio_dir));
    assert_eq!(
        probe.probed_paths(),
        expected,
        "未命中时应已探过 forge 根 bin、cargo bin 与 Studio 同目录"
    );
    Ok(())
}

#[test]
fn relative_explicit_returns_none_without_fallback() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let c = all_levels(&mut probe, tmp.path())?;
    let found = locate_forge_cli(
        Some(Path::new("forge")),
        &c.forge_home,
        &probe,
        Some(&c.studio_dir),
    );
    assert!(found.is_none(), "非绝对 explicit 应判无效并返回 None");
    assert!(
        probe.probed_paths().is_empty(),
        "explicit 无效时不落级，不得探测任何候选"
    );
    Ok(())
}

#[test]
fn missing_explicit_returns_none_without_fallback() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let c = all_levels(&mut probe, tmp.path())?;
    let missing = tmp.path().join("nowhere").join(forge_file_name());
    let found = locate_forge_cli(Some(&missing), &c.forge_home, &probe, Some(&c.studio_dir));
    assert!(found.is_none(), "不存在的 explicit 应判无效并返回 None");
    assert_never_probed(
        &probe,
        &[&c.env, &c.root_bin, &c.studio_sibling, &c.path_hit],
    );
    Ok(())
}

#[test]
fn non_executable_explicit_returns_none_without_fallback() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let c = all_levels(&mut probe, tmp.path())?;
    probe.strip_exec_bit(&c.explicit);
    let found = locate_forge_cli(
        Some(&c.explicit),
        &c.forge_home,
        &probe,
        Some(&c.studio_dir),
    );
    assert!(
        found.is_none(),
        "存在但不可执行的 explicit 应判无效并返回 None"
    );
    assert_never_probed(
        &probe,
        &[&c.env, &c.root_bin, &c.studio_sibling, &c.path_hit],
    );
    Ok(())
}

#[test]
fn candidate_without_exec_bit_does_not_hit() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let c = all_levels(&mut probe, tmp.path())?;
    probe.clear_var("FORGE_CLI_PATH");
    probe.strip_exec_bit(&c.root_bin);
    probe.strip_exec_bit(&c.studio_sibling);
    let found = locate_forge_cli(None, &c.forge_home, &probe, Some(&c.studio_dir))
        .expect("根 bin 与 Studio 同目录去执行位后应落到 PATH 级");
    assert_eq!(found.path, c.path_hit);
    assert_eq!(found.level, ForgeCliLevel::ProcessPath);
    probe.strip_exec_bit(&c.path_hit);
    let found = locate_forge_cli(None, &c.forge_home, &probe, Some(&c.studio_dir));
    assert!(found.is_none(), "第 3、4、5 级皆无可执行位时应返回 None");
    Ok(())
}

#[test]
fn validate_explicit_mirrors_candidate_rule() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let c = all_levels(&mut probe, tmp.path())?;
    assert!(validate_explicit(None, &probe), "留空即自动探测，应判有效");
    assert!(
        !validate_explicit(Some(Path::new("forge")), &probe),
        "相对路径应判无效"
    );
    assert!(
        !validate_explicit(
            Some(&tmp.path().join("nowhere").join(forge_file_name())),
            &probe
        ),
        "不存在的绝对路径应判无效"
    );
    assert!(
        validate_explicit(Some(&c.explicit), &probe),
        "存在的绝对路径应判有效"
    );
    probe.strip_exec_bit(&c.explicit);
    assert!(
        !validate_explicit(Some(&c.explicit), &probe),
        "存在但不可执行的绝对路径应判无效"
    );
    Ok(())
}

#[test]
fn invalid_env_forge_cli_path_returns_none_without_fallback() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let c = all_levels(&mut probe, tmp.path())?;
    probe.set_var("FORGE_CLI_PATH", "forge");
    assert!(
        locate_forge_cli(None, &c.forge_home, &probe, Some(&c.studio_dir)).is_none(),
        "相对 FORGE_CLI_PATH 应判无效并返回 None"
    );
    let missing = tmp.path().join("nowhere").join(forge_file_name());
    probe.set_var("FORGE_CLI_PATH", &missing.to_string_lossy());
    assert!(
        locate_forge_cli(None, &c.forge_home, &probe, Some(&c.studio_dir)).is_none(),
        "不存在的 FORGE_CLI_PATH 应判无效并返回 None"
    );
    probe.set_var("FORGE_CLI_PATH", &c.env.to_string_lossy());
    probe.strip_exec_bit(&c.env);
    assert!(
        locate_forge_cli(None, &c.forge_home, &probe, Some(&c.studio_dir)).is_none(),
        "存在但不可执行的 FORGE_CLI_PATH 应判无效并返回 None"
    );
    assert_never_probed(&probe, &[&c.root_bin, &c.studio_sibling, &c.path_hit]);
    Ok(())
}

#[test]
fn empty_env_forge_cli_path_falls_to_root_bin() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let c = all_levels(&mut probe, tmp.path())?;
    probe.set_var("FORGE_CLI_PATH", "   ");
    let found = locate_forge_cli(None, &c.forge_home, &probe, Some(&c.studio_dir))
        .expect("空白 FORGE_CLI_PATH 视同未设，应落到 forge 根 bin");
    assert_eq!(found.level, ForgeCliLevel::ForgeRootBin);
    Ok(())
}

#[test]
fn process_path_scans_entries_in_order() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let empty_dir = tmp.path().join("a-empty");
    let first_hit_dir = tmp.path().join("b-hit");
    let later_hit_dir = tmp.path().join("c-hit");
    let first_hit = place_forge_in(&mut probe, &first_hit_dir)?;
    let _later_hit = place_forge_in(&mut probe, &later_hit_dir)?;
    let path_var = std::env::join_paths([empty_dir, first_hit_dir, later_hit_dir])?;
    probe.set_var("PATH", &path_var.to_string_lossy());
    let found = locate_forge_cli(None, &tmp.path().join("forge-root"), &probe, None)
        .expect("PATH 上有 forge 时应命中");
    assert_eq!(found.path, first_hit);
    assert_eq!(found.level, ForgeCliLevel::ProcessPath);
    Ok(())
}

#[test]
fn forge_cli_path_is_bin_under_forge_root() {
    let root = Path::new("/forge-root");
    assert_eq!(
        forge_cli_path(root),
        root.join("bin").join(forge_file_name())
    );
}

#[test]
fn forge_cli_sibling_sits_beside_studio_executable() {
    let dir = Path::new("/studio/bin");
    assert_eq!(forge_cli_sibling(dir), dir.join(forge_file_name()));
}

#[test]
fn pathext_candidates_default_to_windows_executable_extensions() {
    let base = Path::new(r"C:\tools\forge");
    assert_eq!(
        pathext_candidates(base, None),
        vec![
            PathBuf::from(r"C:\tools\forge.COM"),
            PathBuf::from(r"C:\tools\forge.EXE"),
            PathBuf::from(r"C:\tools\forge.BAT"),
            PathBuf::from(r"C:\tools\forge.CMD"),
        ]
    );
    assert_eq!(
        pathext_candidates(base, Some("   ")),
        pathext_candidates(base, None),
        "空白 PATHEXT 应按缺省补全"
    );
}

#[test]
fn pathext_candidates_follow_pathext_order_and_skip_blank_entries() {
    let base = Path::new(r"C:\tools\forge");
    assert_eq!(
        pathext_candidates(base, Some(".CMD;;.EXE")),
        vec![
            PathBuf::from(r"C:\tools\forge.CMD"),
            PathBuf::from(r"C:\tools\forge.EXE"),
        ]
    );
}

#[cfg(windows)]
#[test]
fn windows_user_candidates_complete_pathext() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let c = all_levels(&mut probe, tmp.path())?;
    let shim_dir = tmp.path().join("shim");
    let bare = shim_dir.join("forge");
    let cmd = shim_dir.join("forge.CMD");
    probe.mark_existing(&cmd);
    let found = locate_forge_cli(Some(&bare), &c.forge_home, &probe, Some(&c.studio_dir))
        .expect("无后缀的 explicit 应按 PATHEXT 补全命中");
    assert_eq!(found.path, cmd);
    assert_eq!(found.level, ForgeCliLevel::Explicit);
    probe.set_var("FORGE_CLI_PATH", &bare.to_string_lossy());
    let found = locate_forge_cli(None, &c.forge_home, &probe, Some(&c.studio_dir))
        .expect("无后缀的 FORGE_CLI_PATH 应按 PATHEXT 补全命中");
    assert_eq!(found.path, cmd);
    assert_eq!(found.level, ForgeCliLevel::EnvForgeCliPath);
    assert_never_probed(&probe, &[&c.root_bin, &c.studio_sibling, &c.path_hit]);
    Ok(())
}

#[cfg(windows)]
#[test]
fn windows_fixed_levels_only_accept_forge_exe() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let c = all_levels(&mut probe, tmp.path())?;
    probe.clear_var("FORGE_CLI_PATH");
    for exe_only in [&c.root_bin, &c.studio_sibling, &c.path_hit] {
        probe.forget(exe_only);
    }
    probe.mark_existing(&c.forge_home.join("bin").join("forge.cmd"));
    probe.mark_existing(&c.studio_dir.join("forge.CMD"));
    probe.mark_existing(&c.path_dir.join("forge.bat"));
    let found = locate_forge_cli(None, &c.forge_home, &probe, Some(&c.studio_dir));
    assert!(
        found.is_none(),
        "第 3、4、5 级只认 forge.exe，不认 .cmd/.bat"
    );
    probe.mark_existing(&c.path_hit);
    let found = locate_forge_cli(None, &c.forge_home, &probe, Some(&c.studio_dir))
        .expect("PATH 上的 forge.exe 应命中");
    assert_eq!(found.path, c.path_hit);
    assert_eq!(found.level, ForgeCliLevel::ProcessPath);
    Ok(())
}

#[cfg(unix)]
#[test]
fn locate_forge_cli_rejects_foreign_executable_and_falls_through_in_path()
-> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;

    struct PathOverrideProbe {
        path_var: String,
        cwd: PathBuf,
    }

    impl EnvProbe for PathOverrideProbe {
        fn env_var(&self, name: &str) -> Option<String> {
            (name == "PATH").then(|| self.path_var.clone())
        }

        fn path_exists(&self, path: &Path) -> bool {
            path.exists()
        }

        fn path_is_executable(&self, path: &Path) -> bool {
            fs::metadata(path).is_ok_and(|metadata| {
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            })
        }

        fn is_forge_cli(&self, path: &Path) -> bool {
            self.path_is_executable(path) && forge_infra::forge_home::probe_forge_cli_identity(path)
        }

        fn cwd(&self) -> PathBuf {
            self.cwd.clone()
        }
    }

    let tmp = tempfile::tempdir()?;
    let foreign_dir = tmp.path().join("foundry-bin");
    let real_dir = tmp.path().join("forge-bin");
    let empty_home = tmp.path().join("empty-home");
    fs::create_dir_all(&foreign_dir)?;
    fs::create_dir_all(&real_dir)?;
    fs::create_dir_all(&empty_home)?;

    let foreign_exe = foreign_dir.join("forge");
    fs::write(
        &foreign_exe,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'forge Version: 0.2.0'; exit 0; fi\necho \"error: unrecognized subcommand '$1'\" >&2\nexit 2\n",
    )?;
    fs::set_permissions(&foreign_exe, fs::Permissions::from_mode(0o755))?;

    let real_exe = real_dir.join("forge");
    fs::write(
        &real_exe,
        "#!/bin/sh\nif [ \"$1\" = \"version\" ]; then echo '0.5.0'; exit 0; fi\nexit 1\n",
    )?;
    fs::set_permissions(&real_exe, fs::Permissions::from_mode(0o755))?;

    let joined_path = std::env::join_paths([&foreign_dir, &real_dir])?
        .to_string_lossy()
        .into_owned();
    let probe = PathOverrideProbe {
        path_var: joined_path,
        cwd: tmp.path().to_path_buf(),
    };

    assert!(
        !validate_explicit(Some(&foreign_exe), &probe),
        "Foundry 等同名外部 forge 不得通过显式校验"
    );
    assert!(
        validate_explicit(Some(&real_exe), &probe),
        "输出单行 semver 的 Forge CLI 应通过显式校验"
    );
    assert_eq!(
        locate_forge_cli(Some(&foreign_exe), &empty_home, &probe, None),
        None,
        "第 1 级指向同名外部 forge 应视为无效候选、返回 None 不落级"
    );
    let found = locate_forge_cli(None, &empty_home, &probe, None)
        .expect("PATH 中应跳过外部 forge 命中后续真 Forge CLI");
    assert_eq!(found.path, real_exe);
    assert_eq!(found.level, ForgeCliLevel::ProcessPath);

    let root_with_foreign = tmp.path().join("foreign-root");
    fs::create_dir_all(root_with_foreign.join("bin"))?;
    fs::copy(&foreign_exe, root_with_foreign.join("bin").join("forge"))?;
    let probe_no_path = PathOverrideProbe {
        path_var: String::new(),
        cwd: tmp.path().to_path_buf(),
    };
    let fallback = locate_forge_cli(None, &root_with_foreign, &probe_no_path, Some(&real_dir))
        .expect("第 3 级身份校验失败且无 PATH 命中时应落到 studio_dir");
    assert_eq!(fallback.path, real_exe);
    assert_eq!(fallback.level, ForgeCliLevel::StudioDir);
    Ok(())
}

#[test]
fn cargo_bin_hits_when_root_bin_absent_and_process_path_empty() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    probe.set_var("HOME", &tmp.path().to_string_lossy());
    let forge_home = tmp.path().join("forge-root");
    let cargo_bin = tmp
        .path()
        .join(".cargo")
        .join("bin")
        .join(forge_file_name());
    fs::create_dir_all(cargo_bin.parent().expect("cargo bin dir"))?;
    fs::write(&cargo_bin, b"#!/bin/sh\n")?;
    probe.mark_existing(&cargo_bin);
    probe.clear_var("PATH");

    let found = locate_forge_cli(None, &forge_home, &probe, None)
        .expect("Finder 启动（无进程 PATH、无 forge根/bin）时应命中 ~/.cargo/bin/forge");
    assert_eq!(found.path, cargo_bin);
    assert_eq!(found.level, ForgeCliLevel::CargoBin);
    Ok(())
}

#[test]
fn cargo_home_env_and_login_shell_path_levels_work_in_order() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let forge_home = tmp.path().join("forge-root");
    let custom_cargo = tmp.path().join("custom-cargo");
    let cargo_bin = custom_cargo.join("bin").join(forge_file_name());
    let shell_dir = tmp.path().join("shell-bin");
    let shell_bin = forge_cli_sibling(&shell_dir);
    let studio_dir = tmp.path().join("studio");
    let studio_bin = forge_cli_sibling(&studio_dir);
    probe.set_var("CARGO_HOME", &custom_cargo.to_string_lossy());
    probe.set_var("PATH", "/usr/bin:/bin");
    probe.set_login_shell_path(&shell_dir.to_string_lossy());
    probe.mark_existing(&cargo_bin);
    probe.mark_existing(&shell_bin);
    probe.mark_existing(&studio_bin);

    let found = locate_forge_cli(None, &forge_home, &probe, Some(&studio_dir))
        .expect("CARGO_HOME/bin 应先于登录 shell PATH 与 studio_dir 命中");
    assert_eq!(found.path, cargo_bin);
    assert_eq!(found.level, ForgeCliLevel::CargoBin);

    probe.forget(&cargo_bin);
    let found = locate_forge_cli(None, &forge_home, &probe, Some(&studio_dir))
        .expect("进程 PATH 为 launchd 默认值时应命中登录 shell PATH");
    assert_eq!(found.path, shell_bin);
    assert_eq!(found.level, ForgeCliLevel::LoginShellPath);
    Ok(())
}

#[test]
fn is_single_line_semver_accepts_forge_version_and_rejects_foreign_outputs() {
    use forge_infra::forge_home::is_single_line_semver;

    assert!(is_single_line_semver("0.5.0"));
    assert!(is_single_line_semver("0.5.0\n"));
    assert!(is_single_line_semver("1.2.3-rc.1+build.42\r\n"));
    assert!(!is_single_line_semver(""));
    assert!(!is_single_line_semver("forge Version: 0.2.0\n"));
    assert!(!is_single_line_semver("v0.5.0\n"));
    assert!(!is_single_line_semver("0.5.0\nextra\n"));
}

fn write_placement_source(root: &Path, content: &[u8]) -> Result<PathBuf, Box<dyn Error>> {
    let studio_dir = root.join("studio");
    fs::create_dir_all(&studio_dir)?;
    let source = forge_cli_sibling(&studio_dir);
    fs::write(&source, content)?;
    Ok(source)
}

fn placement_forge_home(tmp: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let forge_home = tmp.join("forge-root");
    fs::create_dir_all(forge_home.join("bin"))?;
    Ok(forge_home)
}

#[test]
fn place_missing_source_returns_none_without_creating_bin() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let forge_home = tmp.path().join("forge-root");
    fs::create_dir_all(&forge_home)?;
    let source = tmp.path().join("studio").join(forge_file_name());
    assert_eq!(place_forge_cli(&source, &forge_home)?, None);
    assert!(
        !forge_home.join("bin").exists(),
        "source 缺席时不得建 bin 目录"
    );
    Ok(())
}

#[test]
fn place_creates_bin_dir_when_missing() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let forge_home = tmp.path().join("forge-root");
    fs::create_dir_all(&forge_home)?;
    let source = write_placement_source(tmp.path(), b"forge-v1")?;
    let placement = place_forge_cli(&source, &forge_home)?.expect("source 存在时应落位");
    assert_eq!(placement.state, PlacementState::Placed);
    assert_eq!(placement.path, forge_cli_path(&forge_home));
    assert!(forge_home.join("bin").is_dir(), "bin 缺席时应创建目录");
    assert_eq!(fs::read(&placement.path)?, b"forge-v1");
    assert!(!forge_home.join("db").exists(), "落位后根下不得建 db/");
    Ok(())
}

#[test]
fn place_copies_source_when_target_missing() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let forge_home = placement_forge_home(tmp.path())?;
    let source = write_placement_source(tmp.path(), b"forge-v1")?;
    let target = forge_cli_path(&forge_home);
    let placement = place_forge_cli(&source, &forge_home)?.expect("source 存在时应落位");
    assert_eq!(placement.state, PlacementState::Placed);
    assert_eq!(placement.path, target);
    assert_eq!(fs::read(&target)?, b"forge-v1", "落位内容须与 source 一致");
    assert_eq!(
        dir_entries(&forge_home.join("bin"))?,
        vec![forge_file_name()],
        "落位后不留 .forge-*.tmp"
    );
    assert!(!forge_home.join("db").exists(), "落位后根下不得建 db/");
    Ok(())
}

#[test]
fn place_returns_up_to_date_without_rewriting_target() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let forge_home = placement_forge_home(tmp.path())?;
    let source = write_placement_source(tmp.path(), b"forge-v1")?;
    place_forge_cli(&source, &forge_home)?;
    let target = forge_cli_path(&forge_home);
    let modified_before = fs::metadata(&target)?.modified()?;
    let placement = place_forge_cli(&source, &forge_home)?.expect("source 存在时应落位");
    assert_eq!(placement.state, PlacementState::UpToDate);
    assert_eq!(
        fs::metadata(&target)?.modified()?,
        modified_before,
        "摘要相同不得改写目标"
    );
    Ok(())
}

#[test]
fn place_refreshes_target_when_source_digest_differs() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let forge_home = placement_forge_home(tmp.path())?;
    let source = write_placement_source(tmp.path(), b"forge-v1")?;
    place_forge_cli(&source, &forge_home)?;
    fs::write(&source, b"forge-v2")?;
    let target = forge_cli_path(&forge_home);
    let placement = place_forge_cli(&source, &forge_home)?.expect("source 存在时应落位");
    assert_eq!(placement.state, PlacementState::Refreshed);
    assert_eq!(fs::read(&target)?, b"forge-v2", "摘要不同须替换为新内容");
    assert_eq!(
        dir_entries(&forge_home.join("bin"))?,
        vec![forge_file_name()],
        "替换后不留 .forge-*.tmp"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn place_preserves_executable_bit_from_source() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let forge_home = placement_forge_home(tmp.path())?;
    let source = write_placement_source(tmp.path(), b"forge-v1")?;
    let mut permissions = fs::metadata(&source)?.permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&source, permissions)?;
    place_forge_cli(&source, &forge_home)?;
    let mode = fs::metadata(forge_cli_path(&forge_home))?
        .permissions()
        .mode();
    assert_ne!(mode & 0o111, 0, "落位文件须保留可执行位");
    Ok(())
}

#[cfg(unix)]
#[test]
fn place_reports_root_not_writable_when_bin_cannot_be_created() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let forge_home = tmp.path().join("forge-root");
    fs::create_dir_all(&forge_home)?;
    let source = write_placement_source(tmp.path(), b"forge-v1")?;
    let root_writable = deny_writes_to(&forge_home)?;
    let result = place_forge_cli(&source, &forge_home);
    fs::set_permissions(&forge_home, root_writable)?;
    let err = result.expect_err("建不了 bin 目录应返回 RootNotWritable");
    assert_eq!(err.code, PlaceErrorCode::RootNotWritable);
    assert_eq!(err.code.as_str(), "root-not-writable");
    assert_eq!(err.path, forge_home.join("bin"));
    assert!(!forge_home.join("bin").exists(), "建目录失败后不得留下 bin");
    assert!(!forge_home.join("db").exists(), "落位失败不得建 db/");
    Ok(())
}

#[test]
fn place_reports_source_read_when_source_is_not_a_readable_file() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let forge_home = tmp.path().join("forge-root");
    let source = tmp.path().join("studio").join(forge_file_name());
    fs::create_dir_all(&source)?;
    let err = place_forge_cli(&source, &forge_home).expect_err("source 读不了应返回 SourceRead");
    assert_eq!(err.code, PlaceErrorCode::SourceRead);
    assert_eq!(err.code.as_str(), "source-read");
    assert_eq!(err.path, source);
    assert!(
        dir_entries(&forge_home.join("bin"))?.is_empty(),
        "失败后 bin 不留 .forge-*.tmp"
    );
    assert!(!forge_home.join("db").exists(), "落位失败不得建 db/");
    Ok(())
}

#[test]
fn place_reports_digest_when_target_is_not_a_readable_file() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let forge_home = placement_forge_home(tmp.path())?;
    let source = write_placement_source(tmp.path(), b"forge-v1")?;
    let target = forge_cli_path(&forge_home);
    fs::create_dir_all(&target)?;
    let err = place_forge_cli(&source, &forge_home).expect_err("目标读不了摘要应返回 Digest");
    assert_eq!(err.code, PlaceErrorCode::Digest);
    assert_eq!(err.code.as_str(), "digest");
    assert_eq!(err.path, target);
    assert!(target.is_dir(), "摘要读不了时不得替换目标");
    assert_eq!(
        dir_entries(&forge_home.join("bin"))?,
        vec![forge_file_name()],
        "失败后 bin 不留 .forge-*.tmp"
    );
    assert!(!forge_home.join("db").exists(), "落位失败不得建 db/");
    Ok(())
}

#[test]
fn place_reports_replace_and_keeps_target_when_swap_fails() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let forge_home = placement_forge_home(tmp.path())?;
    let source = write_placement_source(tmp.path(), b"forge-v1")?;
    let target = forge_cli_path(&forge_home);
    place_forge_cli(&source, &forge_home)?;
    fs::write(&source, b"forge-v2")?;

    #[cfg(unix)]
    let bin_writable = deny_writes_to(&forge_home.join("bin"))?;
    #[cfg(windows)]
    let target_holder = hold_target_against_rename(&target)?;

    let result = place_forge_cli(&source, &forge_home);

    #[cfg(unix)]
    fs::set_permissions(forge_home.join("bin"), bin_writable)?;
    #[cfg(windows)]
    drop(target_holder);

    let err = result.expect_err("替换中途失败应返回 Replace");
    assert_eq!(err.code, PlaceErrorCode::Replace);
    assert_eq!(err.code.as_str(), "replace");
    assert_eq!(err.path, target);
    assert_eq!(fs::read(&target)?, b"forge-v1", "替换失败后目标保持原文件");
    assert_eq!(
        dir_entries(&forge_home.join("bin"))?,
        vec![forge_file_name()],
        "替换失败后不留 .forge-*.tmp"
    );
    assert!(!forge_home.join("db").exists(), "落位失败不得建 db/");
    Ok(())
}

fn ast_grep_file_name() -> String {
    format!("ast-grep{}", std::env::consts::EXE_SUFFIX)
}

#[test]
fn ast_grep_path_and_bundled_source_resolve_expected_locations() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let forge_home = tmp.path().join("forge-root");
    assert_eq!(
        ast_grep_path(&forge_home),
        forge_home.join("bin").join(ast_grep_file_name())
    );

    let studio_dir = tmp.path().join("studio");
    fs::create_dir_all(&studio_dir)?;
    let studio_exe = studio_dir.join(format!("forge-studio{}", std::env::consts::EXE_SUFFIX));
    let sibling = studio_dir.join(ast_grep_file_name());

    #[cfg(not(target_os = "linux"))]
    assert_eq!(ast_grep_bundled_source(&studio_exe), sibling);

    #[cfg(target_os = "linux")]
    {
        assert_eq!(
            ast_grep_bundled_source(&studio_exe),
            PathBuf::from("/usr/lib/forge-studio/ast-grep")
        );
        fs::write(&sibling, b"ast-grep-local")?;
        assert_eq!(ast_grep_bundled_source(&studio_exe), sibling);
    }

    Ok(())
}

#[test]
fn place_ast_grep_covers_four_states_and_missing_source() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let forge_home = tmp.path().join("forge-root");
    fs::create_dir_all(&forge_home)?;
    let studio_dir = tmp.path().join("studio");
    fs::create_dir_all(&studio_dir)?;
    let source = studio_dir.join(ast_grep_file_name());

    assert_eq!(place_ast_grep(&source, &forge_home)?, None);
    assert!(
        !forge_home.join("bin").exists(),
        "source 缺席时不得建 bin 目录"
    );

    fs::write(&source, b"ast-grep-v1")?;
    let target = ast_grep_path(&forge_home);
    let placed = place_ast_grep(&source, &forge_home)?.expect("source 存在时应落位");
    assert_eq!(placed.state, PlacementState::Placed);
    assert_eq!(placed.path, target);
    assert_eq!(fs::read(&target)?, b"ast-grep-v1");

    let up_to_date = place_ast_grep(&source, &forge_home)?.expect("同摘要应返回 UpToDate");
    assert_eq!(up_to_date.state, PlacementState::UpToDate);
    assert_eq!(up_to_date.path, target);

    fs::write(&source, b"ast-grep-v2")?;
    let refreshed = place_ast_grep(&source, &forge_home)?.expect("摘要变更应刷新");
    assert_eq!(refreshed.state, PlacementState::Refreshed);
    assert_eq!(refreshed.path, target);
    assert_eq!(fs::read(&target)?, b"ast-grep-v2");
    assert_eq!(
        dir_entries(&forge_home.join("bin"))?,
        vec![ast_grep_file_name()],
        "落位后不留临时文件"
    );
    Ok(())
}

#[test]
fn place_forge_cli_and_ast_grep_concurrent_and_sequential_have_no_collision()
-> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let forge_home = placement_forge_home(tmp.path())?;
    let studio_dir = tmp.path().join("studio");
    fs::create_dir_all(&studio_dir)?;
    let forge_source = studio_dir.join(forge_file_name());
    let ast_grep_source = studio_dir.join(ast_grep_file_name());
    fs::write(&forge_source, b"forge-v1")?;
    fs::write(&ast_grep_source, b"ast-grep-v1")?;

    let (forge_res, ast_res) = std::thread::scope(|s| {
        let h1 = s.spawn(|| place_forge_cli(&forge_source, &forge_home));
        let h2 = s.spawn(|| place_ast_grep(&ast_grep_source, &forge_home));
        (h1.join(), h2.join())
    });
    let forge_placement = forge_res
        .expect("forge 线程不应 panic")?
        .expect("forge 应落位");
    let ast_placement = ast_res
        .expect("ast-grep 线程不应 panic")?
        .expect("ast-grep 应落位");
    assert_eq!(forge_placement.state, PlacementState::Placed);
    assert_eq!(ast_placement.state, PlacementState::Placed);

    fs::write(&forge_source, b"forge-v2")?;
    fs::write(&ast_grep_source, b"ast-grep-v2")?;
    let forge_refreshed = place_forge_cli(&forge_source, &forge_home)?.expect("forge 应刷新");
    let ast_refreshed = place_ast_grep(&ast_grep_source, &forge_home)?.expect("ast-grep 应刷新");
    assert_eq!(forge_refreshed.state, PlacementState::Refreshed);
    assert_eq!(ast_refreshed.state, PlacementState::Refreshed);

    assert_eq!(fs::read(forge_cli_path(&forge_home))?, b"forge-v2");
    assert_eq!(fs::read(ast_grep_path(&forge_home))?, b"ast-grep-v2");
    let mut expected = vec![ast_grep_file_name(), forge_file_name()];
    expected.sort();
    assert_eq!(dir_entries(&forge_home.join("bin"))?, expected);
    Ok(())
}

#[cfg(unix)]
fn deny_writes_to(dir: &Path) -> Result<fs::Permissions, io::Error> {
    let writable = fs::metadata(dir)?.permissions();
    let mut readonly = writable.clone();
    readonly.set_mode(0o555);
    fs::set_permissions(dir, readonly)?;
    Ok(writable)
}

#[cfg(windows)]
fn hold_target_against_rename(target: &Path) -> Result<fs::File, io::Error> {
    const FILE_SHARE_READ: u32 = 1;
    fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(target)
}

fn dir_entries(dir: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

fn read_settings_json(root: &Path) -> Result<serde_json::Value, Box<dyn Error>> {
    let text = fs::read_to_string(root.join(FILE_NAME))?;
    Ok(serde_json::from_str(&text)?)
}

#[test]
fn settings_missing_file_reads_default_without_warning() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let (settings, warning) = settings::load(tmp.path());
    assert_eq!(settings, StudioSettings::default());
    assert_eq!(settings.forge_cli_path, None);
    assert_eq!(warning, None);
    Ok(())
}

#[test]
fn settings_store_writes_single_pretty_key_and_loads_back_without_tmp_residue()
-> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let cli = tmp.path().join("bin").join("forge");
    settings::store(
        tmp.path(),
        &StudioSettings {
            forge_cli_path: Some(cli.clone()),
        },
    )?;
    assert_eq!(FILE_NAME, "studio-settings.json");
    assert_eq!(
        read_settings_json(tmp.path())?,
        json!({"forge_cli_path": cli})
    );
    assert_eq!(dir_entries(tmp.path())?, vec![FILE_NAME.to_owned()]);
    let (settings, warning) = settings::load(tmp.path());
    assert_eq!(settings.forge_cli_path, Some(cli));
    assert_eq!(warning, None);
    Ok(())
}

#[test]
fn settings_store_none_writes_null_and_drops_previous_keys() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    fs::write(
        tmp.path().join(FILE_NAME),
        r#"{"forge_cli_path": "/old/forge", "legacy_key": 1}"#,
    )?;
    settings::store(tmp.path(), &StudioSettings::default())?;
    assert_eq!(
        read_settings_json(tmp.path())?,
        json!({"forge_cli_path": null})
    );
    assert_eq!(dir_entries(tmp.path())?, vec![FILE_NAME.to_owned()]);
    let (settings, warning) = settings::load(tmp.path());
    assert_eq!(settings, StudioSettings::default());
    assert_eq!(warning, None);
    Ok(())
}

#[test]
fn settings_store_replaces_corrupt_file() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let cli = tmp.path().join("forge");
    fs::write(tmp.path().join(FILE_NAME), b"{ not json")?;
    settings::store(
        tmp.path(),
        &StudioSettings {
            forge_cli_path: Some(cli.clone()),
        },
    )?;
    assert_eq!(
        read_settings_json(tmp.path())?,
        json!({"forge_cli_path": cli})
    );
    assert_eq!(dir_entries(tmp.path())?, vec![FILE_NAME.to_owned()]);
    Ok(())
}

#[test]
fn settings_invalid_json_falls_back_to_default_with_warning() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    fs::write(tmp.path().join(FILE_NAME), b"{ not json")?;
    let (settings, warning) = settings::load(tmp.path());
    assert_eq!(settings, StudioSettings::default());
    let warning = warning.expect("非法 JSON 应回默认并给出警告");
    assert!(
        warning.starts_with("studio-settings.json 非法，视为默认："),
        "实际警告：{warning}"
    );
    Ok(())
}

#[test]
fn settings_type_mismatch_falls_back_to_default_with_warning() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    fs::write(tmp.path().join(FILE_NAME), br#"{"forge_cli_path": 42}"#)?;
    let (settings, warning) = settings::load(tmp.path());
    assert_eq!(settings, StudioSettings::default());
    let warning = warning.expect("类型不符应回默认并给出警告");
    assert!(
        warning.starts_with("studio-settings.json 非法，视为默认："),
        "实际警告：{warning}"
    );
    Ok(())
}

#[test]
fn settings_unknown_keys_are_ignored() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let cli = tmp.path().join("forge");
    fs::write(
        tmp.path().join(FILE_NAME),
        format!(
            r#"{{"future_key": {{"nested": [1, 2]}}, "forge_cli_path": {}}}"#,
            serde_json::to_string(&cli)?
        ),
    )?;
    let (settings, warning) = settings::load(tmp.path());
    assert_eq!(settings.forge_cli_path, Some(cli));
    assert_eq!(warning, None);
    Ok(())
}

fn zshrc_probe(home: &Path) -> FakeProbe {
    let mut probe = FakeProbe::with_home(home);
    probe.set_var("HOME", &home.to_string_lossy());
    probe
}

fn zshrc_file(home: &Path) -> PathBuf {
    home.join(".zshrc")
}

#[test]
fn zshrc_without_home_reports_home_missing_for_read_and_actions() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    assert!(matches!(
        zshrc::is_enabled(&probe),
        Err(ZshrcError::HomeMissing)
    ));
    assert!(matches!(
        zshrc::enable(&probe, tmp.path()),
        Err(ZshrcError::HomeMissing)
    ));
    assert!(matches!(
        zshrc::disable(&probe),
        Err(ZshrcError::HomeMissing)
    ));
    probe.set_var("HOME", "");
    assert!(
        matches!(zshrc::is_enabled(&probe), Err(ZshrcError::HomeMissing)),
        "空 HOME 视同缺席"
    );
    Ok(())
}

#[test]
fn zshrc_missing_reads_disabled_and_actions_refuse_without_creating() -> Result<(), Box<dyn Error>>
{
    let tmp = tempfile::tempdir()?;
    let probe = zshrc_probe(tmp.path());
    assert!(!zshrc::is_enabled(&probe)?, "缺失时开关应显示关");
    let err = zshrc::enable(&probe, tmp.path()).expect_err("缺失时开启应拒绝");
    assert!(matches!(err, ZshrcError::Missing));
    let err = zshrc::disable(&probe).expect_err("缺失时关闭应拒绝");
    assert!(matches!(err, ZshrcError::Missing));
    assert!(
        !zshrc_file(tmp.path()).exists(),
        "缺失边界下不得创建 ~/.zshrc"
    );
    Ok(())
}

#[test]
fn zshrc_readonly_reads_by_content_and_actions_refuse_without_rewrite() -> Result<(), Box<dyn Error>>
{
    let tmp = tempfile::tempdir()?;
    let probe = zshrc_probe(tmp.path());
    let file = zshrc_file(tmp.path());
    let original = format!("# user\n{}\n", zshrc::path_line(tmp.path()));
    fs::write(&file, &original)?;
    let writable = fs::metadata(&file)?.permissions();
    let mut permissions = writable.clone();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions)?;
    assert!(zshrc::is_enabled(&probe)?, "只读时仍按内容判定开关");
    let err = zshrc::enable(&probe, tmp.path()).expect_err("只读时开启应拒绝");
    assert!(matches!(err, ZshrcError::ReadOnly));
    let err = zshrc::disable(&probe).expect_err("只读时关闭应拒绝");
    assert!(matches!(err, ZshrcError::ReadOnly));
    assert_eq!(
        fs::read_to_string(&file)?,
        original,
        "只读边界下不得改写 ~/.zshrc"
    );
    fs::set_permissions(&file, writable)?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn zshrc_symlink_reports_symlinked_for_read_and_actions() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let probe = zshrc_probe(tmp.path());
    let target = tmp.path().join("dotfiles").join("zshrc");
    fs::create_dir_all(target.parent().expect("dotfiles 目录有父目录"))?;
    let original = format!("# user\n{}\n", zshrc::path_line(tmp.path()));
    fs::write(&target, &original)?;
    std::os::unix::fs::symlink(&target, zshrc_file(tmp.path()))?;
    assert!(matches!(
        zshrc::is_enabled(&probe),
        Err(ZshrcError::Symlinked)
    ));
    assert!(matches!(
        zshrc::enable(&probe, tmp.path()),
        Err(ZshrcError::Symlinked)
    ));
    assert!(matches!(zshrc::disable(&probe), Err(ZshrcError::Symlinked)));
    assert!(
        fs::symlink_metadata(zshrc_file(tmp.path()))?
            .file_type()
            .is_symlink(),
        "软链不得被替换为普通文件"
    );
    assert_eq!(fs::read_to_string(&target)?, original, "软链目标不得被改写");
    Ok(())
}

#[test]
fn zshrc_enable_appends_marker_line() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let probe = zshrc_probe(tmp.path());
    fs::write(zshrc_file(tmp.path()), "# user")?;
    assert!(!zshrc::is_enabled(&probe)?);
    zshrc::enable(&probe, tmp.path())?;
    let line = format!(
        "export PATH=\"{}:$PATH\" # forge-studio",
        tmp.path().display()
    );
    assert_eq!(zshrc::path_line(tmp.path()), line);
    assert_eq!(MARKER, "# forge-studio");
    assert_eq!(
        fs::read_to_string(zshrc_file(tmp.path()))?,
        format!("# user\n{line}\n"),
        "原内容缺行尾换行时先补换行再追加标记行"
    );
    assert!(zshrc::is_enabled(&probe)?);
    Ok(())
}

#[test]
fn zshrc_enable_replaces_stale_marker_line_and_stays_idempotent() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let probe = zshrc_probe(tmp.path());
    fs::write(
        zshrc_file(tmp.path()),
        "# user\nexport PATH=\"/old/forge/bin:$PATH\" # forge-studio\n",
    )?;
    zshrc::enable(&probe, tmp.path())?;
    let replaced = format!("# user\n{}\n", zshrc::path_line(tmp.path()));
    assert_eq!(
        fs::read_to_string(zshrc_file(tmp.path()))?,
        replaced,
        "指向旧 CLI 目录的标记行应替换为当前生效 CLI 目录"
    );
    zshrc::enable(&probe, tmp.path())?;
    assert_eq!(
        fs::read_to_string(zshrc_file(tmp.path()))?,
        replaced,
        "重复开启不得重复追加"
    );
    assert_eq!(
        fs::read_to_string(zshrc_file(tmp.path()))?
            .lines()
            .filter(|line| line.contains(MARKER))
            .count(),
        1
    );
    Ok(())
}

#[test]
fn zshrc_disable_removes_marker_line_with_its_newline() -> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let probe = zshrc_probe(tmp.path());
    let line = zshrc::path_line(tmp.path());
    fs::write(zshrc_file(tmp.path()), format!("# a\n{line}\n# b\n"))?;
    zshrc::disable(&probe)?;
    assert_eq!(fs::read_to_string(zshrc_file(tmp.path()))?, "# a\n# b\n");
    assert!(!zshrc::is_enabled(&probe)?);
    fs::write(zshrc_file(tmp.path()), format!("# a\n{line}"))?;
    zshrc::disable(&probe)?;
    assert_eq!(
        fs::read_to_string(zshrc_file(tmp.path()))?,
        "# a\n",
        "文件末尾无换行的标记行整行移除"
    );
    let without_marker = fs::read_to_string(zshrc_file(tmp.path()))?;
    zshrc::disable(&probe)?;
    assert_eq!(
        fs::read_to_string(zshrc_file(tmp.path()))?,
        without_marker,
        "无标记行时关闭不改写"
    );
    Ok(())
}

#[test]
fn preview_forge_home_root_follows_env_pointer_then_existing_db_without_creating()
-> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let mut probe = FakeProbe::with_home(tmp.path());
    let pointer_root = build_pointer_root(&probe, tmp.path())?;
    assert_eq!(
        preview_forge_home_root(&probe),
        pointer_root,
        "已写入的全局根指针即重启后生效的根"
    );
    let env_root = build_env_forge_home(&mut probe, tmp.path());
    assert_eq!(
        preview_forge_home_root(&probe),
        env_root,
        "FORGE_HOME 环境变量仍优先于根指针"
    );
    probe.clear_var("FORGE_HOME");
    clear_global_pointer(&probe)?;
    let user_default = user_default_root(&probe);
    assert_eq!(
        preview_forge_home_root(&probe),
        user_default,
        "留空恢复默认时显示解析出的默认根"
    );
    assert!(!user_default.join("db").exists(), "预览只读，不得创建目录");
    Ok(())
}
