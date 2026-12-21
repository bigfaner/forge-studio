//! 集成断言（spec G5 缓存与失效）：测试进程内组装真实读模型（`SqliteStudioReader`
//! 独立只读连接）+ 页面实体缓存，断言命中不重读、写径失效后恰重读一次、
//! 同 key 300 ms 窗口内或在途时合并为一次重读、按 kind 容量 LRU 驱逐、
//! 壳 ShellStatus 按项目粒度拆 key 精确失效；无定时器、无轮询。

#![expect(
    clippy::expect_used,
    reason = "集成测装配失败应立即 panic 暴露，而非静默降级"
)]

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use chrono::{DateTime, TimeDelta, Utc};
use forge_compose::open_forge_db;
use forge_dispatch::studio_read::{SpecDetailCard, SpecDetailInput};
use forge_infra::ports::Clock;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::SpecStatus;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_ui::read_cache::{Invalidation, Lookup, PageCache, ReadKind};
use forge_ui::{
    ShellStatus, Studio, load_shell_counts, production_reader, shell_project_counts,
    stderr_diag_sink,
};

struct WallClock;

impl Clock for WallClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

#[derive(Clone)]
struct ShiftClock(Arc<AtomicI64>);

impl Clock for ShiftClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now() + TimeDelta::milliseconds(self.0.load(Ordering::SeqCst))
    }
}

struct SpecFixture {
    specs: SpecService,
    writer: FsDocWriter,
}

fn spec_fixture(home: &Path) -> SpecFixture {
    let conn = open_forge_db(home, &WallClock).expect("建临时库");
    let specs = SpecService::from_shared(conn);
    SpecFixture {
        specs,
        writer: FsDocWriter {
            project_root: home.join("project"),
        },
    }
}

fn create_spec(fixture: &SpecFixture, project_key: &str, slug: &str) {
    fixture
        .specs
        .create_spec(
            &CreateSpecInput {
                project_key: project_key.to_owned(),
                slug: slug.to_owned(),
                title: "缓存集成规格".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G".to_owned(),
                    brief: None,
                    acs: vec!["缓存集成 AC".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &fixture.writer,
            WallClock.now(),
        )
        .expect("建 draft spec");
}

fn transition_spec(fixture: &SpecFixture, project_key: &str, slug: &str, to: SpecStatus) {
    fixture
        .specs
        .transition_spec(
            &TransitionSpecInput {
                project_key: project_key.to_owned(),
                slug: slug.to_owned(),
                to,
                note: None,
                actor: TransitionActor::PluginTool,
            },
            &fixture.writer,
            WallClock.now(),
        )
        .expect("流转 spec");
}

fn load_detail(reader: &forge_ui::SharedReader, slug: &str, calls: &AtomicU64) -> SpecDetailCard {
    calls.fetch_add(1, Ordering::SeqCst);
    reader
        .spec_detail_card(&SpecDetailInput {
            slug: slug.to_owned(),
        })
        .expect("读规格详情卡")
}

/// 页面实体的缓存读法：命中直取，未命中恰读一次回填。
fn load_through(
    cache: &mut PageCache<String, SpecDetailCard>,
    reader: &forge_ui::SharedReader,
    slug: &str,
    calls: &AtomicU64,
) -> Arc<SpecDetailCard> {
    let key = slug.to_owned();
    match cache.lookup(&key) {
        Lookup::Hit(value) => value,
        Lookup::Miss => {
            cache.begin(&key);
            let card = load_detail(reader, slug, calls);
            cache.finish(&key, card);
            match cache.lookup(&key) {
                Lookup::Hit(value) => value,
                _ => unreachable!("finish 后必命中"),
            }
        }
        Lookup::InFlight => unreachable!("集成测单线程顺序驱动，无并发在途"),
    }
}

#[test]
fn cache_hit_skips_reread_and_write_path_invalidation_rereads_exactly_once() {
    let home = tempfile::tempdir().expect("临时根");
    let fixture = spec_fixture(home.path());
    create_spec(&fixture, "cache-proj", "cache-spec");
    let reader = production_reader(home.path());
    let calls = AtomicU64::new(0);
    let mut cache: PageCache<String, SpecDetailCard> = PageCache::new(
        ReadKind::SpecDetailCard,
        Arc::new(ShiftClock(Arc::new(AtomicI64::new(0)))),
    );

    let first = load_through(&mut cache, &reader, "cache-spec", &calls);
    let again = load_through(&mut cache, &reader, "cache-spec", &calls);
    assert_eq!(calls.load(Ordering::SeqCst), 1, "同 key 命中不重读");
    assert_eq!(*first, *again);

    transition_spec(
        &fixture,
        "cache-proj",
        "cache-spec",
        SpecStatus::AwaitingApproval,
    );

    cache.invalidate(&"cache-spec".to_owned());
    cache.invalidate(&"cache-spec".to_owned());
    let reloaded = load_through(&mut cache, &reader, "cache-spec", &calls);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "同 key 连续失效合并为恰一次重读"
    );
    assert_eq!(
        reloaded.head.status, "awaiting_approval",
        "重读取到写径后的现值"
    );

    let offset = Arc::new(AtomicI64::new(0));
    let mut shifted: PageCache<String, SpecDetailCard> = PageCache::new(
        ReadKind::SpecDetailCard,
        Arc::new(ShiftClock(Arc::clone(&offset))),
    );
    shifted.begin(&"cache-spec".to_owned());
    shifted.finish(&"cache-spec".to_owned(), (*reloaded).clone());
    offset.store(400, Ordering::SeqCst);
    assert!(
        matches!(
            shifted.invalidate(&"cache-spec".to_owned()),
            Invalidation::Scheduled
        ),
        "窗口外（>300 ms）失效排定一次重读"
    );
    load_through(&mut shifted, &reader, "cache-spec", &calls);
    assert_eq!(calls.load(Ordering::SeqCst), 3, "窗口外失效恰重读一次");
}

#[test]
fn invalidation_while_in_flight_merges_into_that_one_reread() {
    let home = tempfile::tempdir().expect("临时根");
    let fixture = spec_fixture(home.path());
    create_spec(&fixture, "cache-proj", "cache-spec");
    let reader = production_reader(home.path());
    let calls = AtomicU64::new(0);
    let mut cache: PageCache<String, SpecDetailCard> =
        PageCache::new(ReadKind::SpecDetailCard, Arc::new(WallClock));

    let first = load_through(&mut cache, &reader, "cache-spec", &calls);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    transition_spec(
        &fixture,
        "cache-proj",
        "cache-spec",
        SpecStatus::AwaitingApproval,
    );

    cache.invalidate(&"cache-spec".to_owned());
    let previous = cache.begin(&"cache-spec".to_owned());
    assert_eq!(
        previous.as_deref(),
        Some(first.as_ref()),
        "在途重读携带旧值供增量校正"
    );
    assert!(
        matches!(
            cache.invalidate(&"cache-spec".to_owned()),
            Invalidation::Merged
        ),
        "在途失效合并进在途的那一次重读"
    );
    let card = load_detail(&reader, "cache-spec", &calls);
    cache.finish(&"cache-spec".to_owned(), card);
    assert!(matches!(
        cache.lookup(&"cache-spec".to_owned()),
        Lookup::Hit(_)
    ));
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "在途失效不另起重读：总读数恰 +1"
    );
}

#[test]
fn spec_detail_card_capacity_is_sixteen_with_lru_eviction() {
    let mut cache: PageCache<String, u64> =
        PageCache::new(ReadKind::SpecDetailCard, Arc::new(WallClock));
    assert_eq!(ReadKind::SpecDetailCard.capacity(), 16);
    let keys: Vec<String> = (0..17).map(|i| format!("spec-{i}")).collect();
    for (i, key) in keys.iter().enumerate() {
        cache.begin(key);
        cache.finish(key, i as u64);
    }
    assert!(
        matches!(cache.lookup(&keys[0]), Lookup::Miss),
        "第 17 个入册驱逐最久未用"
    );
    for key in keys.iter().skip(1) {
        assert!(matches!(cache.lookup(key), Lookup::Hit(_)));
    }
}

#[test]
fn bug_card_capacity_is_sixty_four_with_lru_eviction() {
    let mut cache: PageCache<String, u64> = PageCache::new(ReadKind::BugCard, Arc::new(WallClock));
    assert_eq!(ReadKind::BugCard.capacity(), 64);
    let keys: Vec<String> = (0..65).map(|i| format!("bug-{i}")).collect();
    for (i, key) in keys.iter().enumerate() {
        cache.begin(key);
        cache.finish(key, i as u64);
    }
    assert!(
        matches!(cache.lookup(&keys[0]), Lookup::Miss),
        "第 65 个入册驱逐最久未用"
    );
    for key in keys.iter().skip(1) {
        assert!(matches!(cache.lookup(key), Lookup::Hit(_)));
    }
}

fn seed_project_row(home: &Path, key: &str) {
    open_forge_db(home, &WallClock)
        .expect("开库")
        .lock()
        .expect("连接锁")
        .execute(
            "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
             VALUES (?1, ?1, '项目', '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [key],
        )
        .expect("预置项目行");
}

fn counting_counts_loader(
    calls: &Arc<AtomicU64>,
    home: Arc<tempfile::TempDir>,
) -> forge_ui::CountsLoader {
    let calls = Arc::clone(calls);
    Arc::new(move |_, _| {
        calls.fetch_add(1, Ordering::SeqCst);
        load_shell_counts(
            home.path(),
            &production_reader(home.path()),
            stderr_diag_sink(),
        )
    })
}

fn counting_project_loader(
    calls: &Arc<AtomicU64>,
    home: Arc<tempfile::TempDir>,
) -> forge_ui::ProjectCountsLoader {
    let calls = Arc::clone(calls);
    Arc::new(move |_, key| {
        calls.fetch_add(1, Ordering::SeqCst);
        shell_project_counts(&production_reader(home.path()), key)
    })
}

#[gpui_kit::test]
fn shell_status_invalidates_by_project_key_and_merges_burst(cx: &mut gpui_kit::TestAppContext) {
    let home = Arc::new(tempfile::tempdir().expect("临时 FORGE_HOME"));
    let fixture = spec_fixture(home.path());
    seed_project_row(home.path(), "proj-a");
    seed_project_row(home.path(), "proj-b");
    create_spec(&fixture, "proj-a", "shell-spec");

    let agg_calls = Arc::new(AtomicU64::new(0));
    let project_calls = Arc::new(AtomicU64::new(0));
    let agg = counting_counts_loader(&agg_calls, Arc::clone(&home));
    let project = counting_project_loader(&project_calls, Arc::clone(&home));
    cx.update(|cx| {
        gpui_kit::init(cx);
        forge_ui::apply_studio_theme(cx);
    });
    let mut entity = None;
    let window = cx.add_window(|_, cx| {
        let studio = Studio::with_loaders(
            agg,
            Arc::new(|root, reader| {
                forge_ui::studio_read::list_projects(root, &reader, stderr_diag_sink())
            }),
            project,
            cx,
        );
        entity = Some(cx.entity());
        studio
    });
    let studio = entity.expect("壳实体应在开窗时构造");
    cx.run_until_parked();
    studio.update(cx, |studio, _| {
        assert_eq!(studio.counts().pending, 0, "draft spec 不计入待裁决");
        assert_eq!(agg_calls.load(Ordering::SeqCst), 1, "挂壳聚合计数读一次");
    });

    studio.update(cx, |studio, cx| studio.switch_project("proj-a", cx));
    cx.run_until_parked();
    studio.update(cx, |_studio, _| {
        assert_eq!(agg_calls.load(Ordering::SeqCst), 2, "项目切换整体重读一次");
    });

    for to in [
        SpecStatus::AwaitingApproval,
        SpecStatus::Approved,
        SpecStatus::InProgress,
        SpecStatus::AwaitingAcceptance,
    ] {
        transition_spec(&fixture, "proj-a", "shell-spec", to);
    }

    studio.update(cx, |studio, cx| studio.invalidate(ShellStatus::Pending, cx));
    studio.update(cx, |studio, cx| studio.invalidate(ShellStatus::Pending, cx));
    cx.run_until_parked();
    studio.update(cx, |studio, _| {
        assert_eq!(
            project_calls.load(Ordering::SeqCst),
            1,
            "按项目拆 key：失效重读只读当前项目，且突发合并为恰一次"
        );
        assert_eq!(
            agg_calls.load(Ordering::SeqCst),
            2,
            "精确失效不触发聚合计数整块重读"
        );
        assert_eq!(studio.counts().pending, 1, "聚合计数按旧值增量校正到现值");
    });
    let _ = window;
}
