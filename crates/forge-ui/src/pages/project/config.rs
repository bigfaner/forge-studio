//! 右栏默认态：产物目录面板（项目根目录 + 工作区 `.forge` 六项）。
//! 目录经 `forge_dirs` 注册表解析，纯路径装配，不读文件系统；只读装配，视图函数零 `Result`。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_infra::forge_dirs::{DirParams, DirSources, registry, resolve};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, div, px,
};

use crate::common::opener::FolderOpenerHandle;
use crate::theme::KPI_HOVER_SURFACE;

const PROJECT_ROOT_KEY: &str = "project.root";
const WORKSPACE_TREE_KEY: &str = "workspace.forge";

/// 树二子行的注册表键与自解释名称；行标签只取自解释名称，完整路径进 tooltip。
const WORKSPACE_TREE_KEYS: &[(&str, &str)] = &[
    ("project.docs_dir", "文档"),
    ("project.probes_dir", "验证脚本"),
    ("project.spikes_dir", "方案验证"),
    ("project.tmp_dir", "临时区"),
    ("project.worktrees_dir", "Worktree"),
    ("spec.dir", "规格"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostKind {
    Expert,
    Skill,
    Mcp,
    Hook,
}

impl HostKind {
    #[must_use]
    pub const fn category(self) -> &'static str {
        match self {
            Self::Expert => "专家",
            Self::Skill => "技能",
            Self::Mcp => "MCP 服务",
            Self::Hook => "Hook",
        }
    }
}

/// 宿主条目详情弹窗的视图模型：`row_label` 为行首列（Hook 为事件类型，其余为名称）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostItem {
    pub id: String,
    pub kind: HostKind,
    pub host: &'static str,
    pub row_label: String,
    pub name: String,
    pub desc: String,
    pub file: String,
    pub detail: String,
}

impl HostItem {
    #[must_use]
    pub fn dialog_title(&self) -> String {
        if self.kind == HostKind::Hook {
            format!("{} · {}", self.row_label, self.name)
        } else {
            self.name.clone()
        }
    }
}

/// 目录树行：表头或子行共用——key 供 opener 按钮 id，label 为行首显示文本，
/// dir 为 opener 请求的解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirRow {
    pub key: &'static str,
    pub label: String,
    pub dir: PathBuf,
}

/// 产物目录树：表头行 + 固定相对段子行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirTree {
    pub key: &'static str,
    pub label: &'static str,
    pub dir: PathBuf,
    pub children: Vec<DirRow>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectConfig {
    pub project_name: String,
    pub dirs: Vec<DirTree>,
}

#[must_use]
pub fn load_project_config(
    forge_home: &Path,
    root: &Path,
    project_key: &str,
    project_name: &str,
) -> ProjectConfig {
    ProjectConfig {
        project_name: project_name.to_owned(),
        dirs: load_dirs(forge_home, root, project_key),
    }
}

fn load_dirs(forge_home: &Path, root: &Path, project_key: &str) -> Vec<DirTree> {
    let sources = DirSources {
        forge_home: forge_home.to_path_buf(),
        workspace_root: root.to_path_buf(),
        project_root: root.to_path_buf(),
    };
    let mut params = DirParams::new();
    params.insert("slug".to_owned(), project_key.to_owned());
    let Ok(resolved) = resolve(&registry(), &sources, &params) else {
        return Vec::new();
    };
    let dir_of = |key| resolved.get(key).and_then(|entry| entry.dir.clone());

    let forge_dir = root.join(".forge");
    let children = WORKSPACE_TREE_KEYS
        .iter()
        .filter_map(|(key, name)| {
            // spec.dir 注册表口径是带 slug 的单规格落点；目录树此行指规格根。
            let dir = if *key == "spec.dir" {
                Some(forge_dir.join("specs"))
            } else {
                dir_of(key)
            }?;
            Some(DirRow {
                key,
                label: (*name).to_owned(),
                dir,
            })
        })
        .collect();
    vec![
        DirTree {
            key: PROJECT_ROOT_KEY,
            label: "项目根目录",
            dir: root.to_path_buf(),
            children: Vec::new(),
        },
        DirTree {
            key: WORKSPACE_TREE_KEY,
            label: "工作区 .forge",
            dir: forge_dir,
            children,
        },
    ]
}

/// 目录树行（表头与子行同构）：行首目录标签（左对齐、同一起始位置，过窄截断）
/// 与行尾「打开文件夹」图标按钮；完整路径进行 tooltip，不显示路径列。
fn dir_row_element(cx: &App, row: &DirRow) -> AnyElement {
    let theme = cx.theme();
    let tooltip = row.dir.display().to_string();
    div()
        .id(ElementId::Name(SharedString::from(format!(
            "cfg-dir-{}",
            row.key
        ))))
        .test_support()
        .w_full()
        .flex()
        .items_center()
        .gap(px(8.))
        .py(px(3.))
        .border_b_1()
        .border_color(theme.border)
        .text_size(px(12.))
        .aria_label(SharedString::from(format!("{}｜{}", row.label, tooltip)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(row.label.clone()),
        )
        .child(dir_open_button(row.key, &row.dir))
        .tooltip(move |window, cx| {
            Tooltip::new(SharedString::from(tooltip.clone())).build(window, cx)
        })
        .into_any_element()
}

/// 「打开文件夹」图标按钮：经组合根注入的 [`FolderOpenerHandle`] 发请求，UI 线程不执行打开命令。
fn dir_open_button(key: &str, dir: &Path) -> AnyElement {
    let id = SharedString::from(format!("cfg-dir-open-{key}"));
    let dir = dir.to_path_buf();
    Button::new(id)
        .compact()
        .icon(IconName::FolderOpen)
        .tooltip("打开文件夹")
        .accessibility_label("打开文件夹")
        .on_click(move |_, window, cx: &mut App| {
            let opener = cx
                .try_global::<FolderOpenerHandle>()
                .map(|handle| Arc::clone(&handle.0));
            if let Some(opener) = opener {
                opener(&dir, window, cx);
            }
        })
        .into_any_element()
}

/// 两棵树平铺为行序列：树一（表头 + 运行数据）、树二（表头 + 六子行）。
fn dir_tree_elements(cx: &App, trees: &[DirTree]) -> Vec<AnyElement> {
    let mut elements = Vec::new();
    for tree in trees {
        elements.push(dir_row_element(
            cx,
            &DirRow {
                key: tree.key,
                label: tree.label.to_owned(),
                dir: tree.dir.clone(),
            },
        ));
        elements.extend(tree.children.iter().map(|child| dir_row_element(cx, child)));
    }
    elements
}

/// 右栏头（工人态与默认态共用，原型 `.ins-head`）。
pub(crate) fn ins_head(cx: &App, title: impl Into<SharedString>) -> AnyElement {
    div()
        .w_full()
        .pb(px(9.))
        .mb(px(10.))
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_ellipsis()
                .whitespace_nowrap()
                .child(title.into()),
        )
        .into_any_element()
}

/// 配置盒（原型 `.ins-box`）：圆角中框、浅底、内标题行 + 右缀来源。
pub(crate) fn ins_box(
    cx: &App,
    id: &'static str,
    title: &'static str,
    head_right: Option<AnyElement>,
    body: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .id(id)
        .test_support()
        .w_full()
        .flex_col()
        .rounded(theme.radius)
        .border_1()
        .border_color(theme.border)
        .bg(gpui_kit::rgb(KPI_HOVER_SURFACE))
        .py(px(9.))
        .px(px(11.))
        .mb(px(10.))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .mb(px(6.))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.muted_foreground)
                        .child(title),
                )
                .children(head_right),
        )
        .children(body)
        .into_any_element()
}

/// 默认态整列：ins-head + 产物目录盒；config 未就绪时只渲染头部。
pub fn project_config_panel(
    cx: &App,
    project_key: &str,
    config: Option<&ProjectConfig>,
) -> AnyElement {
    let head_title = config
        .and_then(|config| (!config.project_name.is_empty()).then(|| config.project_name.clone()))
        .or_else(|| (!project_key.is_empty()).then(|| project_key.to_owned()))
        .unwrap_or_else(|| "项目配置".to_owned());
    let panel = div()
        .id("ov-cfg")
        .test_support()
        .w_full()
        .flex_col()
        .child(ins_head(cx, head_title));
    match config {
        Some(config) => panel
            .child(ins_box(
                cx,
                "ov-cfg-dirs",
                "产物目录",
                None,
                dir_tree_elements(cx, &config.dirs),
            ))
            .into_any_element(),
        None => panel.into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded(root: &Path) -> ProjectConfig {
        load_project_config(&root.join("home"), root, "slug-a", "项目名")
    }

    #[test]
    fn dirs_render_project_root_and_workspace_forge_trees() {
        let root = PathBuf::from("/nonexistent-forge-ui-config-test/project");
        let config = loaded(&root);
        assert_eq!(config.dirs.len(), 2, "项目根目录与工作区 .forge 两棵树");

        let root_tree = &config.dirs[0];
        assert_eq!(root_tree.key, PROJECT_ROOT_KEY);
        assert_eq!(root_tree.label, "项目根目录");
        assert_eq!(root_tree.dir, root);
        assert_eq!(root_tree.children, []);

        let ws_tree = &config.dirs[1];
        assert_eq!(ws_tree.key, WORKSPACE_TREE_KEY);
        assert_eq!(ws_tree.dir, root.join(".forge"));
        let labels: Vec<&str> = ws_tree
            .children
            .iter()
            .map(|child| child.label.as_str())
            .collect();
        assert_eq!(
            labels,
            ["文档", "验证脚本", "方案验证", "临时区", "Worktree", "规格"]
        );
        for child in &ws_tree.children {
            assert!(
                child.dir.starts_with(root.join(".forge")),
                "子行目录应在工作区 .forge 下，实际 {}",
                child.dir.display()
            );
        }
        let spec_row = ws_tree
            .children
            .iter()
            .find(|child| child.key == "spec.dir")
            .expect("规格行应在场");
        assert_eq!(spec_row.dir, root.join(".forge").join("specs"));
    }

    #[test]
    fn project_name_is_carried_to_panel_head() {
        let root = PathBuf::from("/nonexistent-forge-ui-config-test/project");
        assert_eq!(loaded(&root).project_name, "项目名");
    }
}
