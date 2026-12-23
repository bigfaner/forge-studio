#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]
#![expect(clippy::panic, reason = "集成测试夹具：panic 即测试失败")]

use std::fs;
use std::path::{Path, PathBuf};

use forge_agents::{
    CapabilitiesRoot, CapabilityKind, CommandRunner, ImportError, ImportRequest, ImportSource,
    LocalFileFetcher, TempRoot, import,
};
use forge_infra::ports::{RunError, RunOutput};
use tempfile::tempdir;

struct RefuseRunner;

impl CommandRunner for RefuseRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Err(RunError {
            message: "落盘集成测试不应发起外部命令".to_owned(),
        })
    }
}

struct FixedRoot(PathBuf);

impl TempRoot for FixedRoot {
    fn temp_root(&self) -> PathBuf {
        self.0.clone()
    }
}

struct FixedCapRoot(PathBuf);

impl CapabilitiesRoot for FixedCapRoot {
    fn capabilities_root(&self) -> Result<PathBuf, ImportError> {
        Ok(self.0.clone())
    }
}

struct Store {
    temp: tempfile::TempDir,
    home: PathBuf,
    cap_root: PathBuf,
    temp_root: FixedRoot,
    cap: FixedCapRoot,
}

impl Store {
    fn new() -> Self {
        let temp = tempdir().expect("临时目录应可建");
        let home = temp.path().join("home");
        fs::create_dir_all(&home).expect("home 应可建");
        let cap_root = home.join("capabilities");
        Self {
            temp_root: FixedRoot(temp.path().to_path_buf()),
            cap: FixedCapRoot(cap_root.clone()),
            temp,
            home,
            cap_root,
        }
    }

    fn source_dir(&self, name: &str) -> PathBuf {
        self.temp.path().join("sources").join(name)
    }
}

fn request(store: &Store, kind: CapabilityKind, source: ImportSource) -> ImportRequest<'_> {
    ImportRequest {
        kind,
        source,
        runner: &RefuseRunner,
        bytes: &LocalFileFetcher,
        temp_root: &store.temp_root,
        root: &store.cap,
    }
}

fn skill_source(store: &Store, dir_name: &str, frontmatter_name: &str) -> ImportSource {
    let dir = store.source_dir(dir_name);
    fs::create_dir_all(&dir).expect("来源目录应可建");
    fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {frontmatter_name}\ndescription: 描述\n---\n\n正文\n"),
    )
    .expect("SKILL.md 应可写");
    ImportSource::LocalDir(dir)
}

fn expert_source(store: &Store, file_name: &str, frontmatter_name: Option<&str>) -> ImportSource {
    let file = store.source_dir(file_name);
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent).expect("来源目录应可建");
    }
    let body = match frontmatter_name {
        Some(name) => format!("---\nname: {name}\ndescription: 描述\n---\n\n正文\n"),
        None => "没有 frontmatter 的正文\n".to_owned(),
    };
    fs::write(&file, body).expect("专家 .md 应可写");
    ImportSource::LocalFile(file)
}

fn assert_no_staging_leftovers(kind_dir: &Path) {
    let leftovers: Vec<String> = fs::read_dir(kind_dir)
        .expect("kind 目录应可读")
        .map(|entry| {
            entry
                .expect("目录项应可读")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.starts_with(".import-tmp"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "失败后不应残留临时落盘目录：{leftovers:?}"
    );
}

fn read_bytes(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|e| panic!("{} 应可读：{e}", path.display()))
}

#[test]
fn charset_invalid_derived_names_still_land_and_list_for_skill_and_expert() {
    let store = Store::new();

    let outcome = import(&request(
        &store,
        CapabilityKind::Skill,
        skill_source(&store, "My_Skill", "My_Skill"),
    ))
    .expect("派生名不合法的技能应照常落正本");
    assert_eq!(outcome.name, "My_Skill");
    let landed = store
        .cap_root
        .join("skills")
        .join("My_Skill")
        .join("SKILL.md");
    let expected = "---\nname: My_Skill\ndescription: 描述\n---\n\n正文\n";
    assert_eq!(
        fs::read_to_string(&landed).unwrap_or_else(|e| panic!("{} 应可读：{e}", landed.display())),
        expected
    );

    let outcome = import(&request(
        &store,
        CapabilityKind::Expert,
        expert_source(&store, "we ird!.md", Some("we ird!")),
    ))
    .expect("派生名不合法的专家应照常落正本");
    assert_eq!(outcome.name, "we ird!");
    assert!(
        store.cap_root.join("experts").join("we ird!.md").is_file(),
        "专家正本应在位"
    );

    let listing = forge_agents::capabilities::list(&store.home).expect("列表应可读");
    let names: Vec<(CapabilityKind, String)> = listing
        .entries
        .iter()
        .map(|entry| (entry.kind, entry.name.clone()))
        .collect();
    assert!(
        names.contains(&(CapabilityKind::Skill, "My_Skill".to_owned())),
        "技能列表应含导入条目：{names:?}"
    );
    assert!(
        names.contains(&(CapabilityKind::Expert, "we ird!".to_owned())),
        "专家列表应含导入条目：{names:?}"
    );
}

#[test]
fn existing_skill_entry_is_never_replaced_by_import() {
    let store = Store::new();
    let existing = store.cap_root.join("skills").join("dup");
    fs::create_dir_all(&existing).expect("预置条目应可建");
    fs::write(existing.join("SKILL.md"), b"old-bytes").expect("预置 SKILL.md 应可写");

    let err = import(&request(
        &store,
        CapabilityKind::Skill,
        skill_source(&store, "dup", "dup"),
    ))
    .expect_err("同名导入应失败");
    assert_eq!(err.code(), "ERR_CAPABILITY_NAME_DUPLICATE", "{err} 错误码");

    assert_eq!(
        read_bytes(&existing.join("SKILL.md")),
        b"old-bytes",
        "既有条目字节哈希应不变"
    );
    assert_no_staging_leftovers(&store.cap_root.join("skills"));
}

#[test]
fn existing_expert_entry_is_never_replaced_by_import() {
    let store = Store::new();
    let existing = store.cap_root.join("experts");
    fs::create_dir_all(&existing).expect("experts 目录应可建");
    fs::write(existing.join("dup.md"), b"old-expert").expect("预置专家应可写");

    let err = import(&request(
        &store,
        CapabilityKind::Expert,
        expert_source(&store, "dup.md", Some("dup")),
    ))
    .expect_err("同名专家导入应失败");
    assert_eq!(err.code(), "ERR_CAPABILITY_NAME_DUPLICATE", "{err} 错误码");
    assert_eq!(
        read_bytes(&existing.join("dup.md")),
        b"old-expert",
        "既有专家正本应原样"
    );
    assert_no_staging_leftovers(&existing);
}

#[test]
fn builtin_names_reject_as_duplicate_before_any_disk_write() {
    let store = Store::new();

    let err = import(&request(
        &store,
        CapabilityKind::Skill,
        skill_source(&store, "grilling", "grilling"),
    ))
    .expect_err("内置清单重名应拒绝");
    assert_eq!(err.code(), "ERR_CAPABILITY_NAME_DUPLICATE", "{err} 错误码");
    assert!(
        !store.cap_root.join("skills").join("grilling").exists(),
        "内置重名拒绝应零正本落盘"
    );
    assert_no_staging_leftovers(&store.cap_root.join("skills"));
}

#[test]
fn frontmatter_name_mismatch_rejects_skill_and_expert() {
    let store = Store::new();

    let err = import(&request(
        &store,
        CapabilityKind::Skill,
        skill_source(&store, "alpha", "beta"),
    ))
    .expect_err("技能 frontmatter 不一致应拒绝");
    assert_eq!(err.code(), "ERR_CAPABILITY_NAME_MISMATCH", "{err} 错误码");
    assert!(
        !store.cap_root.join("skills").join("alpha").exists(),
        "拒绝后技能正本不应落盘"
    );
    assert_no_staging_leftovers(&store.cap_root.join("skills"));

    let err = import(&request(
        &store,
        CapabilityKind::Expert,
        expert_source(&store, "alpha.md", Some("beta")),
    ))
    .expect_err("专家 frontmatter 不一致应拒绝");
    assert_eq!(err.code(), "ERR_CAPABILITY_NAME_MISMATCH", "{err} 错误码");
    assert!(
        !store.cap_root.join("experts").join("alpha.md").exists(),
        "拒绝后专家正本不应落盘"
    );
    assert_no_staging_leftovers(&store.cap_root.join("experts"));
}

#[test]
fn missing_or_malformed_frontmatter_passes_consistency_check() {
    let store = Store::new();

    import(&request(
        &store,
        CapabilityKind::Expert,
        expert_source(&store, "plain.md", None),
    ))
    .expect("frontmatter 缺失应视为无不一致");
    assert!(
        store.cap_root.join("experts").join("plain.md").is_file(),
        "frontmatter 缺失的专家应照常落正本"
    );

    let dir = store.source_dir("no-name");
    fs::create_dir_all(&dir).expect("来源目录应可建");
    fs::write(dir.join("SKILL.md"), "---\ndescription: 无名\n---\n正文\n")
        .expect("SKILL.md 应可写");

    import(&request(
        &store,
        CapabilityKind::Skill,
        ImportSource::LocalDir(dir),
    ))
    .expect("frontmatter 畸形（缺 name）应视为无不一致");
    assert!(
        store
            .cap_root
            .join("skills")
            .join("no-name")
            .join("SKILL.md")
            .is_file(),
        "frontmatter 畸形的技能应照常落正本"
    );
}
