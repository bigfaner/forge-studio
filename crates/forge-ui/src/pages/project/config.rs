//! 右栏默认态：产物目录面板（项目根目录 + 工作区 `.forge` 六项）。
//! 目录经 `forge_dirs` 注册表解析，纯路径装配，不读文件系统；只读装配，视图函数零 `Result`。

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use forge_infra::forge_dirs::{DirParams, DirSources, registry, resolve};
use forge_project::WorktreeEntry;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{IconName, Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, Window, div, px,
};

use crate::common::opener::FolderOpenerHandle;
use crate::theme::{DOT_AMBER, DOT_GREEN, DOT_RED, KPI_HOVER_SURFACE};

const WORKSPACE_TREE_KEY: &str = "workspace.forge";

/// 树二子行的注册表键与自解释名称；行标签只取自解释名称，完整路径进 tooltip。
const WORKSPACE_TREE_KEYS: &[(&str, &str)] = &[
    ("project.docs_dir", "文档 (.forge/docs)"),
    ("project.probes_dir", "探针脚本 (.forge/probes)"),
    ("project.spikes_dir", "方案验证 (.forge/spikes)"),
    ("project.tmp_dir", "临时区 (.forge/tmp)"),
    ("project.worktrees_dir", "Worktree (.forge/worktrees)"),
    ("spec.dir", "规格 (.forge/specs)"),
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
    pub exists: bool,
}

/// 产物目录树：表头行 + 固定相对段子行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirTree {
    pub key: &'static str,
    pub label: &'static str,
    pub dir: PathBuf,
    pub exists: bool,
    pub children: Vec<DirRow>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectConfig {
    pub project_name: String,
    pub project_root: PathBuf,
    pub dirs: Vec<DirTree>,
    pub worktrees: Vec<WorktreeEntry>,
}

#[must_use]
pub fn load_project_config(
    forge_home: &Path,
    root: &Path,
    project_key: &str,
    project_name: &str,
    worktrees: Vec<WorktreeEntry>,
) -> ProjectConfig {
    ProjectConfig {
        project_name: project_name.to_owned(),
        project_root: root.to_path_buf(),
        dirs: load_dirs(forge_home, root, project_key),
        worktrees,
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
            let exists = dir.exists();
            Some(DirRow {
                key,
                label: (*name).to_owned(),
                dir,
                exists,
            })
        })
        .collect();
    vec![DirTree {
        key: WORKSPACE_TREE_KEY,
        label: "项目工作区 (.forge/)",
        dir: forge_dir.clone(),
        exists: forge_dir.exists(),
        children,
    }]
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
        .children((!row.exists).then(|| {
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "cfg-dir-missing-{}",
                    row.key
                ))))
                .test_support()
                .text_size(px(11.))
                .text_color(theme.muted_foreground)
                .whitespace_nowrap()
                .child("目录尚未生成")
        }))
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
                exists: tree.exists,
            },
        ));
        elements.extend(tree.children.iter().map(|child| dir_row_element(cx, child)));
    }
    elements
}

pub type WorktreeCreateCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type WorktreeRemoveCallback = Rc<dyn Fn(WorktreeEntry, &mut Window, &mut App)>;

fn worktree_remove_button(
    idx: usize,
    wt: &WorktreeEntry,
    project_root: &Path,
    on_remove: Option<&WorktreeRemoveCallback>,
) -> Option<AnyElement> {
    if idx == 0 || Path::new(&wt.path) == project_root {
        return None;
    }
    let handler = Rc::clone(on_remove?);
    let wt_owned = wt.clone();
    let label = if wt.prunable { "清理" } else { "删除" };
    let id = SharedString::from(format!("ov-cfg-wt-remove-{idx}"));
    Some(
        Button::new(id)
            .outline()
            .small()
            .label(label)
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                handler(wt_owned.clone(), window, cx);
            })
            .into_any_element(),
    )
}

fn worktree_row_element(
    cx: &App,
    idx: usize,
    wt: &WorktreeEntry,
    project_root: &Path,
    on_remove: Option<&WorktreeRemoveCallback>,
) -> AnyElement {
    let theme = cx.theme();
    let (dot_color, status_label) = if wt.prunable {
        (DOT_RED, "已失效")
    } else if wt.dirty {
        (DOT_AMBER, "有改动")
    } else {
        (DOT_GREEN, "干净")
    };
    let branch_label = wt.branch.clone().unwrap_or_else(|| {
        if wt.head.len() >= 7 {
            format!("detached@{}", &wt.head[..7])
        } else {
            "detached".to_owned()
        }
    });
    let path_display = wt.path.clone();
    let tooltip = wt.path.clone();
    let open_dir = (!wt.prunable).then(|| PathBuf::from(&wt.path));
    let mut row = div()
        .id(ElementId::Name(SharedString::from(format!(
            "ov-cfg-wt-{idx}"
        ))))
        .test_support()
        .w_full()
        .flex_col()
        .gap(px(2.))
        .py(px(4.))
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .w(px(7.))
                                .h(px(7.))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(gpui_kit::rgb(dot_color)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(branch_label),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme.muted_foreground)
                        .whitespace_nowrap()
                        .child(status_label),
                )
                .children(worktree_remove_button(idx, wt, project_root, on_remove)),
        )
        .child(
            div()
                .pl(px(13.))
                .text_size(px(11.))
                .text_color(theme.muted_foreground)
                .text_ellipsis()
                .whitespace_nowrap()
                .child(path_display),
        )
        .tooltip(move |window, cx| {
            Tooltip::new(SharedString::from(tooltip.clone())).build(window, cx)
        });
    if let Some(dir) = open_dir {
        row = row
            .cursor_pointer()
            .on_click(move |_, window, cx: &mut App| {
                let opener = cx
                    .try_global::<FolderOpenerHandle>()
                    .map(|handle| Arc::clone(&handle.0));
                if let Some(opener) = opener {
                    opener(&dir, window, cx);
                }
            });
    }
    row.into_any_element()
}

fn worktree_elements(
    cx: &App,
    worktrees: &[WorktreeEntry],
    project_root: &Path,
    on_remove: Option<&WorktreeRemoveCallback>,
) -> Vec<AnyElement> {
    if worktrees.is_empty() {
        return vec![
            div()
                .text_size(px(12.))
                .text_color(cx.theme().muted_foreground)
                .child("暂无 Worktree")
                .into_any_element(),
        ];
    }
    worktrees
        .iter()
        .enumerate()
        .map(|(idx, wt)| worktree_row_element(cx, idx, wt, project_root, on_remove))
        .collect()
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

#[derive(Clone, Default)]
pub struct WorktreeActions {
    pub on_create: Option<WorktreeCreateCallback>,
    pub on_remove: Option<WorktreeRemoveCallback>,
}

impl std::fmt::Debug for WorktreeActions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorktreeActions")
            .field("has_create", &self.on_create.is_some())
            .field("has_remove", &self.on_remove.is_some())
            .finish()
    }
}

/// 默认态整列：ins-head + 产物目录盒；config 未就绪时只渲染头部。
pub fn project_config_panel(
    cx: &App,
    project_key: &str,
    config: Option<&ProjectConfig>,
) -> AnyElement {
    project_config_panel_with_actions(cx, project_key, config, &WorktreeActions::default())
}

pub fn project_config_panel_with_actions(
    cx: &App,
    project_key: &str,
    config: Option<&ProjectConfig>,
    actions: &WorktreeActions,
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
        Some(config) => {
            let mut wt_head = h_flex().items_center().gap(px(6.)).child(
                div()
                    .text_size(px(11.))
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{} 个", config.worktrees.len())),
            );
            if let Some(on_create) = &actions.on_create {
                let on_create = Rc::clone(on_create);
                wt_head = wt_head.child(
                    Button::new("ov-cfg-wt-new")
                        .outline()
                        .small()
                        .label("新建")
                        .on_click(move |_, window, cx| {
                            on_create(window, cx);
                        }),
                );
            }
            panel
                .child(ins_box(
                    cx,
                    "ov-cfg-worktrees",
                    "Worktree",
                    Some(wt_head.into_any_element()),
                    worktree_elements(
                        cx,
                        &config.worktrees,
                        &config.project_root,
                        actions.on_remove.as_ref(),
                    ),
                ))
                .child(ins_box(
                    cx,
                    "ov-cfg-dirs",
                    "产物目录",
                    None,
                    dir_tree_elements(cx, &config.dirs),
                ))
                .into_any_element()
        }
        None => panel.into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded(root: &Path) -> ProjectConfig {
        load_project_config(&root.join("home"), root, "slug-a", "项目名", Vec::new())
    }

    #[test]
    fn dirs_render_workspace_forge_tree_without_duplicate_project_root() {
        let root = PathBuf::from("/nonexistent-forge-ui-config-test/project");
        let config = loaded(&root);
        assert_eq!(config.project_root, root);
        assert_eq!(config.dirs.len(), 1, "右栏仅保留工作区 .forge 一棵树");

        let ws_tree = &config.dirs[0];
        assert_eq!(ws_tree.key, WORKSPACE_TREE_KEY);
        assert_eq!(ws_tree.dir, root.join(".forge"));
        let labels: Vec<&str> = ws_tree
            .children
            .iter()
            .map(|child| child.label.as_str())
            .collect();
        assert_eq!(
            labels,
            [
                "文档 (.forge/docs)",
                "探针脚本 (.forge/probes)",
                "方案验证 (.forge/spikes)",
                "临时区 (.forge/tmp)",
                "Worktree (.forge/worktrees)",
                "规格 (.forge/specs)"
            ]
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

    #[test]
    fn dir_exists_flag_tracks_disk_presence() {
        let temp = tempfile::tempdir().expect("临时目录");
        let root = temp.path();
        std::fs::create_dir_all(root.join(".forge").join("docs")).expect("建 docs 目录");
        let config = load_project_config(&root.join("home"), root, "slug-a", "项目名", Vec::new());

        assert_eq!(config.project_root, root);
        assert!(config.dirs[0].exists, ".forge 根目录存在");
        let docs = config.dirs[0]
            .children
            .iter()
            .find(|c| c.key == "project.docs_dir")
            .expect("docs 行应在场");
        assert!(docs.exists, "已建 docs 目录应标 exists=true");
        let probes = config.dirs[0]
            .children
            .iter()
            .find(|c| c.key == "project.probes_dir")
            .expect("probes 行应在场");
        assert!(!probes.exists, "未建 probes 目录应标 exists=false");
    }

    #[test]
    fn worktrees_are_preserved_in_project_config() {
        let root = PathBuf::from("/nonexistent-forge-ui-config-test/project");
        let wts = vec![
            WorktreeEntry {
                path: "/repo".to_owned(),
                head: "1111111111111111111111111111111111111111".to_owned(),
                branch: Some("main".to_owned()),
                dirty: false,
                prunable: false,
            },
            WorktreeEntry {
                path: "/repo/.forge/worktrees/feat".to_owned(),
                head: "2222222222222222222222222222222222222222".to_owned(),
                branch: Some("feat".to_owned()),
                dirty: true,
                prunable: false,
            },
        ];
        let config =
            load_project_config(&root.join("home"), &root, "slug-a", "项目名", wts.clone());
        assert_eq!(config.worktrees, wts);
    }

    #[gpui_kit::test]
    fn panel_renders_worktree_card_and_missing_dir_hint(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{Render, Window, test::TestWindowExt as _};

        struct Harness(ProjectConfig);
        impl Render for Harness {
            fn render(
                &mut self,
                _window: &mut Window,
                cx: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                project_config_panel(cx, "slug-a", Some(&self.0))
            }
        }

        let temp = tempfile::tempdir().expect("临时目录");
        let root = temp.path();
        std::fs::create_dir_all(root.join(".forge").join("docs")).expect("建 docs 目录");
        let wts = vec![
            WorktreeEntry {
                path: root.display().to_string(),
                head: "1111111111111111111111111111111111111111".to_owned(),
                branch: Some("main".to_owned()),
                dirty: false,
                prunable: false,
            },
            WorktreeEntry {
                path: root.join(".forge/worktrees/feat").display().to_string(),
                head: "2222222222222222222222222222222222222222".to_owned(),
                branch: Some("feat".to_owned()),
                dirty: true,
                prunable: false,
            },
            WorktreeEntry {
                path: root.join(".forge/worktrees/gone").display().to_string(),
                head: "3333333333333333333333333333333333333333".to_owned(),
                branch: Some("gone".to_owned()),
                dirty: false,
                prunable: true,
            },
        ];
        let config = load_project_config(&root.join("home"), root, "slug-a", "项目名", wts);
        cx.update(gpui_kit::component::init);
        let (_, window) = cx.add_window_view(|_, _| Harness(config));
        window.update(|window, cx| {
            window.render_frame(cx);
            for id in [
                "ov-cfg-worktrees",
                "ov-cfg-wt-0",
                "ov-cfg-wt-1",
                "ov-cfg-wt-2",
                "cfg-dir-project.probes_dir",
                "cfg-dir-missing-project.probes_dir",
            ] {
                let handle = window
                    .try_find(ElementId::from(id))
                    .unwrap_or_else(|| panic!("元素 {id} 应在场"));
                assert!(handle.visible(), "元素 {id} 应可见");
            }
            assert_eq!(
                window
                    .try_find(ElementId::from("cfg-dir-missing-project.docs_dir"))
                    .map(|h| h.visible()),
                None,
                "已存在目录行不应渲染「目录尚未生成」"
            );
        });
    }
}
