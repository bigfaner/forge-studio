#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]
#![expect(clippy::panic, reason = "集成测试夹具：panic 即测试失败")]

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::thread;

use forge_agents::{
    ByteSource, CapabilitiesRoot, CapabilityKind, CommandRunner, ImportError, ImportRequest,
    ImportSource, LocalFileFetcher, TempRoot, import,
};
use forge_infra::ports::{RunError, RunOutput};
use serde_json::Value;
use tempfile::tempdir;

struct RefuseRunner;

impl CommandRunner for RefuseRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Err(RunError {
            message: "落盘集成测试不应发起外部命令".to_owned(),
            timed_out: false,
        })
    }
}

struct FakeBytes(Vec<u8>);

impl ByteSource for FakeBytes {
    fn fetch(&self, _: &str) -> Result<Box<dyn Read>, ImportError> {
        Ok(Box::new(io::Cursor::new(self.0.clone())))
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
        target_name: None,
        overwrite: false,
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
    assert_dir_clean(kind_dir);
    if let Some(cap_root) = kind_dir.parent() {
        assert_dir_clean(&cap_root.join(".staging"));
    }
}

fn assert_dir_clean(dir: &Path) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return,
        Err(err) => panic!("目录应可读（{}）：{err}", dir.display()),
    };
    let leftovers: Vec<String> = entries
        .map(|entry| {
            entry
                .expect("目录项应可读")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.starts_with(".import-tmp") || name.starts_with(".import-backup"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "失败后不应残留临时落盘或备份目录（{}）：{leftovers:?}",
        dir.display()
    );
}

fn read_bytes(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|e| panic!("{} 应可读：{e}", path.display()))
}

#[test]
fn charset_invalid_derived_names_reject_without_landing_for_skill_and_expert() {
    let store = Store::new();

    let err = import(&request(
        &store,
        CapabilityKind::Skill,
        skill_source(&store, "My_Skill", "My_Skill"),
    ))
    .expect_err("派生名不合法的技能应拒绝落盘");
    assert_eq!(err.code(), "ERR_CAPABILITY_NAME_INVALID");
    assert!(!store.cap_root.join("skills").join("My_Skill").exists());
    assert_no_staging_leftovers(&store.cap_root.join("skills"));

    let err = import(&request(
        &store,
        CapabilityKind::Expert,
        expert_source(&store, "we ird!.md", Some("we ird!")),
    ))
    .expect_err("派生名不合法的专家应拒绝落盘");
    assert_eq!(err.code(), "ERR_CAPABILITY_NAME_INVALID");
    assert!(!store.cap_root.join("experts").join("we ird!.md").exists());
    assert_no_staging_leftovers(&store.cap_root.join("experts"));
}

#[test]
fn target_name_override_lands_renamed_skill_and_expert_and_rejects_invalid_target() {
    let store = Store::new();

    let outcome = import(&ImportRequest {
        target_name: Some("my-skill".to_owned()),
        ..request(
            &store,
            CapabilityKind::Skill,
            skill_source(&store, "My_Skill", "My_Skill"),
        )
    })
    .expect("target_name 覆盖非法派生名应成功落盘");
    assert_eq!(outcome.name, "my-skill");
    let landed = store
        .cap_root
        .join("skills")
        .join("my-skill")
        .join("SKILL.md");
    assert_eq!(
        fs::read_to_string(&landed).unwrap_or_else(|e| panic!("{} 应可读：{e}", landed.display())),
        "---\nname: my-skill\ndescription: 描述\n---\n\n正文\n"
    );

    let outcome = import(&ImportRequest {
        target_name: Some("we-ird".to_owned()),
        ..request(
            &store,
            CapabilityKind::Expert,
            expert_source(&store, "we ird!.md", Some("we ird!")),
        )
    })
    .expect("target_name 覆盖非法专家名应成功落盘");
    assert_eq!(outcome.name, "we-ird");
    assert_eq!(
        fs::read_to_string(store.cap_root.join("experts").join("we-ird.md"))
            .expect("改名后专家正本应可读"),
        "---\nname: we-ird\ndescription: 描述\n---\n\n正文\n"
    );

    let err = import(&ImportRequest {
        target_name: Some("Bad_Target".to_owned()),
        ..request(
            &store,
            CapabilityKind::Skill,
            skill_source(&store, "valid-src", "valid-src"),
        )
    })
    .expect_err("非法 target_name 应拒绝");
    assert_eq!(err.code(), "ERR_CAPABILITY_NAME_INVALID");
    assert!(!store.cap_root.join("skills").join("Bad_Target").exists());
    assert!(!store.cap_root.join("skills").join("valid-src").exists());

    let err = import(&ImportRequest {
        target_name: Some("grilling".to_owned()),
        ..request(
            &store,
            CapabilityKind::Skill,
            skill_source(&store, "valid-src-2", "valid-src-2"),
        )
    })
    .expect_err("内置重名 target_name 应拒绝");
    assert_eq!(err.code(), "ERR_CAPABILITY_NAME_DUPLICATE");

    let listing = forge_agents::capabilities::list(&store.home).expect("列表应可读");
    assert!(
        listing.entries.iter().any(|e| e.name == "my-skill"),
        "改名后技能应出现在列表中"
    );
    assert!(
        listing.entries.iter().any(|e| e.name == "we-ird"),
        "改名后专家应出现在列表中"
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

fn overwrite_request(
    store: &Store,
    kind: CapabilityKind,
    source: ImportSource,
) -> ImportRequest<'_> {
    ImportRequest {
        overwrite: true,
        ..request(store, kind, source)
    }
}

fn assert_no_backup_leftovers(kind_dir: &Path) {
    let leftovers: Vec<String> = fs::read_dir(kind_dir)
        .expect("kind 目录应可读")
        .map(|entry| {
            entry
                .expect("目录项应可读")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.contains(".import-backup-"))
        .collect();
    assert!(leftovers.is_empty(), "覆盖后不应残留备份：{leftovers:?}");
}

#[test]
fn overwrite_replaces_existing_skill_and_expert_without_backup_leftovers() {
    let store = Store::new();
    let skills = store.cap_root.join("skills");
    fs::create_dir_all(skills.join("dup")).expect("预置条目应可建");
    fs::write(skills.join("dup").join("SKILL.md"), b"old-bytes").expect("预置 SKILL.md 应可写");
    fs::create_dir_all(skills.join("bystander")).expect("旁路条目应可建");
    fs::write(skills.join("bystander").join("SKILL.md"), b"keep").expect("旁路应可写");
    let experts = store.cap_root.join("experts");
    fs::create_dir_all(&experts).expect("experts 目录应可建");
    fs::write(experts.join("dup.md"), b"old-expert").expect("预置专家应可写");

    import(&overwrite_request(
        &store,
        CapabilityKind::Skill,
        skill_source(&store, "dup", "dup"),
    ))
    .expect("覆盖导入技能应成功");
    import(&overwrite_request(
        &store,
        CapabilityKind::Expert,
        expert_source(&store, "dup.md", Some("dup")),
    ))
    .expect("覆盖导入专家应成功");

    let skill_body = read_bytes(&skills.join("dup").join("SKILL.md"));
    assert_ne!(skill_body, b"old-bytes", "技能正本应被新内容替换");
    assert!(
        String::from_utf8_lossy(&skill_body).contains("正文"),
        "新内容应就位"
    );
    let expert_body = read_bytes(&experts.join("dup.md"));
    assert!(
        String::from_utf8_lossy(&expert_body).contains("正文"),
        "专家新内容应就位"
    );
    assert_eq!(
        read_bytes(&skills.join("bystander").join("SKILL.md")),
        b"keep",
        "旁路条目不受影响"
    );
    assert_no_backup_leftovers(&skills);
    assert_no_backup_leftovers(&experts);
}

#[test]
fn overwrite_still_rejects_builtin_names() {
    let store = Store::new();
    let err = import(&overwrite_request(
        &store,
        CapabilityKind::Skill,
        skill_source(&store, "grilling", "grilling"),
    ))
    .expect_err("内置名即使覆盖也应拒绝");
    assert_eq!(err.code(), "ERR_CAPABILITY_NAME_DUPLICATE", "{err} 错误码");
    assert!(
        !store.cap_root.join("skills").join("grilling").exists(),
        "内置名不应落盘"
    );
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

// ── G1-23 / G1-24 / G1-26：sources 记录、失败零落盘、同锁串行 ──

fn manifest_sources(store: &Store) -> Value {
    let text =
        fs::read_to_string(store.cap_root.join("manifest.json")).expect("manifest.json 应可读");
    let manifest: Value = serde_json::from_str(&text).expect("manifest.json 应为合法 JSON");
    manifest
        .get("sources")
        .expect("manifest 应含 sources 字段")
        .clone()
}

fn root_entries(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    collect_rel_entries(root, root, &mut out);
    out.sort();
    out
}

fn collect_rel_entries(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    for entry in read {
        let entry = entry.expect("目录项应可读");
        let rel = entry
            .path()
            .strip_prefix(root)
            .expect("条目应在根内")
            .to_string_lossy()
            .replace('\\', "/");
        out.push(rel);
        if entry.file_type().expect("类型应可读").is_dir() {
            collect_rel_entries(root, &entry.path(), out);
        }
    }
}

fn assert_no_token_leftovers(store: &Store) {
    assert_no_staging_leftovers(&store.cap_root.join("skills"));
    assert_no_staging_leftovers(&store.cap_root.join("experts"));
    let tokens: Vec<String> = fs::read_dir(store.temp.path())
        .expect("受控临时根应可读")
        .map(|entry| {
            entry
                .expect("目录项应可读")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.starts_with("forge-import-") || name.starts_with(".import-tmp"))
        .collect();
    assert!(
        tokens.is_empty(),
        "受控临时根不应残留导入 token 目录：{tokens:?}"
    );
}

#[test]
fn manifest_sources_records_url_and_local_shapes_without_absolute_paths() {
    let store = Store::new();
    let fake = FakeBytes("# 正文".as_bytes().to_vec());
    let req = ImportRequest {
        kind: CapabilityKind::Expert,
        source: ImportSource::Url("https://example.com/docs/delta.md".to_owned()),
        target_name: None,
        overwrite: false,
        runner: &RefuseRunner,
        bytes: &fake,
        temp_root: &store.temp_root,
        root: &store.cap,
    };
    import(&req).expect("URL markdown 导入应成功");
    assert_eq!(
        manifest_sources(&store),
        serde_json::json!({ "delta": "https://example.com/docs/delta.md" }),
        "URL 来源应记地址原文"
    );

    let outcome = import(&request(
        &store,
        CapabilityKind::Skill,
        skill_source(&store, "alpha", "alpha"),
    ))
    .expect("本地文件夹导入应成功");
    assert_eq!(outcome.name, "alpha");
    let sources = manifest_sources(&store);
    let local = sources
        .get("alpha")
        .and_then(|v| v.as_str())
        .expect("本地来源应记入 sources");
    assert_eq!(local, "local:alpha", "本地来源应记 local:<名>");
    assert!(
        !local.contains(store.temp.path().to_string_lossy().as_ref()),
        "sources 值不应含本机临时根绝对路径：{local}"
    );
}

#[test]
fn failure_paths_leave_root_entries_manifest_bytes_and_temp_root_untouched() {
    let store = Store::new();
    fs::create_dir_all(store.cap_root.join("skills")).expect("skills 目录应可建");
    fs::create_dir_all(store.cap_root.join("experts")).expect("experts 目录应可建");
    fs::write(
        store.cap_root.join("manifest.json"),
        "{\n  \"disabled_skills\": [\"x\"],\n  \"disabled_experts\": [],\n  \"sources\": {\"x\": \"local:x\"}\n}\n",
    )
    .expect("预置 manifest 应可写");
    fs::write(store.cap_root.join("experts").join("dup.md"), b"old-expert")
        .expect("预置重名专家应可写");
    let dup_skill = store.cap_root.join("skills").join("dup");
    fs::create_dir_all(&dup_skill).expect("预置重名技能应可建");
    fs::write(dup_skill.join("SKILL.md"), b"old-bytes").expect("预置重名 SKILL.md 应可写");

    let entries_before = root_entries(&store.cap_root);
    let manifest_before = read_bytes(&store.cap_root.join("manifest.json"));

    let bad_shape_dir = store.source_dir("empty");
    fs::create_dir_all(&bad_shape_dir).expect("空来源目录应可建");
    let failures = [
        (
            "frontmatter 不一致",
            CapabilityKind::Skill,
            skill_source(&store, "alpha", "beta"),
            "ERR_CAPABILITY_NAME_MISMATCH",
        ),
        (
            "既有条目重名",
            CapabilityKind::Skill,
            skill_source(&store, "dup", "dup"),
            "ERR_CAPABILITY_NAME_DUPLICATE",
        ),
        (
            "内置清单重名",
            CapabilityKind::Skill,
            skill_source(&store, "grilling", "grilling"),
            "ERR_CAPABILITY_NAME_DUPLICATE",
        ),
        (
            "空目录形态",
            CapabilityKind::Skill,
            ImportSource::LocalDir(bad_shape_dir),
            "ERR_IMPORT_SHAPE_INVALID",
        ),
        (
            "重名专家",
            CapabilityKind::Expert,
            expert_source(&store, "dup.md", Some("dup")),
            "ERR_CAPABILITY_NAME_DUPLICATE",
        ),
    ];
    for (label, kind, source, expected_code) in failures {
        let err = import(&request(&store, kind, source))
            .map(|o| format!("应失败，却得到 {o:?}"))
            .expect_err(label);
        assert_eq!(err.code(), expected_code, "{label} 错误码");
        assert_eq!(
            root_entries(&store.cap_root),
            entries_before,
            "{label} 后 capabilities 根条目集合应不变"
        );
        assert_eq!(
            read_bytes(&store.cap_root.join("manifest.json")),
            manifest_before,
            "{label} 后 manifest.json 字节应不变"
        );
        assert_no_token_leftovers(&store);
    }
}

#[test]
fn concurrent_imports_serialize_and_manifest_implies_both_landings() {
    let store = Store::new();
    fs::create_dir_all(store.cap_root.join("skills")).expect("skills 目录应可建");
    fs::create_dir_all(store.cap_root.join("experts")).expect("experts 目录应可建");

    let sources = [
        skill_source(&store, "par-a", "par-a"),
        skill_source(&store, "par-b", "par-b"),
    ];
    thread::scope(|scope| {
        let handles: Vec<_> = sources
            .iter()
            .map(|source| {
                scope.spawn(|| import(&request(&store, CapabilityKind::Skill, source.clone())))
            })
            .collect();
        for handle in handles {
            handle
                .join()
                .expect("导入线程不应 panic")
                .expect("并发导入应成功");
        }
    });

    let sources_json = manifest_sources(&store);
    for name in ["par-a", "par-b"] {
        let expected_origin = format!("local:{name}");
        assert_eq!(
            sources_json.get(name).and_then(Value::as_str),
            Some(expected_origin.as_str()),
            "两导入的 sources 均应按 local:<末段名> 记入 manifest：{sources_json}"
        );
        let landed = store.cap_root.join("skills").join(name).join("SKILL.md");
        assert!(landed.is_file(), "manifest 记入 {name} 时其正本必须已在位");
        assert_eq!(
            read_bytes(&landed),
            format!("---\nname: {name}\ndescription: 描述\n---\n\n正文\n").into_bytes(),
            "{name} 正本字节应完整"
        );
    }
    assert_no_token_leftovers(&store);
}
