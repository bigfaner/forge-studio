//! 真机取证（补齐单测假替身覆盖不到的 Windows verbatim 行为）：`cargo test -p forge-infra --test real_canonicalize -- --ignored`

use std::path::Path;

use forge_infra::ports::{Canonicalize, FsCanonicalize, SystemRunner};
use forge_infra::project_key::{ProjectKeyDeps, derive_dir_name, resolve_project_key};

const FORGE_STUDIO_ROOT: &str = r"Z:\project\dsh\forge-studio";

const EXPECTED_PROJECT_KEY: &str = "Z-project-dsh-forge-studio@02e715a6";

#[test]
#[ignore = "真机取证，仅人手工点名运行"]
fn real_canonicalize_strips_verbatim_prefix() {
    let temp = tempfile::TempDir::new().expect("创建临时目录");
    let canonical = FsCanonicalize
        .canonical(temp.path())
        .expect("真实规范化临时目录");
    let canonical_str = canonical.to_string_lossy().into_owned();
    assert!(
        !canonical_str.starts_with(r"\\?\UNC\") && !canonical_str.starts_with(r"\\?\"),
        "规范化结果不得残留 verbatim 前缀：{canonical_str}"
    );
    let deps = ProjectKeyDeps {
        canonicalize: &FsCanonicalize,
        runner: &SystemRunner,
    };
    let resolution = resolve_project_key(temp.path(), &deps).expect("临时目录项目键派生");
    let temp_str = temp.path().to_string_lossy().into_owned();
    assert_eq!(
        resolution.key,
        derive_dir_name(&temp_str),
        "派生键应等于对普通拼写路径直接派生的键"
    );
}

#[test]
#[ignore = "真机取证，仅人手工点名运行"]
fn real_project_key_for_this_checkout_matches_dsh() {
    let deps = ProjectKeyDeps {
        canonicalize: &FsCanonicalize,
        runner: &SystemRunner,
    };
    let resolution =
        resolve_project_key(Path::new(FORGE_STUDIO_ROOT), &deps).expect("主检出项目键派生");
    assert!(
        !resolution.rolled_up,
        "forge-studio 是主检出，不应经 worktree 归拢"
    );
    assert_eq!(
        resolution.key, EXPECTED_PROJECT_KEY,
        "派生键与 dsh 存量项目键不一致"
    );
}
