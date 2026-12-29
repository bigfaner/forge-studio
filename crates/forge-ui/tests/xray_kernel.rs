//! 透视读面装配集成测（studio-roadmap-xray 1.1）：真实临时库 + 生产写径造数
//! （create_roadmap / create_milestone（ac_json 含 address）/ create_spec /
//! transition_*）+ `SqliteStudioReader` 直调装配，断言计数、模块 AC 字段往返、
//! 降级 / 增强两种边集与 Spec AC → 任务卡连线。全真实模块，无替身。

#![expect(
    clippy::expect_used,
    reason = "集成测试夹具与断言：expect 失败即测试失败"
)]

#[path = "visual/fixtures.rs"]
mod fixtures;
#[path = "support/project_seed.rs"]
pub mod project_seed;
#[path = "support/mod.rs"]
pub mod support;

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, TimeZone, Utc};
use fixtures::{FIX_PROJECT_KEY, FixtureEnv};
use forge_dispatch::studio_read::{SpecXray, SqliteStudioReader, TaskXray};
use forge_infra::ports::Clock;
use forge_spec::machines::SpecStatus;
use forge_spec::milestone::{AcEntryInput, CreateMilestoneInput};
use forge_spec::roadmap::{AcEntryInput as ProductAcEntry, CreateRoadmapInput};
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_spec::{MilestoneRow, RoadmapRow};
use forge_task::add::{AddTaskInput, add_task};
use forge_ui::SharedReader;
use forge_ui::common::highlight::{NodeClass, highlight};
use forge_ui::pages::project::milestone_data::{load_milestone_view, module_ac_node, spec_node};
use forge_ui::pages::project::xray_data::{
    AlignedAcFace, XrayGraph, load_xray_graph, milestone_ac_rows, milestone_card, module_ac_row,
    product_ac_row, product_ac_rows, roadmap_card, spec_ac_row, spec_ac_rows, spec_card,
    task_ac_rows, task_card,
};
use support::RecordingReader;

const ROADMAP_SLUG: &str = "fx-xray-roadmap";
const SPEC_ENHANCED: &str = "fx-xray-a";
const SPEC_DEGRADED: &str = "fx-xray-b";
const SPEC_UNADDRESSED: &str = "fx-xray-unaddressed";

struct FixedClock(DateTime<Utc>);

impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        self.0
    }
}

fn fx_now() -> FixedClock {
    FixedClock(
        Utc.with_ymd_and_hms(2026, 1, 15, 8, 0, 0)
            .single()
            .expect("固定时刻非法"),
    )
}

struct Built {
    env: FixtureEnv,
    enhanced_milestone_id: String,
    degraded_milestone_id: String,
}

/// 夹具：1 路线图（2 产品 AC）+ 增强里程碑（模块 AC 承接 R-AC1）+ 降级里程碑
/// （ac_json 空）+ 两份挂接 Spec + 一张对齐 Spec AC 判据的任务卡。
fn fixture() -> Built {
    let env = FixtureEnv::create();
    let specs = env.specs();
    let now = fx_now();

    let roadmap = create_roadmap(specs, now.now());
    let enhanced = create_milestone(
        specs,
        &roadmap.id,
        "增强里程碑",
        "M-AC1",
        "模块判据一",
        Some("R-AC1"),
    );
    let degraded = create_milestone(specs, &roadmap.id, "降级里程碑", "", "", None);
    create_spec(&env, SPEC_ENHANCED, &enhanced.id, "模块判据一", now.now());
    create_spec(&env, SPEC_DEGRADED, &degraded.id, "降级判据", now.now());
    transition_spec(&env, SPEC_ENHANCED, now.now());
    add_aligned_task(&env, &now);

    Built {
        env,
        enhanced_milestone_id: enhanced.id,
        degraded_milestone_id: degraded.id,
    }
}

fn create_roadmap(specs: &SpecService, now: DateTime<Utc>) -> RoadmapRow {
    specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: FIX_PROJECT_KEY.to_owned(),
                slug: ROADMAP_SLUG.to_owned(),
                title: "透视夹具路线图".to_owned(),
                brief: None,
                ac_entries: Some(vec![
                    ProductAcEntry {
                        id: Some("R-AC1".to_owned()),
                        criterion: "产品判据一".to_owned(),
                        address: None,
                    },
                    ProductAcEntry {
                        id: Some("R-AC2".to_owned()),
                        criterion: "产品判据二".to_owned(),
                        address: None,
                    },
                ]),
            },
            now,
        )
        .expect("夹具建路线图失败")
}

fn create_milestone(
    specs: &SpecService,
    roadmap_id: &str,
    title: &str,
    ac_id: &str,
    criterion: &str,
    address: Option<&str>,
) -> MilestoneRow {
    let ac_entries = if ac_id.is_empty() {
        Some(Vec::new())
    } else {
        Some(vec![AcEntryInput {
            id: Some(ac_id.to_owned()),
            criterion: criterion.to_owned(),
            address: address.map(str::to_owned),
        }])
    };
    specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap_id.to_owned(),
                title: title.to_owned(),
                brief: None,
                ac_entries,
            },
            fx_now().now(),
        )
        .expect("夹具建里程碑失败")
}

fn create_spec(
    env: &FixtureEnv,
    slug: &str,
    milestone_id: &str,
    criterion: &str,
    now: DateTime<Utc>,
) {
    env.specs()
        .create_spec(
            &CreateSpecInput {
                project_key: FIX_PROJECT_KEY.to_owned(),
                slug: slug.to_owned(),
                title: format!("透视规格 {slug}"),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec![criterion.to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: Some(milestone_id.to_owned()),
            },
            &env.writer(),
            now,
        )
        .expect("夹具建 spec 失败");
}

fn transition_spec(env: &FixtureEnv, slug: &str, now: DateTime<Utc>) {
    env.specs()
        .transition_spec(
            &TransitionSpecInput {
                project_key: FIX_PROJECT_KEY.to_owned(),
                slug: slug.to_owned(),
                to: SpecStatus::AwaitingApproval,
                note: None,
                actor: TransitionActor::PluginTool,
            },
            &env.writer(),
            now,
        )
        .expect("夹具流转 spec 失败");
}

fn add_aligned_task(env: &FixtureEnv, clock: &dyn Clock) {
    let shared = env.specs().shared_conn();
    let guard = shared.lock().expect("夹具连接锁中毒");
    add_task(
        &guard,
        clock,
        &AddTaskInput {
            project_key: FIX_PROJECT_KEY,
            slug: SPEC_ENHANCED,
            title: "透视夹具任务",
            brief: None,
            acceptance_criteria_json: Some(r#"["模块判据一"]"#),
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: None,
            block_source: false,
        },
    )
    .expect("夹具建任务卡失败");
}

fn reader_of(built: &Built) -> SharedReader {
    Arc::new(SqliteStudioReader::new(
        built
            .env
            .root
            .path()
            .join("db")
            .join("forge")
            .join("forge.db"),
    ))
}

fn load(built: &Built) -> XrayGraph {
    load_xray_graph(&reader_of(built), ROADMAP_SLUG).expect("透视装配成功")
}

/// `Edge` 无 `PartialEq`，按端点断言在边集；来源状态由装配口径单测覆盖。
fn has_edge(graph: &XrayGraph, from: u64, to: u64) -> bool {
    graph
        .edges
        .iter()
        .any(|edge| edge.from == from && edge.to == to)
}

#[test]
fn counts_match_vec_lengths_with_one_read_call() {
    let built = fixture();
    let counting = RecordingReader::new(reader_of(&built));
    let graph = load_xray_graph(&counting.shared(), ROADMAP_SLUG).expect("透视装配成功");

    assert_eq!(
        counting.count(RecordingReader::ROADMAP_XRAY),
        1,
        "透视装配必须经 roadmap_xray 一次调用"
    );
    assert_eq!(counting.distinct_keys(RecordingReader::ROADMAP_XRAY), 1);
    let data = &graph.data;
    assert_eq!(data.counts.product_acs, 2);
    assert_eq!(
        u64::try_from(data.roadmap.product_acs.len()).expect("计数合法"),
        data.counts.product_acs
    );
    assert_eq!(data.counts.milestones, 2);
    assert_eq!(
        u64::try_from(data.milestones.len()).expect("计数合法"),
        data.counts.milestones
    );
    assert_eq!(data.counts.specs, 2);
    assert_eq!(
        u64::try_from(data.specs.len()).expect("计数合法"),
        data.counts.specs
    );
    assert_eq!(data.counts.tasks, 1);
    assert_eq!(
        u64::try_from(data.tasks.len()).expect("计数合法"),
        data.counts.tasks
    );
}

#[test]
fn module_ac_fields_roundtrip_with_spec_slugs() {
    let built = fixture();
    let graph = load(&built);

    let enhanced = &graph.data.milestones[0];
    assert_eq!(enhanced.module_acs.len(), 1);
    let module = &enhanced.module_acs[0];
    assert_eq!(module.id, "M-AC1");
    assert_eq!(module.text, "模块判据一");
    assert_eq!(module.address, "R-AC1");
    assert!(!module.met, "夹具无结算，模块 AC 未达标");
    assert_eq!(module.spec_slugs, vec![SPEC_ENHANCED.to_owned()]);

    let degraded = &graph.data.milestones[1];
    assert!(
        degraded.module_acs.is_empty(),
        "ac_json 为空的里程碑 module_acs 为空"
    );
}

#[test]
fn empty_module_acs_yield_degraded_edges_instead_of_enhanced() {
    let built = fixture();
    let graph = load(&built);

    // 降级路径：全部产品 AC 行 → 降级里程碑卡（列内第 2 张卡）。
    let degraded_card = milestone_card(1);
    for index in 0..2 {
        assert!(
            has_edge(&graph, product_ac_row(index), degraded_card),
            "产品 AC 行 {index} 应有降级边到降级里程碑卡"
        );
    }

    // 增强路径在位：R-AC1 → 模块 AC 行 → 挂接 Spec 卡。
    assert!(has_edge(&graph, product_ac_row(0), module_ac_row(0, 0)));
    assert!(has_edge(&graph, module_ac_row(0, 0), spec_card(0)));

    // 降级里程碑不产增强边：不存在指向其模块 AC 行位的边。
    assert!(
        graph
            .edges
            .iter()
            .all(|edge| edge.to != module_ac_row(1, 0)),
        "降级里程碑不得产出增强边"
    );

    // 降级第二段边：降级里程碑卡 → 其下属 Spec 卡。
    let degraded_spec_index = graph
        .data
        .specs
        .iter()
        .position(|spec| spec.slug == SPEC_DEGRADED)
        .expect("降级 Spec 在读模型返回体中");
    assert_eq!(
        graph.data.specs[degraded_spec_index]
            .milestone_id
            .as_deref(),
        Some(built.degraded_milestone_id.as_str()),
        "Spec 行里程碑归属往返"
    );
    assert!(
        has_edge(&graph, degraded_card, spec_card(degraded_spec_index)),
        "降级里程碑卡应有降级边到其下属 Spec 卡"
    );
}

/// 模块 AC 存在但 ac_json 未写 address（真实库 dsh-forge-lite 形态）：增强路径解析
/// 不出承接的产品 AC 行，必须退回卡级降级边，Roadmap 列与 Milestone 列不得断开。
#[test]
fn module_acs_without_address_keep_roadmap_connected() {
    let env = FixtureEnv::create();
    let now = fx_now();
    let roadmap = create_roadmap(env.specs(), now.now());
    let milestone = create_milestone(
        env.specs(),
        &roadmap.id,
        "未承接里程碑",
        "M-AC9",
        "模块判据九",
        None,
    );
    create_spec(
        &env,
        SPEC_UNADDRESSED,
        &milestone.id,
        "模块判据九",
        now.now(),
    );
    let built = Built {
        env,
        enhanced_milestone_id: milestone.id.clone(),
        degraded_milestone_id: milestone.id,
    };
    let graph = load(&built);

    for index in 0..2 {
        assert!(
            has_edge(&graph, product_ac_row(index), milestone_card(0)),
            "模块 AC 未声明 address 时产品 AC 行 {index} 应有卡级降级边到里程碑卡"
        );
    }
    assert!(
        has_edge(&graph, module_ac_row(0, 0), spec_card(0)),
        "模块 AC 行 → Spec 卡的增强边不因缺 address 丢失"
    );
}

#[test]
fn spec_ac_rows_link_to_aligned_task_cards() {
    let built = fixture();
    let graph = load(&built);

    let task = &graph.data.tasks[0];
    assert_eq!(task.slug, SPEC_ENHANCED);
    assert_eq!(task.ac_ids.len(), 1, "任务判据对齐到 Spec AC");

    assert!(
        has_edge(&graph, spec_ac_row(0, 0), task_card(0)),
        "Spec AC 行 → 任务卡连线在边集中"
    );
    assert!(graph.edges.iter().all(|edge| edge.to != task_card(0) || {
        // 任务卡唯一入边来自其命中 Spec 的 AC 行
        edge.from == spec_ac_row(0, 0)
    }));
}

#[test]
fn kinship_derives_row_to_card_parent_chain() {
    let built = fixture();
    let graph = load(&built);

    // 悬浮里程碑卡：卡内模块 AC 行同亮（行 → 卡父链的子向）。
    let out = highlight(&graph.edges, Some(milestone_card(0)), &graph.kinship);
    assert_eq!(out.node_state[&module_ac_row(0, 0)], NodeClass::Hl);

    // 悬浮模块 AC 行：所属里程碑卡亮（亲缘只向上）。
    let out = highlight(&graph.edges, Some(module_ac_row(0, 0)), &graph.kinship);
    assert_eq!(out.node_state[&milestone_card(0)], NodeClass::Hl);

    // 悬浮 Spec 卡：卡内 Spec AC 行同亮。
    let out = highlight(&graph.edges, Some(spec_card(0)), &graph.kinship);
    assert_eq!(out.node_state[&spec_ac_row(0, 0)], NodeClass::Hl);

    // 悬浮产品 AC 行：路线图卡亮。
    let out = highlight(&graph.edges, Some(product_ac_row(0)), &graph.kinship);
    assert_eq!(out.node_state[&roadmap_card()], NodeClass::Hl);
}

fn load_milestone(built: &Built) -> forge_ui::pages::project::milestone_data::MilestoneBundle {
    load_milestone_view(&reader_of(built), &built.enhanced_milestone_id)
        .expect("里程碑视图装配成功")
}

#[test]
fn milestone_head_counts_match_module_acs_with_one_read_call() {
    let built = fixture();
    let counting = RecordingReader::new(reader_of(&built));
    let bundle =
        load_milestone_view(&counting.shared(), &built.enhanced_milestone_id).expect("装配成功");

    assert_eq!(
        counting.count(RecordingReader::MILESTONE_VIEW),
        1,
        "里程碑视图装配必须经 milestone_view 一次调用"
    );
    assert_eq!(counting.distinct_keys(RecordingReader::MILESTONE_VIEW), 1);

    let met = u64::try_from(bundle.module_acs.iter().filter(|module| module.met).count())
        .expect("计数合法");
    assert_eq!(bundle.head.ac_done, met);
    assert_eq!(
        bundle.head.ac_total,
        u64::try_from(bundle.module_acs.len()).expect("计数合法")
    );
    assert_eq!(bundle.head.title, "增强里程碑");
    assert_eq!(bundle.head.roadmap_slug, ROADMAP_SLUG);
}

#[test]
fn milestone_product_acs_come_from_roadmap_ac_json() {
    let built = fixture();
    let bundle = load_milestone(&built);

    let ids: Vec<_> = bundle.product_acs.iter().map(|ac| ac.id.as_str()).collect();
    assert_eq!(ids, vec!["R-AC1", "R-AC2"]);
    let texts: Vec<_> = bundle
        .product_acs
        .iter()
        .map(|ac| ac.text.as_str())
        .collect();
    assert_eq!(texts, vec!["产品判据一", "产品判据二"]);
}

#[test]
fn milestone_bugs_empty_when_specs_have_no_bug_records() {
    let built = fixture();
    let bundle = load_milestone(&built);

    assert!(bundle.bugs.is_empty(), "下属 Spec 无 Bug 时 bugs 为空");
    assert!(!bundle.renders_bugs(), "bugs 为空则相关 Bug 卡标记不渲染");
}

#[test]
fn milestone_edges_are_module_acs_cross_spec_slugs() {
    let built = fixture();
    let bundle = load_milestone(&built);

    let spec_index_of: HashMap<_, _> = bundle
        .module_acs
        .iter()
        .flat_map(|module| module.spec_progress.iter().map(|spec| &spec.slug))
        .enumerate()
        .map(|(index, slug)| (slug.as_str(), index))
        .collect();
    let expected: Vec<_> = bundle
        .module_acs
        .iter()
        .enumerate()
        .flat_map(|(ac_index, module)| {
            module
                .spec_slugs
                .iter()
                .filter_map(|slug| {
                    spec_index_of
                        .get(slug.as_str())
                        .map(|&spec_index| (module_ac_node(ac_index), spec_node(spec_index)))
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(expected.len(), 1, "夹具增强里程碑应有模块 AC × Spec 边");

    let mut actual: Vec<_> = bundle
        .edges
        .iter()
        .map(|edge| (edge.from, edge.to))
        .collect();
    actual.sort_unstable();
    let mut expected = expected;
    expected.sort_unstable();
    assert_eq!(actual, expected, "边集端点恰为 module_acs × spec_slugs");
}

/// 任意 36 字符窗口呈 8-4-4-4-12 十六进制段即视为 uuid。
fn contains_uuid(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    (0..chars.len().saturating_sub(35)).any(|start| {
        let window: String = chars[start..start + 36].iter().collect();
        let segments: Vec<&str> = window.split('-').collect();
        segments.len() == 5
            && segments
                .iter()
                .zip([8usize, 4, 4, 4, 12])
                .all(|(segment, len)| {
                    segment.len() == len && segment.chars().all(|c| c.is_ascii_hexdigit())
                })
    })
}

fn enhanced_spec(graph: &XrayGraph) -> &SpecXray {
    graph
        .data
        .specs
        .iter()
        .find(|spec| spec.slug == SPEC_ENHANCED)
        .expect("增强 Spec 在读模型返回体中")
}

#[test]
fn ac_row_faces_show_ordinal_and_text_without_uuid() {
    let built = fixture();
    let graph = load(&built);
    let data = &graph.data;

    let product = product_ac_rows(&data.roadmap);
    assert_eq!(
        product.iter().map(|row| row.ordinal).collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_eq!(
        product
            .iter()
            .map(|row| row.text.as_str())
            .collect::<Vec<_>>(),
        vec!["产品判据一", "产品判据二"]
    );

    let module = milestone_ac_rows(&data.milestones[0]);
    assert_eq!(module.len(), 1);
    assert_eq!(module[0].ordinal, 1);
    assert_eq!(module[0].text, "模块判据一");

    let spec = spec_ac_rows(enhanced_spec(&graph));
    assert_eq!(spec.len(), 1);
    assert_eq!(spec[0].ordinal, 1);

    let dump = format!("{product:?}{module:?}{spec:?}");
    assert!(!contains_uuid(&dump), "读面 AC 行不得携带 uuid");
}

#[test]
fn task_ac_rows_resolve_aligned_text_and_dangling_yields_none() {
    let built = fixture();
    let graph = load(&built);
    let spec = enhanced_spec(&graph);
    let task = &graph.data.tasks[0];
    assert_eq!(task.ac_ids.len(), 1, "夹具任务对齐到一条 Spec AC");

    let rows = task_ac_rows(spec, task);
    assert_eq!(
        rows,
        vec![AlignedAcFace {
            ordinal: Some(1),
            text: Some("模块判据一".to_owned())
        }]
    );

    let dangling = TaskXray {
        ac_ids: vec!["d1e2f3a4-1111-2222-3333-444455556666".to_owned()],
        ..task.clone()
    };
    let rows = task_ac_rows(spec, &dangling);
    assert_eq!(
        rows,
        vec![AlignedAcFace {
            ordinal: None,
            text: None
        }],
        "悬空引用解析为 None 而非 uuid"
    );
    let dump = format!("{rows:?}");
    assert!(!contains_uuid(&dump), "悬空引用不得以 uuid 落读面");
}

fn open_studio_for_env(
    env: &FixtureEnv,
    cx: &mut gpui_kit::TestAppContext,
) -> (
    gpui_kit::WindowHandle<gpui_kit::component::Root>,
    gpui_kit::Entity<forge_ui::Studio>,
) {
    use forge_ui::studio_read::list_projects;
    use forge_ui::{
        CountsLoader, Studio, TreeRailLoader, load_shell_counts, production_reader,
        shell_project_counts, stderr_diag_sink,
    };
    use gpui_kit::AppContext as _;
    use gpui_kit::component::Root;

    project_seed::seed_project_row(
        env.root.path(),
        FIX_PROJECT_KEY,
        FIX_PROJECT_KEY,
        "透视夹具项目",
    );
    let forge_root = env.root.path().to_path_buf();
    let counts_root = forge_root.clone();
    let counts_loader: CountsLoader = Arc::new(move |_, _| {
        load_shell_counts(
            &counts_root,
            &production_reader(&counts_root),
            stderr_diag_sink(),
        )
    });
    let tree_loader: TreeRailLoader = Arc::new(|reader, key| {
        forge_ui::pages::project::tree_source::load_tree_rail(reader, key, stderr_diag_sink())
    });

    cx.update(|cx| {
        gpui_kit::init(cx);
        forge_ui::apply_studio_theme(cx);
    });
    let studio_cell: std::rc::Rc<std::cell::RefCell<Option<gpui_kit::Entity<Studio>>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let studio_slot = std::rc::Rc::clone(&studio_cell);
    let window = cx.open_window(forge_ui::DEFAULT_WINDOW_SIZE, move |window, cx| {
        let studio = cx.new(|cx| {
            Studio::with_loaders_at(
                &forge_root,
                counts_loader,
                Arc::new(|root, reader| list_projects(root, &reader, stderr_diag_sink())),
                Arc::new(shell_project_counts),
                tree_loader,
                cx,
            )
        });
        *studio_slot.borrow_mut() = Some(studio.clone());
        Root::new(studio, window, cx)
    });
    let studio = studio_cell.borrow().clone().expect("studio 实体");
    cx.run_until_parked();
    (window, studio)
}

#[gpui_kit::test]
fn roadmap_xray_four_columns_fit_in_single_viewport_with_long_ac_text(
    cx: &mut gpui_kit::TestAppContext,
) {
    use forge_ui::pages::NavTarget;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{AppContext as _, ElementId};

    let env = FixtureEnv::create();
    let specs = env.specs();
    let now = fx_now();
    let roadmap = specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: FIX_PROJECT_KEY.to_owned(),
                slug: ROADMAP_SLUG.to_owned(),
                title: "Codex 接入路线图（安装与轻量级调度）".to_owned(),
                brief: None,
                ac_entries: Some(vec![
                    ProductAcEntry {
                        id: Some("R-AC1".to_owned()),
                        criterion: "Codex (CLI / App) 可通过 forge install --agent codex 与 forge codex 启动器装上并运行 Forge 全量资产与 MCP 服务，与 Forge Studio 完整互通且不撑宽画布列宽".to_owned(),
                        address: None,
                    },
                    ProductAcEntry {
                        id: Some("R-AC2".to_owned()),
                        criterion: "Codex (0.177.4+) 接入 task-dispatch 轻量级调度闭环，支持主 agent 步进领取、原生 subagent 经 SubagentStart 合并注入执行结算与 Stop 守护".to_owned(),
                        address: None,
                    },
                ]),
            },
            now.now(),
        )
        .expect("长文案路线图");
    let enhanced = create_milestone(
        specs,
        &roadmap.id,
        "Codex 安装、资产适配与启动器",
        "M-AC1",
        "模块判据一",
        Some("R-AC1"),
    );
    create_spec(&env, SPEC_ENHANCED, &enhanced.id, "模块判据一", now.now());
    transition_spec(&env, SPEC_ENHANCED, now.now());
    add_aligned_task(&env, &now);

    let (window, studio) = open_studio_for_env(&env, cx);
    studio.update(cx, |studio, cx| {
        studio.switch_project(FIX_PROJECT_KEY, cx);
    });
    cx.run_until_parked();
    studio.update(cx, |studio, cx| {
        studio.navigate(
            NavTarget::Roadmap {
                slug: ROADMAP_SLUG.to_owned(),
            },
            None,
        );
        cx.notify();
    });
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .expect("挂载透视页");
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .expect("透视页首帧");
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let root_bounds = window.find(ElementId::Name("xray-root".into())).bounds();
        let cols: Vec<_> = (0..4)
            .map(|ix| {
                let id = ElementId::Name(format!("xr-col-head-{ix}").into());
                assert!(window.find(id.clone()).visible(), "第 {ix} 列应可见");
                window.find(id).bounds()
            })
            .collect();
        let root_right = root_bounds.right().as_f32();
        let col3_right = cols[3].right().as_f32();
        assert!(
            col3_right <= root_right - 16.,
            "四列应一屏放下：第4列右缘({col3_right}) > 页面右缘-16({:.1})，各列宽={:?}",
            root_right - 16.,
            cols.iter()
                .map(|b| b.size.width.as_f32())
                .collect::<Vec<_>>()
        );
        let w0 = cols[0].size.width.as_f32();
        let w3 = cols[3].size.width.as_f32();
        assert!(
            (w0 - w3).abs() <= 2.,
            "四列应等宽分摊，实测 Roadmap={w0} vs Task={w3}"
        );
        assert!(w0 <= 300., "Roadmap 列不得被长文案撑宽，实测 {w0}");
    })
    .expect("四列一屏断言");
}

#[gpui_kit::test]
fn rapid_node_switching_hydrates_cached_nodes_without_blank_skeleton(
    cx: &mut gpui_kit::TestAppContext,
) {
    use forge_ui::ShellStatus;
    use forge_ui::pages::{NavTarget, SpecView};
    use forge_ui::read_cache::NodeSnapshotCache;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{AppContext as _, ElementId};

    let built = fixture();
    let (window, studio) = open_studio_for_env(&built.env, cx);
    studio.update(cx, |studio, cx| {
        studio.switch_project(FIX_PROJECT_KEY, cx);
    });
    cx.run_until_parked();

    let targets = [
        NavTarget::SpecDetail {
            slug: SPEC_ENHANCED.to_owned(),
            view: SpecView::AcLink,
        },
        NavTarget::Roadmap {
            slug: ROADMAP_SLUG.to_owned(),
        },
        NavTarget::Milestone {
            roadmap: ROADMAP_SLUG.to_owned(),
            id: built.enhanced_milestone_id.clone(),
        },
        NavTarget::SpecDetail {
            slug: SPEC_DEGRADED.to_owned(),
            view: SpecView::AcLink,
        },
    ];
    for target in targets {
        studio.update(cx, |studio, cx| {
            studio.navigate(target, None);
            cx.notify();
        });
        cx.update_window(window.into(), |_, w, cx| w.render_frame(cx))
            .expect("首访渲染");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, cx| w.render_frame(cx))
            .expect("首访落盘");
    }

    let navigate = |target: NavTarget, cx: &mut gpui_kit::TestAppContext| {
        studio.update(cx, |studio, cx| {
            studio.navigate(target, None);
            cx.notify();
        });
    };
    navigate(
        NavTarget::SpecDetail {
            slug: SPEC_ENHANCED.to_owned(),
            view: SpecView::AcLink,
        },
        cx,
    );
    cx.update_window(window.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find(ElementId::from("sd-skeleton")).is_none());
        assert!(w.find(ElementId::from("sd-view-aclink")).visible());
    })
    .expect("Spec 回切零空白断言");

    navigate(
        NavTarget::Roadmap {
            slug: ROADMAP_SLUG.to_owned(),
        },
        cx,
    );
    cx.update_window(window.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(
            w.try_find(ElementId::Name("xr-load-state".into()))
                .is_none()
        );
        assert!(w.find(ElementId::Name("xr-col-head-0".into())).visible());
    })
    .expect("Roadmap 回切零空白断言");

    studio.update(cx, |studio, cx| {
        studio.invalidate(
            ShellStatus::SpecDetailCard {
                slug: SPEC_ENHANCED.to_owned(),
            },
            cx,
        );
    });
    cx.update(|cx| {
        assert!(
            NodeSnapshotCache::get_spec(cx, FIX_PROJECT_KEY, SPEC_ENHANCED).is_none(),
            "写径失效后 Spec 缓存应清除"
        );
        assert!(
            NodeSnapshotCache::get_roadmap(cx, FIX_PROJECT_KEY, ROADMAP_SLUG).is_none(),
            "写径失效后 Roadmap 缓存应联动清除"
        );
    });
}
