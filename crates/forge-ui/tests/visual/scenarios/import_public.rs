//! 公网导入真机取证（G3-01/02）：真实公网地址端到端导入——技能 Git 子目录、
//! 技能 Git 仓库根、专家公网压缩包链接各一例。
//! 全部 `ignored: true`——仅 FORGE_VISUAL_ONLY 点名时执行；导入走
//! ImportRequest::system 生产路径真实 clone / 下载，场景超时经
//! FORGE_VISUAL_SETTLE_SECS 放宽以容纳公网 clone。

use super::support::{capability_home, click, click_sidebar, page_text, scenario, scroll_list};
use forge_ui::pages::PageId;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, ElementId, Keystroke, Modifiers, Window, px};

use crate::harness::{Scenario, Step, id, settle_stable, settle_when};

const SUBDIR_SKILL: &str = "oil-ux";
const SUBDIR_URL: &str = "https://github.com/oil-oil/oil-ui/tree/main/skills/oil-ux";
const REPO_SKILL: &str = "humanizer";
const REPO_URL: &str = "https://github.com/blader/humanizer";
const ARCHIVE_EXPERT: &str = "README";
const ARCHIVE_PREVIEW: &str = "ruby-function-master";
const ARCHIVE_URL: &str = "https://gitlab.com/gitlab-examples/ruby-function/-/archive/master/ruby-function-master.zip";

fn visible(window: &Window, name: &str) -> bool {
    window
        .try_find(ElementId::from(name.to_owned()))
        .is_some_and(|element| element.visible() && element.bounds().size.height > px(0.))
}

fn entry_in_list(window: &Window, prefix: &str, name: &str) -> bool {
    visible(window, &format!("{prefix}-toggle-{name}"))
}

/// URL 文本逐字符构造 Keystroke 派发（同 import_dialog）：解析式按键会把地址里的
/// `-` 当修饰键拆分，地址文本不能走 parse。
fn type_url(describe: &'static str, text: impl Fn() -> String + 'static) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, window, cx| {
            for ch in text().chars() {
                let key = Keystroke {
                    modifiers: Modifiers::default(),
                    key: ch.to_string(),
                    key_char: Some(ch.to_string()),
                };
                window.dispatch_keystroke(key, cx);
                window.refresh();
                window.draw(cx).clear(cx);
            }
        }),
    }
}

fn text_has(window: &Window, needle: &str) -> bool {
    page_text(window).contains(needle)
}

fn expect_preview(name: &'static str, shape: &'static str) -> Step {
    Step::ExpectState(Box::new(move |_: &forge_ui::Studio, window: &Window, _: &App| {
        assert!(visible(window, "import-preview-name"), "预览名称锚点应在场");
        assert!(
            visible(window, "import-preview-shape"),
            "预览来源形态锚点应在场"
        );
        assert!(text_has(window, name), "预览应含派生名 {name}");
        assert!(text_has(window, shape), "预览应含来源形态文案 {shape}");
    }))
}

fn prefix_of(kind: forge_agents::capabilities::CapabilityKind) -> &'static str {
    match kind {
        forge_agents::capabilities::CapabilityKind::Skill => "skill",
        forge_agents::capabilities::CapabilityKind::Expert => "expert",
    }
}

fn expect_listed(kind: forge_agents::capabilities::CapabilityKind, name: &'static str) -> Step {
    Step::ExpectState(Box::new(move |_: &forge_ui::Studio, _window: &Window, _: &App| {
        let imported = match kind {
            forge_agents::capabilities::CapabilityKind::Skill => forge_ui::catalog::skills(),
            forge_agents::capabilities::CapabilityKind::Expert => forge_ui::catalog::experts(),
        };
        assert!(
            imported.iter().any(|entry| entry.name == name),
            "能力读面应含公网导入条目 {name}"
        );
    }))
}

fn tree_path(kind: forge_agents::capabilities::CapabilityKind, name: &str) -> std::path::PathBuf {
    match kind {
        forge_agents::capabilities::CapabilityKind::Skill => capability_home()
            .join("capabilities")
            .join("skills")
            .join(name),
        forge_agents::capabilities::CapabilityKind::Expert => capability_home()
            .join("capabilities")
            .join("experts")
            .join(format!("{name}.md")),
    }
}

fn expect_tree(kind: forge_agents::capabilities::CapabilityKind, name: &'static str) -> Step {
    let tree = tree_path(kind, name);
    Step::ExpectState(Box::new(move |_: &forge_ui::Studio, _: &Window, _: &App| {
        assert!(tree.exists(), "公网导入落盘树应存在：{}", tree.display());
    }))
}

/// 公网 git 直连定向：本机 DNS 对 github.com 返回不可达端点（默认 clone 21s
/// 连接超时），`http.curloptResolve` 定向到可达的真实 github.com 端点——
/// 非 insteadOf 重定向，clone 仍走真实公网 TLS 至 github.com。
fn git_network_fixture() -> Step {
    Step::Act {
        describe: "预置 git 公网直连定向配置（隔离 HOME 内 .gitconfig）",
        action: Box::new(|_, _, _| {
            std::fs::write(
                capability_home().join(".gitconfig"),
                "[http \"https://github.com\"]\n\tcurloptResolve = github.com:443:140.82.121.3\n\tcurloptResolve = github.com:443:140.82.112.3\n",
            )
            .expect("写入隔离 .gitconfig");
        }),
    }
}

struct PublicCase {
    name: &'static str,
    page: PageId,
    url: &'static str,
    preview: &'static str,
    derived: &'static str,
    shape: &'static str,
    kind: forge_agents::capabilities::CapabilityKind,
    snapshots: [&'static str; 4],
}

fn public_import_scenario(case: &PublicCase) -> Scenario {
    let &PublicCase {
        name,
        page,
        url,
        preview,
        derived,
        shape,
        kind,
        snapshots,
    } = case;
    let (confirm, busy, entry, dialog_entry) = match kind {
        forge_agents::capabilities::CapabilityKind::Skill => (
            "skill-import-confirm",
            "skill-import-busy",
            "skill-import",
            "skill-import-url",
        ),
        forge_agents::capabilities::CapabilityKind::Expert => (
            "expert-import-confirm",
            "expert-import-busy",
            "expert-import",
            "expert-import-url",
        ),
    };
    let mut steps = match kind {
        forge_agents::capabilities::CapabilityKind::Skill => {
            let mut steps = vec![git_network_fixture()];
            steps.extend(click_sidebar(page));
            steps
        }
        forge_agents::capabilities::CapabilityKind::Expert => click_sidebar(page),
    };
    steps.extend(vec![
        click("页头「导入」按钮", id(entry)),
        settle_stable("导入对话框入场收敛", dialog_entry),
        type_url("键入公网地址", || url.to_owned()),
        settle_when("预览锚点出现", |_, window, _| {
            visible(window, "import-preview-name")
        }),
        expect_preview(preview, shape),
        Step::Snapshot(snapshots[0]),
        Step::ExpectState(Box::new(move |_, window, _| {
            assert!(
                !entry_in_list(window, prefix_of(kind), derived),
                "确认前列表不应含 {derived}"
            );
        })),
        Step::Snapshot(snapshots[1]),
        click(
            "确认导入（真实公网 ImportRequest::system 生产路径）",
            id(confirm),
        ),
        settle_when("导入终态收敛：busy 清", move |_, window, _| {
            !visible(window, busy)
        }),
        Step::ExpectState(Box::new(move |_, window, _| {
            let error_id = format!("{}-import-error", prefix_of(kind));
            if visible(window, &error_id) {
                let label = window
                    .find(ElementId::from(error_id))
                    .label()
                    .unwrap_or_default()
                    .to_owned();
                panic!("公网导入失败：{label}");
            }
        })),
    ]);
    if matches!(kind, forge_agents::capabilities::CapabilityKind::Expert) {
        steps.push(scroll_list("expert-list"));
        steps.push(scroll_list("expert-list"));
    }
    steps.extend(vec![
        settle_when("导入完成：读面含新条目、toast 出现", move |_, window, _| {
            let listed = match kind {
                forge_agents::capabilities::CapabilityKind::Skill => forge_ui::catalog::skills(),
                forge_agents::capabilities::CapabilityKind::Expert => forge_ui::catalog::experts(),
            };
            listed.iter().any(|entry| entry.name == derived)
                && window.try_find(ElementId::from("notification")).is_some()
        }),
        expect_listed(kind, derived),
        expect_tree(kind, derived),
        Step::Snapshot(snapshots[2]),
        Step::Snapshot(snapshots[3]),
    ]);
    let mut scenario = scenario(name, steps);
    scenario.ignored = true;
    scenario
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        public_import_scenario(&PublicCase {
            name: "import-public-git-subdir",
            page: PageId::Skills,
            url: SUBDIR_URL,
            preview: SUBDIR_SKILL,
            derived: SUBDIR_SKILL,
            shape: "Git 仓库 · 子目录",
            kind: forge_agents::capabilities::CapabilityKind::Skill,
            snapshots: [
                "public-git-subdir-dialog",
                "public-git-subdir-preview",
                "public-git-subdir-toast",
                "public-git-subdir-list",
            ],
        }),
        public_import_scenario(&PublicCase {
            name: "import-public-git-repo",
            page: PageId::Skills,
            url: REPO_URL,
            preview: REPO_SKILL,
            derived: REPO_SKILL,
            shape: "Git 仓库",
            kind: forge_agents::capabilities::CapabilityKind::Skill,
            snapshots: [
                "public-git-repo-dialog",
                "public-git-repo-preview",
                "public-git-repo-toast",
                "public-git-repo-list",
            ],
        }),
        public_import_scenario(&PublicCase {
            name: "import-public-archive-expert",
            page: PageId::Experts,
            url: ARCHIVE_URL,
            preview: ARCHIVE_PREVIEW,
            derived: ARCHIVE_EXPERT,
            shape: "压缩包链接",
            kind: forge_agents::capabilities::CapabilityKind::Expert,
            snapshots: [
                "public-archive-dialog",
                "public-archive-preview",
                "public-archive-toast",
                "public-archive-list",
            ],
        }),
    ]
}
