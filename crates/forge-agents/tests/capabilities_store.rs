//! capabilities 文件 IO 的集成测试：tempdir 真盘、逐字节读回、typed 错误码精确匹配、
//! 拒绝路径逐路径断言零落盘、原子写不留临时残留。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tempfile::tempdir;

use forge_agents::capabilities::{
    CapabilityError, CapabilityKind, EntryStatus, create_expert, create_skill, delete,
    install_custom_expert, install_custom_skill, list, read_expert, read_skill, save_expert,
    save_skill, set_enabled, status, tree_digest, uninstall_custom_expert, uninstall_custom_skill,
};
use forge_agents::install::AssetEnv;
use forge_agents::{Agent, Scope};

fn asset_env<'a>(home: &'a Path, project: &'a Path, scope: Scope) -> AssetEnv<'a> {
    AssetEnv {
        scope,
        home_root: home,
        project_root: project,
        now_utc: chrono::Utc::now(),
    }
}

fn custom_expert_source() -> &'static str {
    "---\nname: helper\ndescription: 助手\n---\n\n你是助手。\n<!-- forge-studio:expert -->\n"
}

fn must<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(e) => unreachable!("测试前置步骤失败：{e:?}"),
    }
}

fn code_of<T>(result: Result<T, CapabilityError>) -> &'static str {
    let Err(err) = result else {
        unreachable!("该操作应被拒绝");
    };
    err.code()
}

fn snapshot(home: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    walk(home, Path::new(""), &mut out);
    out
}

fn walk(dir: &Path, rel: &Path, out: &mut BTreeSet<String>) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    for entry in read {
        let entry = entry.expect("目录项应可读");
        let child = if rel.as_os_str().is_empty() {
            PathBuf::from(entry.file_name())
        } else {
            rel.join(entry.file_name())
        };
        out.insert(child.to_string_lossy().replace('\\', "/"));
        if entry.file_type().expect("文件类型应可读").is_dir() {
            walk(&entry.path(), &child, out);
        }
    }
}

fn map(files: &[(&str, Vec<u8>)]) -> BTreeMap<PathBuf, Vec<u8>> {
    files
        .iter()
        .map(|(rel, bytes)| (PathBuf::from(rel), bytes.clone()))
        .collect()
}

fn valid_skill_md(name: &str) -> Vec<u8> {
    format!("---\nname: {name}\ndescription: 描述\n---\n\n正文\n").into_bytes()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().fold(String::new(), |mut out, byte| {
        std::fmt::Write::write_fmt(&mut out, format_args!("{byte:02x}")).expect("格式化写不应失败");
        out
    })
}

fn read_json(home: &Path, file: &str) -> serde_json::Value {
    let text = fs::read_to_string(home.join("capabilities").join(file)).expect("摘要文件应可读");
    serde_json::from_str(&text).expect("JSON 应合法")
}

fn entries_of(home: &Path) -> Vec<forge_agents::capabilities::CustomEntry> {
    must(list(home)).entries
}

#[test]
fn create_then_save_then_read_returns_tree_byte_for_byte() {
    let home = must(tempdir());
    must(create_skill(home.path(), "my-skill"));

    let template = must(read_skill(home.path(), "my-skill"));
    let template_md = template
        .get(Path::new("SKILL.md"))
        .expect("模板应含 SKILL.md");
    let expected_template = "---\nname: my-skill\ndescription: \n---\n\n".as_bytes();
    assert_eq!(template_md, &expected_template);

    let files = map(&[
        ("SKILL.md", valid_skill_md("my-skill")),
        ("sub/dir/notes.md", b"notes".to_vec()),
        ("bin/asset.bin", vec![0u8, 255, 1, 254]),
    ]);
    must(save_skill(home.path(), "my-skill", &files));
    assert_eq!(must(read_skill(home.path(), "my-skill")), files);

    let entry = &entries_of(home.path())[0];
    assert_eq!(entry.kind, CapabilityKind::Skill);
    assert_eq!(entry.name, "my-skill");
    assert_eq!(entry.description, "描述");
    assert!(entry.enabled);
    let canonical = entry.canonical.clone().expect("保存后应有 canonical 摘要");
    assert_eq!(canonical, tree_digest(&files));
}

#[test]
fn skill_canonical_changes_between_saves_and_stays_idempotent() {
    let home = must(tempdir());
    must(create_skill(home.path(), "digest-skill"));
    let before = entries_of(home.path())[0].canonical.clone();

    let files = map(&[("SKILL.md", valid_skill_md("digest-skill"))]);
    must(save_skill(home.path(), "digest-skill", &files));
    let after_first = entries_of(home.path())[0].canonical.clone();
    must(save_skill(home.path(), "digest-skill", &files));
    let after_second = entries_of(home.path())[0].canonical.clone();

    assert_eq!(before, None);
    let first = after_first.expect("保存后应有摘要");
    let second = after_second.expect("保存后应有摘要");
    assert_eq!(first, second);
    assert_eq!(first, tree_digest(&files));
}

#[test]
fn expert_roundtrip_and_canonical_is_sha256_of_source() {
    let home = must(tempdir());
    must(create_expert(home.path(), "helper"));
    let source =
        "---\nname: helper\ndescription: 助手\n---\n\n你是助手。\n<!-- forge-studio:expert -->\n";
    must(save_expert(home.path(), "helper", source));
    assert_eq!(must(read_expert(home.path(), "helper")), source);

    let entry = &entries_of(home.path())[0];
    assert_eq!(entry.kind, CapabilityKind::Expert);
    assert_eq!(entry.name, "helper");
    assert_eq!(entry.description, "助手");
    assert_eq!(entry.canonical, Some(sha256_hex(source.as_bytes())));

    let digests = read_json(home.path(), "digests.json");
    assert_eq!(
        digests["experts"]["helper"]["canonical"],
        serde_json::json!(sha256_hex(source.as_bytes()))
    );
    assert_eq!(
        digests["experts"]["helper"]["agents"],
        serde_json::json!({})
    );
}

#[test]
fn disabled_entry_lists_disabled_and_delete_clears_everything() {
    let home = must(tempdir());
    must(create_expert(home.path(), "helper"));
    let source = "---\nname: helper\ndescription: 助手\n---\n\n正文\n";
    must(save_expert(home.path(), "helper", source));
    must(set_enabled(
        home.path(),
        CapabilityKind::Expert,
        "helper",
        false,
    ));
    let entries = entries_of(home.path());
    assert_eq!(entries.len(), 1);
    assert!(!entries[0].enabled);
    let manifest = read_json(home.path(), "manifest.json");
    assert_eq!(manifest["disabled_experts"], serde_json::json!(["helper"]));

    must(delete(home.path(), CapabilityKind::Expert, "helper"));
    assert_eq!(entries_of(home.path()).len(), 0);
    let Err(missing) = fs::symlink_metadata(
        home.path()
            .join("capabilities")
            .join("experts")
            .join("helper.md"),
    ) else {
        unreachable!("删除后正本文件不应存在");
    };
    assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
    let manifest = read_json(home.path(), "manifest.json");
    assert_eq!(manifest["disabled_experts"], serde_json::json!([]));
    let digests = read_json(home.path(), "digests.json");
    assert_eq!(digests["experts"], serde_json::json!({}));

    must(delete(home.path(), CapabilityKind::Expert, "helper"));
}

#[test]
fn missing_manifest_yields_no_report_and_broken_manifest_reports() {
    let home = must(tempdir());
    let listing = must(list(home.path()));
    assert_eq!(listing.entries, Vec::new());
    assert_eq!(listing.reports, Vec::<String>::new());

    let broken = must(tempdir());
    fs::create_dir_all(broken.path().join("capabilities")).expect("目录应可创建");
    fs::write(
        broken.path().join("capabilities").join("manifest.json"),
        "{ broken",
    )
    .expect("清单应可写");
    let listing = must(list(broken.path()));
    assert_eq!(listing.entries, Vec::new());
    assert_eq!(listing.reports.len(), 1);
    assert!(listing.reports[0].contains("manifest.json"));
}

#[test]
fn truncated_manifest_still_lists_custom_entries_enabled_with_report() {
    let home = must(tempdir());
    must(create_skill(home.path(), "cut-skill"));
    fs::write(
        home.path().join("capabilities").join("manifest.json"),
        "{\"disabled_skills\": [\"cut-sk",
    )
    .expect("清单应可写");
    let listing = must(list(home.path()));
    assert_eq!(listing.entries.len(), 1);
    assert!(listing.entries[0].enabled);
    assert_eq!(listing.reports.len(), 1);
}

#[test]
fn broken_digests_reports_and_canonical_is_none() {
    let home = must(tempdir());
    must(create_skill(home.path(), "digest-skill"));
    must(save_skill(
        home.path(),
        "digest-skill",
        &map(&[("SKILL.md", valid_skill_md("digest-skill"))]),
    ));
    fs::write(
        home.path().join("capabilities").join("digests.json"),
        "{\"skills\": {\"digest-skill\": {\"canonical\": \"ab",
    )
    .expect("摘要应可写");
    let listing = must(list(home.path()));
    assert_eq!(listing.entries.len(), 1);
    assert_eq!(listing.entries[0].canonical, None);
    assert_eq!(listing.reports.len(), 1);
    assert!(listing.reports[0].contains("digests.json"));
}

#[test]
fn invalid_and_duplicate_names_reject_with_exact_code_and_zero_side_effects() {
    let home = must(tempdir());
    must(create_skill(home.path(), "dup-check"));
    must(create_expert(home.path(), "dup-expert"));
    let baseline = snapshot(home.path());

    for name in ["My-Skill", "my_skill", "技能", "..", ""] {
        assert_eq!(
            code_of(create_skill(home.path(), name)),
            "ERR_CAPABILITY_NAME_INVALID"
        );
        assert_eq!(
            code_of(create_expert(home.path(), name)),
            "ERR_CAPABILITY_NAME_INVALID"
        );
    }
    assert_eq!(
        code_of(create_skill(home.path(), "grilling")),
        "ERR_CAPABILITY_NAME_DUPLICATE"
    );
    assert_eq!(
        code_of(create_expert(home.path(), "architect")),
        "ERR_CAPABILITY_NAME_DUPLICATE"
    );
    assert_eq!(
        code_of(create_skill(home.path(), "dup-check")),
        "ERR_CAPABILITY_NAME_DUPLICATE"
    );
    assert_eq!(
        code_of(create_expert(home.path(), "dup-expert")),
        "ERR_CAPABILITY_NAME_DUPLICATE"
    );
    assert_eq!(snapshot(home.path()), baseline);
}

#[test]
fn save_skill_rejects_invalid_trees_with_exact_codes_and_zero_side_effects() {
    let home = must(tempdir());
    must(create_skill(home.path(), "guarded"));
    let baseline = snapshot(home.path());

    let missing_skill_md = map(&[("README.md", b"x".to_vec())]);
    assert_eq!(
        code_of(save_skill(home.path(), "guarded", &missing_skill_md)),
        "ERR_CAPABILITY_SKILL_MD_MISSING"
    );

    let mismatched = map(&[("SKILL.md", valid_skill_md("other-name"))]);
    assert_eq!(
        code_of(save_skill(home.path(), "guarded", &mismatched)),
        "ERR_CAPABILITY_NAME_MISMATCH"
    );

    for out_of_bounds in ["../escape", "/abs", "C:\\x"] {
        let files = map(&[
            ("SKILL.md", valid_skill_md("guarded")),
            (out_of_bounds, b"x".to_vec()),
        ]);
        assert_eq!(
            code_of(save_skill(home.path(), "guarded", &files)),
            "ERR_CAPABILITY_REL_PATH_INVALID"
        );
    }

    let missing_entry = map(&[("SKILL.md", valid_skill_md("guarded"))]);
    assert_eq!(
        code_of(save_skill(home.path(), "no-such-skill", &missing_entry)),
        "ERR_CAPABILITY_NAME_MISMATCH"
    );

    assert_eq!(snapshot(home.path()), baseline);

    must(save_skill(
        home.path(),
        "guarded",
        &map(&[("SKILL.md", valid_skill_md("guarded"))]),
    ));
    assert_ne!(snapshot(home.path()), baseline);
}

#[test]
fn missing_entries_report_entry_missing() {
    let home = must(tempdir());
    assert_eq!(
        code_of(read_skill(home.path(), "no-such")),
        "ERR_CAPABILITY_ENTRY_MISSING"
    );
    assert_eq!(
        code_of(read_expert(home.path(), "no-such")),
        "ERR_CAPABILITY_ENTRY_MISSING"
    );
}

#[test]
fn expert_render_dry_run_failure_rejects_save_with_zero_side_effects() {
    let home = must(tempdir());
    let baseline = snapshot(home.path());

    let unknown_field = "---\nname: helper\ndescription: 助手\ninheritMcp: true\n---\n正文\n";
    assert_eq!(
        code_of(save_expert(home.path(), "helper", unknown_field)),
        "ERR_CAPABILITY_RENDER_FAILED"
    );
    let missing_frontmatter = "没有 frontmatter 的正文";
    assert_eq!(
        code_of(save_expert(home.path(), "helper", missing_frontmatter)),
        "ERR_CAPABILITY_RENDER_FAILED"
    );
    assert_eq!(snapshot(home.path()), baseline);
}

#[cfg(windows)]
#[test]
#[expect(
    clippy::permissions_set_readonly_false,
    reason = "测试收尾须恢复只读属性，否则 TempDir 清理在 Windows 上失败"
)]
fn readonly_target_fails_save_without_tmp_residue() {
    let home = must(tempdir());
    must(create_expert(home.path(), "locked"));
    let source = "---\nname: locked\ndescription: 助手\n---\n\n正文\n";
    must(save_expert(home.path(), "locked", source));

    let target = home
        .path()
        .join("capabilities")
        .join("experts")
        .join("locked.md");
    let mut permissions = fs::metadata(&target).expect("正本应存在").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&target, permissions).expect("只读属性应可设置");

    let result = save_expert(home.path(), "locked", source);
    let Err(err) = result else {
        unreachable!("只读目标应导致保存失败");
    };
    assert_eq!(err.code(), "ERR_CAPABILITY_IO");

    let names: Vec<String> = fs::read_dir(target.parent().expect("父目录应存在"))
        .expect("目录应可读")
        .map(|entry| {
            entry
                .expect("目录项应可读")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(names, vec!["locked.md".to_owned()]);

    let mut restore = fs::metadata(&target).expect("正本应存在").permissions();
    restore.set_readonly(false);
    fs::set_permissions(&target, restore).expect("只读属性应可清除");
}

#[test]
fn skill_tree_digest_is_stable_across_read_and_separator_shape() {
    let home = must(tempdir());
    must(create_skill(home.path(), "stable"));
    let files = map(&[
        ("SKILL.md", valid_skill_md("stable")),
        ("sub/dir/a.md", b"a".to_vec()),
        ("sub/b.md", b"b".to_vec()),
    ]);
    must(save_skill(home.path(), "stable", &files));
    let first = entries_of(home.path())[0]
        .canonical
        .clone()
        .expect("应有摘要");

    let read_back = must(read_skill(home.path(), "stable"));
    assert_eq!(tree_digest(&read_back), first);

    let mut mirrored = BTreeMap::new();
    for (rel, bytes) in &files {
        let backslash = rel.to_string_lossy().replace('/', "\\");
        mirrored.insert(PathBuf::from(backslash), bytes.clone());
    }
    assert_eq!(tree_digest(&mirrored), first);
}

fn install_custom(home: &Path, project: &Path, scope: Scope, kind: CapabilityKind) {
    let mut emit = |_: bool, _: &str| {};
    let env = asset_env(home, project, scope);
    must(match kind {
        CapabilityKind::Skill => {
            install_custom_skill(home, Agent::Codex, &env, "my-skill", &mut emit)
        }
        CapabilityKind::Expert => {
            install_custom_expert(home, Agent::Codex, &env, "helper", &mut emit)
        }
    });
}

fn uninstall_custom(home: &Path, project: &Path, scope: Scope, kind: CapabilityKind) {
    let mut emit = |_: bool, _: &str| {};
    let env = asset_env(home, project, scope);
    must(match kind {
        CapabilityKind::Skill => {
            uninstall_custom_skill(home, Agent::Codex, &env, "my-skill", &mut emit)
        }
        CapabilityKind::Expert => {
            uninstall_custom_expert(home, Agent::Codex, &env, "helper", &mut emit)
        }
    });
}

fn user_status(home: &Path, kind: CapabilityKind) -> EntryStatus {
    status(
        home,
        kind,
        if kind == CapabilityKind::Skill {
            "my-skill"
        } else {
            "helper"
        },
        Agent::Codex,
        Scope::User,
        home,
        true,
    )
    .status
}

#[test]
fn two_level_install_keeps_user_level_status_independent() {
    let home = must(tempdir());
    let project = must(tempdir());
    let agent = Agent::Codex;
    let skill_files = map(&[("SKILL.md", valid_skill_md("my-skill"))]);
    must(create_skill(home.path(), "my-skill"));
    must(save_skill(home.path(), "my-skill", &skill_files));
    must(create_expert(home.path(), "helper"));
    must(save_expert(home.path(), "helper", custom_expert_source()));

    for kind in [CapabilityKind::Skill, CapabilityKind::Expert] {
        install_custom(home.path(), project.path(), Scope::User, kind);
        install_custom(home.path(), project.path(), Scope::Project, kind);
    }

    assert_eq!(
        user_status(home.path(), CapabilityKind::Skill),
        EntryStatus::Installed
    );
    assert_eq!(
        user_status(home.path(), CapabilityKind::Expert),
        EntryStatus::Installed,
        "用户级已装状态不应受项目级安装影响"
    );

    for kind in [CapabilityKind::Skill, CapabilityKind::Expert] {
        uninstall_custom(home.path(), project.path(), Scope::Project, kind);
    }

    assert_eq!(
        user_status(home.path(), CapabilityKind::Skill),
        EntryStatus::Installed,
        "卸载项目级技能后用户级仍应显示已安装"
    );
    assert_eq!(
        user_status(home.path(), CapabilityKind::Expert),
        EntryStatus::Installed,
        "卸载项目级专家后用户级仍应显示已安装"
    );
    let project_status = status(
        home.path(),
        CapabilityKind::Skill,
        "my-skill",
        agent,
        Scope::Project,
        project.path(),
        true,
    )
    .status;
    assert_eq!(project_status, EntryStatus::Missing);

    let digests = read_json(home.path(), "digests.json");
    assert!(
        digests["skills"]["my-skill"]["projects"].is_null(),
        "项目级清空后摘要不应残留项目分表：{digests}"
    );
}

#[test]
fn legacy_digests_without_projects_field_read_as_user_level() {
    let home = must(tempdir());
    must(create_skill(home.path(), "legacy"));
    must(save_skill(
        home.path(),
        "legacy",
        &map(&[("SKILL.md", valid_skill_md("legacy"))]),
    ));

    let canonical = entries_of(home.path())[0]
        .canonical
        .clone()
        .expect("保存后应有 canonical 摘要");
    let legacy = format!(
        "{{\"skills\": {{\"legacy\": {{\"canonical\": \"{canonical}\", \"agents\": {{\"codex\": \"ab\"}}}}}}}}"
    );
    fs::write(
        home.path().join("capabilities").join("digests.json"),
        legacy,
    )
    .expect("旧格式摘要应可写");

    let entry = &entries_of(home.path())[0];
    assert_eq!(entry.canonical.as_deref(), Some(canonical.as_str()));
    assert_eq!(
        entry.agents.get("codex").map(|digest| digest.as_deref()),
        Some(Some("ab")),
        "旧文件整表应按用户级读"
    );
}
