//! Windows 隐藏属性走查（G3-05 真机取证）：SetFileAttributesW 预置隐藏条目，
//! 直调 run_import 走文件夹导入，断言落盘树与列表均无隐藏条目。
//! 属性 API 平台专有，实现体 `#[cfg(windows)]`；非 Windows 清单为空。

#[cfg(windows)]
use super::support::{capability_home, click_sidebar, page_of, scenario};
#[cfg(windows)]
use forge_ui::pages::PageId;
#[cfg(windows)]
use forge_ui::skills_page::SkillsPage;
#[cfg(windows)]
use gpui_kit::test::TestWindowExt as _;
#[cfg(windows)]
use gpui_kit::{App, ElementId, Window, px};

use crate::harness::Scenario;
#[cfg(windows)]
use crate::harness::{Step, settle_when};

#[cfg(windows)]
const HIDDEN_SKILL: &str = "hidden-walk-skill";

#[cfg(windows)]
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![scenario("import-hidden-windows", hidden_steps())]
}

#[cfg(not(windows))]
pub(super) fn scenarios() -> Vec<Scenario> {
    Vec::new()
}

#[cfg(windows)]
fn visible(window: &Window, name: &str) -> bool {
    window
        .try_find(ElementId::from(name.to_owned()))
        .is_some_and(|element| element.visible() && element.bounds().size.height > px(0.))
}

#[cfg(windows)]
fn entry_in_list(window: &Window, name: &str) -> bool {
    visible(window, &format!("skill-toggle-{name}"))
}

#[cfg(windows)]
fn set_hidden(path: &std::path::Path) {
    use std::os::windows::fs::MetadataExt as _;
    use std::process::Command;

    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;

    let literal = path.display().to_string().replace('\'', "''");
    let script = format!("(Get-Item -Force -LiteralPath '{literal}').Attributes = 'Hidden'");
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .unwrap_or_else(|e| panic!("应能启动 powershell 置隐藏属性：{e}"));
    assert!(
        output.status.success(),
        "隐藏属性应可设置：{}（{:?}）",
        path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    let attrs = std::fs::symlink_metadata(path)
        .unwrap_or_else(|e| panic!("{} 应可取属性：{e}", path.display()))
        .file_attributes();
    assert_eq!(
        attrs & FILE_ATTRIBUTE_HIDDEN,
        FILE_ATTRIBUTE_HIDDEN,
        "夹具应带 FILE_ATTRIBUTE_HIDDEN：{}",
        path.display()
    );
}

#[cfg(windows)]
fn hidden_fixture() -> Vec<Step> {
    vec![Step::Act {
        describe: "预置含 FILE_ATTRIBUTE_HIDDEN 条目的技能文件夹夹具",
        action: Box::new(|_, _, _| {
            let dir = capability_home()
                .join("import-walk-fixtures")
                .join(HIDDEN_SKILL);
            std::fs::create_dir_all(dir.join("visible_sub")).expect("创建夹具目录");
            std::fs::write(
                dir.join("SKILL.md"),
                format!(
                    "---\nname: {HIDDEN_SKILL}\ndescription: 隐藏属性走查技能\n---\n\n# 隐藏属性走查\n"
                ),
            )
            .expect("写入夹具 SKILL.md");
            std::fs::write(dir.join("visible_sub").join("note.txt"), "visible")
                .expect("写入可见条目");
            let secret = dir.join("secret-note.txt");
            std::fs::write(&secret, "hidden bytes").expect("写入隐藏文件");
            set_hidden(&secret);
            let hidden_dir = dir.join("hidden_dir");
            std::fs::create_dir_all(&hidden_dir).expect("创建隐藏目录");
            std::fs::write(hidden_dir.join("inner.md"), "hidden inner")
                .expect("写入隐藏目录内条目");
            set_hidden(&hidden_dir);
        }),
    }]
}

/// 落盘树递归清单（相对路径按组件存，不涉平台分隔符）：隐藏条目不得出现，
/// 夹具内可见条目与隐藏条目同层级缺一不可。
#[cfg(windows)]
fn rel_components(root: &std::path::Path) -> Vec<Vec<std::ffi::OsString>> {
    fn walk(
        base: &std::path::Path,
        dir: &std::path::Path,
        out: &mut Vec<Vec<std::ffi::OsString>>,
    ) {
        for entry in std::fs::read_dir(dir).expect("读落盘树目录") {
            let path = entry.expect("读目录项").path();
            let rel: Vec<std::ffi::OsString> = path
                .strip_prefix(base)
                .expect("strip 前缀")
                .components()
                .map(|component| component.as_os_str().to_owned())
                .collect();
            out.push(rel);
            if path.is_dir() {
                walk(base, &path, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

#[cfg(windows)]
fn has_entry(rel: &[std::ffi::OsString], name: &str) -> bool {
    rel.iter().any(|component| component == std::ffi::OsStr::new(name))
}

#[cfg(windows)]
fn expect_tree_without_hidden() -> Step {
    let tree = capability_home()
        .join("capabilities")
        .join("skills")
        .join(HIDDEN_SKILL);
    Step::ExpectState(Box::new(move |_: &forge_ui::Studio, window: &Window, _: &App| {
        assert!(
            entry_in_list(window, HIDDEN_SKILL),
            "列表应含导入条目 {HIDDEN_SKILL}"
        );
        let imported = forge_ui::catalog::skills();
        assert!(
            imported.iter().any(|entry| entry.name == HIDDEN_SKILL),
            "能力读面应含 {HIDDEN_SKILL}"
        );
        let paths = rel_components(&tree);
        assert!(
            paths
                .iter()
                .all(|rel| !has_entry(rel, "secret-note.txt") && !has_entry(rel, "hidden_dir")),
            "落盘树不应含隐藏条目：{paths:?}"
        );
        assert!(
            paths.contains(&vec![std::ffi::OsString::from("SKILL.md")]),
            "SKILL.md 应在场：{paths:?}"
        );
        assert!(
            paths
                .iter()
                .any(|rel| rel.len() == 2
                    && rel[0] == *"visible_sub"
                    && rel[1] == *"note.txt"),
            "可见子条目应在场（同层级对照）：{paths:?}"
        );
    }))
}

#[cfg(windows)]
fn hidden_steps() -> Vec<Step> {
    let mut steps = hidden_fixture();
    steps.extend(click_sidebar(PageId::Skills));
    steps.extend(vec![
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            assert!(
                !entry_in_list(window, HIDDEN_SKILL),
                "导入前列表不应含 {HIDDEN_SKILL}"
            );
        })),
        Step::Act {
            describe: "直调 run_import：含隐藏条目的本地技能文件夹",
            action: Box::new(|studio, _, cx| {
                let fixture = capability_home()
                    .join("import-walk-fixtures")
                    .join(HIDDEN_SKILL);
                let view = page_of(studio.read(cx), PageId::Skills);
                view.downcast::<SkillsPage>()
                    .expect("技能页视图类型不符")
                    .update(cx, |page, cx| {
                        page.run_import(
                            forge_ui::common::widgets::ImportSpec::Dir(fixture),
                            None,
                            false,
                            cx,
                        );
                    });
            }),
        },
        settle_when("隐藏夹具导入完成：busy 清、列表含新条目", |_, window, _| {
            !visible(window, "skill-import-busy") && entry_in_list(window, HIDDEN_SKILL)
        }),
        expect_tree_without_hidden(),
        Step::Snapshot("import-hidden-windows-skip"),
    ]);
    steps
}