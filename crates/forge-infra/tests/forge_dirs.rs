//! 目录键注册表契约测试：十二键、描述文本逐字一致、解析规则与缺参形态。

use std::collections::BTreeMap;
use std::error::Error;
use std::path::PathBuf;

use forge_infra::forge_dirs::{DirError, DirParams, DirSources, registry, resolve};

fn sources() -> DirSources {
    DirSources {
        forge_home: PathBuf::from(r"X:\forge-home"),
        workspace_root: PathBuf::from(r"Z:\project\demo"),
        project_root: PathBuf::from(r"Z:\project\demo"),
    }
}

fn empty_params() -> DirParams {
    BTreeMap::new()
}

#[test]
fn registry_holds_exactly_twelve_keys_in_order() {
    let keys: Vec<&str> = registry().iter().map(|e| e.key).collect();
    assert_eq!(
        keys,
        vec![
            "forge.home",
            "capabilities.home",
            "project.runtime_dir",
            "project.docs_dir",
            "project.probes_dir",
            "project.spikes_dir",
            "project.tmp_dir",
            "project.worktrees_dir",
            "spec.dir",
            "spec.dossier_dir",
            "task_loop.runtime_dir",
            "task_loop.task_dir",
        ]
    );
}

#[test]
fn descriptions_are_verbatim_with_reference() {
    let registry = registry();
    let description_of = |key: &str| -> &'static str {
        registry
            .iter()
            .find(|e| e.key == key)
            .map_or("", |e| e.description)
    };
    assert_eq!(description_of("forge.home"), "forge 根");
    assert_eq!(
        description_of("capabilities.home"),
        "自定义技能与专家正本根目录（capabilities/，含 skills/、experts/、manifest.json、digests.json）"
    );
    assert_eq!(
        description_of("project.runtime_dir"),
        "项目运行时产物根目录"
    );
    assert_eq!(description_of("project.docs_dir"), "文档位置");
    assert_eq!(
        description_of("project.probes_dir"),
        "探针目录（一次性验证脚本与取证产物；先检索知识库已有结论再探索，探索只读求证、不改产品代码；适用：复现缺陷、判别根因、核验外部或官方机械的承重假设、走查取证，回答「事实是什么」；按 <bugId>（缺陷链）或 <主题> 分子目录；顶层须有 .md 结论文件——验证了什么、怎么验、结论、证据引用；不入 git；需长期保留的结论经 learn 技能进知识库）"
    );
    assert_eq!(
        description_of("project.spikes_dir"),
        "Spike 目录（方案级不确定时的探索验证结论与脚本；适用：对接外部系统、引入第三方库或新机制之前，回答「可不可行、什么形态、代价多大」；按 <主题> 分子目录；须有 README.md——问题、结论（可行 / 不可行 / 条件可行）、关键取舍、证据，脚本仅作佐证；不入 git；需长期保留的结论经 learn 技能进知识库）"
    );
    assert_eq!(description_of("project.tmp_dir"), "工作区临时区");
    assert_eq!(description_of("project.worktrees_dir"), "Worktree根目录");
    assert_eq!(description_of("spec.dir"), "规格目录");
    assert_eq!(description_of("spec.dossier_dir"), "任务卷宗目录");
    assert_eq!(
        description_of("task_loop.runtime_dir"),
        "任务循环运行时数据根（dispatch 派发日志与各任务目录在此）"
    );
    assert_eq!(
        description_of("task_loop.task_dir"),
        "任务循环任务目录（resume.md 进度文件与证据产物在此）"
    );
}

#[test]
fn paramless_keys_resolve_to_expected_paths() -> Result<(), Box<dyn Error>> {
    let dirs = resolve(&registry(), &sources(), &empty_params())?;
    let dir_of = |key: &str| -> PathBuf {
        dirs.get(key)
            .and_then(|d| d.dir.clone())
            .unwrap_or_else(|| PathBuf::from("<missing>"))
    };
    assert_eq!(dir_of("forge.home"), PathBuf::from(r"X:\forge-home"));
    assert_eq!(
        dir_of("capabilities.home"),
        PathBuf::from(r"X:\forge-home").join("capabilities")
    );
    assert_eq!(
        dir_of("project.runtime_dir"),
        PathBuf::from(r"X:\forge-home")
            .join("projects")
            .join("Z-project-demo@fd13f7e6")
    );
    assert_eq!(
        dir_of("project.docs_dir"),
        PathBuf::from(r"Z:\project\demo")
            .join(".forge")
            .join("docs")
    );
    assert_eq!(
        dir_of("project.probes_dir"),
        PathBuf::from(r"Z:\project\demo")
            .join(".forge")
            .join("probes")
    );
    assert_eq!(
        dir_of("project.spikes_dir"),
        PathBuf::from(r"Z:\project\demo")
            .join(".forge")
            .join("spikes")
    );
    assert_eq!(
        dir_of("project.tmp_dir"),
        PathBuf::from(r"Z:\project\demo").join(".forge").join("tmp")
    );
    assert_eq!(
        dir_of("project.worktrees_dir"),
        PathBuf::from(r"Z:\project\demo")
            .join(".forge")
            .join("worktrees")
    );
    assert_eq!(
        dir_of("task_loop.runtime_dir"),
        PathBuf::from(r"X:\forge-home")
            .join("projects")
            .join("Z-project-demo@fd13f7e6")
            .join("task-dispatch")
    );
    Ok(())
}

#[test]
fn parameterized_keys_resolve_with_params() -> Result<(), Box<dyn Error>> {
    let mut params = empty_params();
    params.insert("slug".to_owned(), "demo-spec".to_owned());
    params.insert("localId".to_owned(), "3".to_owned());
    let dirs = resolve(&registry(), &sources(), &params)?;
    let spec_dir = dirs.get("spec.dir").and_then(|d| d.dir.clone());
    assert_eq!(
        spec_dir,
        Some(
            PathBuf::from(r"Z:\project\demo")
                .join(".forge")
                .join("specs")
                .join("demo-spec")
        )
    );
    let dossier = dirs.get("spec.dossier_dir").and_then(|d| d.dir.clone());
    assert_eq!(
        dossier,
        Some(
            spec_dir
                .unwrap_or_else(|| PathBuf::from("<missing>"))
                .join("issues")
                .join("3")
        )
    );
    let task_dir = dirs.get("task_loop.task_dir").and_then(|d| d.dir.clone());
    assert_eq!(
        task_dir,
        Some(
            PathBuf::from(r"X:\forge-home")
                .join("projects")
                .join("Z-project-demo@fd13f7e6")
                .join("task-dispatch")
                .join("demo-spec")
                .join("3")
        )
    );

    let mut other_params = empty_params();
    other_params.insert("slug".to_owned(), "other-spec".to_owned());
    other_params.insert("localId".to_owned(), "3".to_owned());
    let other_dirs = resolve(&registry(), &sources(), &other_params)?;
    let other_task_dir = other_dirs
        .get("task_loop.task_dir")
        .and_then(|d| d.dir.clone());
    assert_eq!(
        other_task_dir,
        Some(
            PathBuf::from(r"X:\forge-home")
                .join("projects")
                .join("Z-project-demo@fd13f7e6")
                .join("task-dispatch")
                .join("other-spec")
                .join("3")
        )
    );
    assert_ne!(task_dir, other_task_dir);
    Ok(())
}

#[test]
fn missing_params_leave_dir_empty_but_not_erroneous() -> Result<(), Box<dyn Error>> {
    let dirs = resolve(&registry(), &sources(), &empty_params())?;
    let spec_dir = dirs.get("spec.dir").ok_or("spec.dir 行缺失")?;
    assert!(spec_dir.dir.is_none(), "缺 slug 的带参键 dir 应为空");
    assert_eq!(spec_dir.params, vec!["slug"]);
    let dossier = dirs.get("spec.dossier_dir").ok_or("卷宗行缺失")?;
    assert!(dossier.dir.is_none());
    assert_eq!(dossier.params, vec!["slug", "localId"]);
    let task_dir = dirs
        .get("task_loop.task_dir")
        .ok_or("task_loop.task_dir 行缺失")?;
    assert!(task_dir.dir.is_none());
    assert_eq!(task_dir.params, vec!["slug", "localId"]);

    let mut only_local_id = empty_params();
    only_local_id.insert("localId".to_owned(), "fix-2".to_owned());
    let partial = resolve(&registry(), &sources(), &only_local_id)?;
    assert!(
        partial
            .get("task_loop.task_dir")
            .ok_or("task_loop.task_dir 行缺失")?
            .dir
            .is_none()
    );
    Ok(())
}

#[test]
fn unknown_key_error_carries_valid_keys() {
    let registry = registry();
    let valid: Vec<String> = registry.iter().map(|e| e.key.to_owned()).collect();
    let err = DirError::UnknownKey {
        key: "bogus.key".to_owned(),
        valid: valid.clone(),
    };
    assert_eq!(err.code(), "ERR_DIR_PATH_INVALID");
    assert!(err.to_string().contains("bogus.key"));
    assert_eq!(valid.len(), 12);
}

#[test]
fn capabilities_home_without_forged_home_dep_is_unresolved_dep() {
    let entry = registry()
        .into_iter()
        .find(|e| e.key == "capabilities.home")
        .expect("capabilities.home 条目应存在");
    let resolved = BTreeMap::new();
    let err = entry
        .resolve(&sources(), &resolved, &empty_params())
        .expect_err("缺 forge.home 解析应失败");
    assert!(
        matches!(err, DirError::UnresolvedDep { key: "capabilities.home", ref dep } if dep == "forge.home")
    );
    assert_eq!(err.code(), "ERR_DIR_PATH_INVALID");
}

#[test]
fn missing_param_error_carries_code() {
    let err = DirError::MissingParam {
        key: "spec.dir",
        param: "slug",
    };
    assert_eq!(err.code(), "ERR_DIR_PATH_INVALID");
    assert!(err.to_string().contains("slug"));
}
