//! forge-ui 对 `forge_agents::install` 的引入面登记：`src/**` 里每个从 install 引入的标识符都必须在
//! `REGISTERED` 内。lint `forge-ui-no-install-mcp` 只拦 `mcp_*` 读面与视图类型，写径的放行靠这张表
//! 而非「命名不命中」；新增引入先登记到这里与 `lints/README.md` 的放行清单。

#![expect(clippy::expect_used, reason = "结构钉：扫描失败即测试失败")]

use std::fs;
use std::path::{Path, PathBuf};

const REGISTERED: &[&str] = &[
    "AssetEnv",
    "ExpertRef",
    "InstallError",
    "InstallRequest",
    "McpEnv",
    "SkillRef",
    "install_expert",
    "install_hook_entry",
    "install_mcp",
    "install_skill",
    "remove_external_expert",
    "remove_external_skill",
    "run",
    "uninstall_expert",
    "uninstall_hook_entry",
    "uninstall_mcp",
    "uninstall_skill",
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read_dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// 抽出 `forge_agents::install::{a, b as c}`、`forge_agents::install::x` 引入或引用的标识符。
fn install_idents(source: &str) -> Vec<String> {
    const PREFIX: &str = "forge_agents::install::";
    let mut idents = Vec::new();
    let mut rest = source;
    while let Some(start) = rest.find(PREFIX) {
        let after = &rest[start + PREFIX.len()..];
        if let Some(list) = after.strip_prefix('{') {
            let end = list.find('}').expect("use 列表应闭合");
            for item in list[..end].split(',') {
                let item = item.trim();
                if item.is_empty() {
                    continue;
                }
                let name = item.rsplit(" as ").next().unwrap_or(item).trim();
                idents.push(name.to_owned());
            }
            rest = &list[end + 1..];
        } else {
            let name: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            idents.push(name.clone());
            rest = &after[name.len()..];
        }
    }
    idents
}

#[test]
fn every_install_ident_in_src_is_registered() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    files.sort();
    assert!(files.len() > 10, "应扫到 forge-ui 源文件：{}", files.len());

    let mut unregistered = Vec::new();
    for file in &files {
        let source = fs::read_to_string(file).expect("read source");
        for ident in install_idents(&source) {
            if !REGISTERED.contains(&ident.as_str()) {
                unregistered.push(format!("{}: {ident}", file.display()));
            }
        }
    }
    assert!(
        unregistered.is_empty(),
        "forge-ui 新引入了未登记的 install 标识符，先登记到 REGISTERED 与 lints/README.md：\n{}",
        unregistered.join("\n")
    );
}
