//! 设置页走查（ui-usage §7 ①–③）：Forge CLI 卡置顶与标签列对齐、输入不存在路径的
//! 校验态、macOS 的 ~/.zshrc 开关、Windows 的用户 PATH 开关与手抄行。

#[cfg(windows)]
#[path = "../../support/user_path.rs"]
mod user_path_support;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::cell::RefCell;

use forge_infra::forge_home::settings::{self, StudioSettings};
use forge_infra::forge_home::{
    clear_global_pointer, forge_db_path, global_pointer_path, read_global_pointer,
    user_default_root,
};
use forge_infra::ports::EnvProbe;
use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::pages::PageId;
use forge_ui::pages::settings::SettingsPage;
use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, ElementId, Pixels, Size, Window, px, size};

use super::support::{click, expect_viewport, page_of, scenario};
use crate::harness::{
    Scenario, Step, color_near, element_pixel_rect, id, record_failure, settle_stable, settle_when,
};

const SETTINGS_VIEWPORT: Size<Pixels> = size(px(1280.), px(820.));

const PATH_INPUT_ID: &str = "settings-forge-cli-path";
const SAVE_ID: &str = "settings-forge-cli-save";
const ERROR_ID: &str = "settings-forge-cli-path-error";
const EFFECTIVE_ID: &str = "settings-forge-cli-effective";
/// 不存在的绝对路径：键入后即时校验为「路径不存在」。走查按键以空格分键，
/// 逐字符展开成按键序列。
#[cfg(windows)]
const MISSING_PATH: &str = r"C:\nonexistent-walk\forge-cli";
#[cfg(not(windows))]
const MISSING_PATH: &str = "/nonexistent-walk/forge-cli";

const CLI_KEY_ID: &str = "kv-key-Forge CLI 可执行文件路径";
const ENV_KEY_ID: &str = "kv-key-共享库路径";
const FORGE_HOME_ACTIVE_ID: &str = "settings-forge-home-active";
const FORGE_HOME_SAVE_ID: &str = "settings-forge-home-save";
const FORGE_HOME_STATUS_ID: &str = "settings-forge-home-status";
const FORGE_HOME_CONFLICT_ID: &str = "settings-forge-home-conflict";
const FORGE_DB_PATH_ID: &str = "settings-forge-db-path";
const FORGE_HOME_PENDING_ID: &str = "settings-forge-home-pending";
const FORGE_DB_PENDING_ID: &str = "settings-forge-db-pending";
const CLI_BROWSE_ID: &str = "settings-forge-cli-browse";
const FORGE_HOME_BROWSE_ID: &str = "settings-forge-home-browse";


fn settings_state(studio: &Studio) -> gpui_kit::Entity<SettingsPage> {
    page_of(studio, PageId::Settings)
        .downcast::<SettingsPage>()
        .unwrap_or_else(|_| panic!("设置页视图类型不符"))
}

fn visible(window: &Window, name: &'static str) -> bool {
    window
        .try_find(ElementId::from(name))
        .is_some_and(|el| el.visible())
}

fn bounds_of(window: &Window, name: &'static str) -> gpui_kit::Bounds<Pixels> {
    window.find(ElementId::from(name)).bounds()
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "已 clamp 到 0..=255 再取整，转 u8 不截断"
)]
fn channel_to_u8(channel: f32) -> u8 {
    (channel * 255.).round().clamp(0., 255.) as u8
}

/// 错误行文字与图标须以 `danger_foreground` 落屏：行内任一像素命中该色即通过。
/// 文字与图标经抗锯齿混合，单点采样不稳，故在行 bounds 内逐像素找命中。
fn expect_error_foreground(window: &mut Window, cx: &mut App) {
    let bounds = bounds_of(window, ERROR_ID);
    let rgba = cx.theme().danger_foreground.to_rgb();
    let expected = (
        channel_to_u8(rgba.r),
        channel_to_u8(rgba.g),
        channel_to_u8(rgba.b),
    );
    let image = window.render_to_image().expect("错误行前景取证渲染失败");
    let Some((x0, y0, x1, y1)) = element_pixel_rect(&image, window.viewport_size(), bounds) else {
        record_failure(format!("错误行 bounds {bounds:?} 无有效像素区域"));
        return;
    };
    let hit = (y0..y1).any(|y| {
        (x0..x1).any(|x| {
            color_near(*image.get_pixel(x, y), expected)
        })
    });
    if !hit {
        record_failure(format!(
            "错误行 {bounds:?} 内无像素命中 danger_foreground {expected:?}（实测左上 {:?}）",
            image.get_pixel(x0, y0).0
        ));
    }
}

fn settings_file() -> PathBuf {
    catalog::forge_home().join(settings::FILE_NAME)
}

pub(super) fn store_saved_path(path: Option<&Path>) {
    settings::store(
        &catalog::forge_home(),
        &StudioSettings {
            forge_cli_path: path.map(Path::to_path_buf),
        },
    )
    .expect("预置 Forge CLI 设置");
}

fn write_walk_bin(name: &str, executable: bool) -> PathBuf {
    let path = catalog::forge_home().join("walk-bin").join(name);
    std::fs::create_dir_all(path.parent().expect("替身目录")).expect("创建替身目录");
    if executable {
        write_executable_stub(&path);
    } else {
        std::fs::write(&path, b"not executable").expect("写入替身 CLI");
    }
    path
}

#[cfg(unix)]
fn write_executable_stub(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::write(path, b"#!/bin/sh\nexit 1\n").expect("写入替身 CLI");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .expect("替身 CLI 可执行");
}

/// 替身必须是合法 PE：身份探针会真的执行它，非 PE 文件会弹系统硬错误框并阻塞 CreateProcess。
/// `hostname.exe` 是只读工具，带 `version` 参数即以退出码 1 退出且无输出，与 Unix 分支等价。
#[cfg(windows)]
fn write_executable_stub(path: &Path) {
    let source = PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot"))
        .join("System32")
        .join("hostname.exe");
    std::fs::copy(&source, path)
        .unwrap_or_else(|e| panic!("复制替身 CLI {} 失败：{e}", source.display()));
}

/// 存在且可执行的替身 CLI（同一临时根内），供「已保存路径」与 MCP 过期比对使用。
pub(super) fn stub_cli() -> PathBuf {
    write_walk_bin("forge-cli.exe", true)
}

/// 存在但不可执行的已保存路径：解析器 fail-closed，Forge CLI 定位为「未找到」。
pub(super) fn plain_cli() -> PathBuf {
    write_walk_bin("forge-cli.txt", false)
}

/// Codex 用户级 `~/.codex/config.toml` 里登记一条 command 过期的 forge 条目
/// （FORGE_HOME 为当前根、command 指向旧路径），与替身 CLI 比对即「待更新」。
pub(super) fn seed_stale_mcp() {
    use std::fmt::Write as _;
    let exe = stub_cli();
    store_saved_path(Some(&exe));
    let file = forge_ui::mcp_page::user_root()
        .join(".codex")
        .join("config.toml");
    std::fs::create_dir_all(file.parent().expect("Codex 配置目录")).expect("创建 Codex 配置目录");
    let mut text = String::new();
    let _ = writeln!(text, "[mcp_servers.forge]");
    let _ = writeln!(text, "command = \"/old/bin/forge\"");
    let _ = writeln!(text, "args = [\"mcp\", \"serve\"]");
    let _ = writeln!(text);
    let _ = writeln!(text, "[mcp_servers.forge.env]");
    let _ = writeln!(
        text,
        "FORGE_HOME = \"{}\"",
        catalog::forge_home().display().to_string().replace('\\', "\\\\"),
    );
    std::fs::write(&file, text).expect("写入过期的 forge 登记条目");
}

/// 侧栏「设置」入口：收起态是轨道图标 `nav-rail-settings`，展开态是系统菜单项
/// （项目组菜单 · 分隔 · 主导航 · 分隔 · 系统菜单）里的 `nav-settings`。
fn settings_nav_id(studio: &Studio) -> ElementId {
    if studio.nav_collapsed() {
        ElementId::from("nav-rail-settings")
    } else {
        ElementId::NamedChild(
            std::sync::Arc::new(ElementId::from("nav-settings")),
            "4".into(),
        )
    }
}

/// 经侧栏「设置」入口真实进入设置页，并等 Forge CLI 快照加载完成。
fn open_settings_from_sidebar() -> Vec<Step> {
    vec![
        Step::Act {
            describe: "点击侧栏「设置」入口",
            action: Box::new(|studio, window, cx| {
                window.click(settings_nav_id(studio.read(cx)), cx);
            }),
        },
        settle_when("切到设置页", |studio, _, _| {
            studio.current_page() == PageId::Settings
        }),
        settle_when("Forge CLI 快照加载完成", |_, window, _| visible(window, SAVE_ID)),
    ]
}

fn viewport_steps() -> Vec<Step> {
    vec![
        Step::Resize {
            size: SETTINGS_VIEWPORT,
        },
        Step::ExpectState(expect_viewport(SETTINGS_VIEWPORT)),
    ]
}

fn expect_default(studio: &Studio, window: &Window, cx: &App) {
    let page = settings_state(studio);
    let cli_key = bounds_of(window, CLI_KEY_ID);
    let env_key = bounds_of(window, ENV_KEY_ID);
    assert!(
        cli_key.origin.y < env_key.origin.y,
        "Forge CLI 卡应置顶：cli={cli_key:?} env={env_key:?}"
    );
    assert!(
        (cli_key.origin.x - env_key.origin.x).abs() <= px(0.5),
        "Forge CLI 标签列应与「存储与运行环境」对齐：cli={cli_key:?} env={env_key:?}"
    );
    // 设置页文本未注册 test_text：语义读页面状态，文案本身以截图取证。
    let page = page.read(cx);
    assert!(
        page.path_input_value(cx).is_empty(),
        "默认态输入框为空，占位「留空则自动探测」才会显示"
    );
    assert!(
        page.effective_path_label().starts_with("当前生效："),
        "「当前生效」行应以「当前生效：」开头"
    );
    assert!(
        page.path_error().is_none() && page.save_enabled(),
        "默认态无校验错误且保存可用"
    );
    assert!(
        bounds_of(window, EFFECTIVE_ID).origin.y > bounds_of(window, PATH_INPUT_ID).origin.y,
        "「当前生效」行应在输入框下方"
    );
    assert!(
        bounds_of(window, PATH_INPUT_ID).origin.y < env_key.origin.y,
        "输入框应在 Forge CLI 卡内、存储卡之上"
    );
    assert!(
        cli_key.size.height <= px(22.),
        "配置项 label 应单行不折行：cli_key={cli_key:?}"
    );
    assert_eq!(
        cli_key.size.width,
        px(180.),
        "键列宽应容纳最长 label「Forge CLI 可执行文件路径」"
    );
    assert!(
        bounds_of(window, PATH_INPUT_ID).size.width >= px(600.),
        "面板应铺满内容区（不再限宽 720），输入框随面板拉宽"
    );
    for browse in [CLI_BROWSE_ID, FORGE_HOME_BROWSE_ID] {
        assert!(
            visible(window, browse),
            "{browse}：路径输入旁应有系统文件浏览入口"
        );
    }
}

fn default_scenario() -> Scenario {
    let mut steps = viewport_steps();
    steps.push(Step::Act {
        describe: "清除已保存路径，回到自动探测默认态",
        action: Box::new(|_, _, _| {
            let _ = std::fs::remove_file(settings_file());
        }),
    });
    steps.extend(open_settings_from_sidebar());
    steps.extend([
        Step::ExpectState(Box::new(expect_default)),
        Step::Snapshot("settings-forge-cli-default"),
    ]);
    scenario("settings-forge-cli-default", steps)
}

fn missing_path_scenario() -> Scenario {
    let saved = Rc::new(RefCell::new(None::<PathBuf>));
    let before = Rc::new(RefCell::new(None::<Vec<u8>>));
    let saved_settle = Rc::clone(&saved);
    let (saved_seed, saved_read) = (Rc::clone(&saved), Rc::clone(&saved));
    let before_read = Rc::clone(&before);

    let mut steps = viewport_steps();
    steps.push(Step::Act {
        describe: "预置可执行替身 CLI 并保存为旧值",
        action: Box::new(move |_, _, _| {
            let stub = stub_cli();
            store_saved_path(Some(&stub));
            *saved_seed.borrow_mut() = Some(stub);
            *before.borrow_mut() = std::fs::read(settings_file()).ok();
        }),
    });
    steps.extend(open_settings_from_sidebar());
    steps.push(settle_when("旧值回填且生效路径就绪", move |studio, _, cx| {
        let Some(stub) = saved_settle.borrow().clone() else {
            return false;
        };
        let page = settings_state(studio);
        page.read(cx).effective_path_label() == format!("当前生效：{}", stub.display())
            && page.read(cx).path_input_value(cx) == stub.display().to_string()
    }));
    steps.push(Step::Snapshot("saved"));
    steps.extend([
        Step::Act {
            describe: "输入不存在的绝对路径",
            action: Box::new(|studio, window, cx| {
                let page = settings_state(studio.read(cx));
                page.update(cx, |page, cx| page.set_path_input(MISSING_PATH, window, cx));
            }),
        },
    ]);
    steps.push(settle_when("路径校验返回错误", |_, window, _| {
        visible(window, ERROR_ID)
    }));
    steps.push(Step::ExpectState(Box::new(move |studio, window, cx| {
        let page = settings_state(studio);
        let saved = saved_read.borrow().clone().expect("旧值");
        assert_eq!(page.read(cx).path_error(), Some("路径不存在"));
        assert!(
            window.find(ElementId::from(SAVE_ID)).disabled() == Some(true),
            "校验失败时保存应禁用"
        );
        assert_eq!(
            page.read(cx).path_input_value(cx),
            MISSING_PATH
        );
        assert_eq!(
            page.read(cx).effective_path_label(),
            format!("当前生效：{}", saved.display()),
            "生效路径不应随输入改变"
        );
        assert!(
            visible(window, ERROR_ID) && !visible(window, EFFECTIVE_ID),
            "校验失败时错误行取代「当前生效」行"
        );
    })));
    steps.push(Step::Act {
        describe: "错误行前景色取证：danger_foreground 须落屏",
        action: Box::new(|_, window, cx| expect_error_foreground(window, cx)),
    });
    steps.push(Step::Snapshot("missing"));
    steps.push(click("点击禁用的保存", id(SAVE_ID)));
    steps.push(settle_stable("保存按钮稳态", SAVE_ID));
    steps.push(Step::ExpectState(Box::new(move |studio, _, cx| {
        let page = settings_state(studio);
        assert_eq!(
            std::fs::read(settings_file()).ok(),
            *before_read.borrow(),
            "保存禁用时旧值不得被覆盖"
        );
        assert_eq!(page.read(cx).path_error(), Some("路径不存在"));
    })));
    scenario("settings-forge-cli-path-missing", steps)
}

#[cfg(target_os = "macos")]
mod macos {
    use forge_infra::forge_home::zshrc::{self, MARKER};

    use super::*;

    const TOGGLE_ID: &str = "settings-path-toggle";
    const LINE_VALUE_ID: &str = "settings-path-line-value";
    const COPY_ID: &str = "settings-path-line";
    const PATH_KEY_ID: &str = "kv-key-将 Forge CLI 加入 PATH";

    fn zshrc_path() -> PathBuf {
        forge_ui::mcp_page::user_root().join(".zshrc")
    }

    fn path_settled(studio: &Studio, cx: &App) -> bool {
        let page = settings_state(studio);
        let page = page.read(cx);
        page.path_enabled().is_some() && !page.path_busy()
    }

    /// 手抄行文案未注册 test_text：值列在场且与复制按钮同行，全文经剪贴板与截图取证。
    fn expect_line_value(window: &Window) {
        let value = window.find(ElementId::from(LINE_VALUE_ID)).bounds();
        let copy = window.find(ElementId::from(COPY_ID)).bounds();
        assert!(
            copy.right() > value.right() && copy.bottom() <= value.bottom() + px(8.),
            "手抄行复制按钮应在场且位于值列右侧同行：value={value:?} copy={copy:?}"
        );
    }

    /// 手抄行随生效 CLI 目录：同一读面从页面状态复算预期文本。
    fn expected_path_line(studio: &Studio, cx: &App) -> String {
        let page = settings_state(studio);
        let cli_dir = page
            .read(cx)
            .effective_cli_dir()
            .expect("已定位 Forge CLI 时有生效目录");
        zshrc::path_line(&cli_dir)
    }

    pub(super) fn toggle_scenario() -> Scenario {
        let mut steps = viewport_steps();
        steps.push(Step::Act {
            describe: "准备空 ~/.zshrc（临时 HOME），回到自动探测默认态",
            action: Box::new(|_, _, _| {
                let _ = std::fs::remove_file(settings_file());
                let path = zshrc_path();
                std::fs::create_dir_all(path.parent().expect("HOME")).expect("创建临时 HOME");
                std::fs::write(&path, b"").expect("写入空 ~/.zshrc");
            }),
        });
        steps.extend(open_settings_from_sidebar());
        steps.extend([
            settle_when("开关读写返回", |studio, window, cx| {
                visible(window, SAVE_ID) && path_settled(studio, cx)
            }),
            Step::ExpectState(Box::new(move |studio, window, cx| {
                let page = settings_state(studio);
                assert_eq!(
                    page.read(cx).path_enabled(),
                    Some(false),
                    "空 ~/.zshrc 应为关闭"
                );
                assert_ne!(
                    window.find(ElementId::from(TOGGLE_ID)).disabled(),
                    Some(true),
                    "开关不应处于禁用态"
                );
                let cli_key = bounds_of(window, CLI_KEY_ID);
                let path_key = bounds_of(window, PATH_KEY_ID);
                assert!(
                    (cli_key.origin.x - path_key.origin.x).abs() <= px(0.5),
                    "PATH 标签列应与 Forge CLI 标签列对齐"
                );
                assert!(
                    path_key.origin.y > cli_key.origin.y,
                    "开关行应在 Forge CLI 行之下"
                );
                expect_line_value(window);
            })),
            click("复制手抄行", id(COPY_ID)),
            Step::ExpectState(Box::new(move |studio, _, cx| {
                let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
                    let degrade_requested = std::env::var_os("FORGE_VISUAL_CLIPBOARD_DEGRADE").is_some();
                    assert!(
                        degrade_requested,
                        "settings-toggle: 剪贴板不可读；确认环境后设 FORGE_VISUAL_CLIPBOARD_DEGRADE=1 显式降级"
                    );
                    eprintln!("settings-toggle: 剪贴板不可读，FORGE_VISUAL_CLIPBOARD_DEGRADE 生效");
                    return;
                };
                assert_eq!(
                    text,
                    expected_path_line(studio, cx),
                    "剪贴板应为指向生效 CLI 目录的手抄行"
                );
            })),
            click("打开 PATH 开关", id(TOGGLE_ID)),
            settle_when("开关写入完成", |studio, _, cx| {
                let page = settings_state(studio).read(cx);
                page.path_enabled() == Some(true) && !page.path_busy()
            }),
            Step::ExpectState(Box::new(move |studio, window, cx| {
                let content = std::fs::read_to_string(zshrc_path()).expect("读取 ~/.zshrc");
                assert!(
                    content.contains(&expected_path_line(studio, cx)),
                    "开启后 ~/.zshrc 应含手抄行：{content:?}"
                );
                expect_line_value(window);
            })),
            Step::Snapshot("toggle-on"),
            click("关闭 PATH 开关", id(TOGGLE_ID)),
            settle_when("开关移除完成", |studio, _, cx| {
                let page = settings_state(studio).read(cx);
                page.path_enabled() == Some(false) && !page.path_busy()
            }),
            Step::ExpectState(Box::new(move |_, window, _| {
                let content = std::fs::read_to_string(zshrc_path()).expect("读取 ~/.zshrc");
                assert!(
                    !content.contains(MARKER),
                    "关闭后 ~/.zshrc 不应残留标记：{content:?}"
                );
                expect_line_value(window);
            })),
            Step::Snapshot("toggle-off-again"),
        ]);
        scenario("settings-forge-cli-path-toggle", steps)
    }
}

#[cfg(windows)]
mod windows {
    use std::sync::Arc;

    use forge_ui::pages::settings::UserPathStoreOverride;

    use super::user_path_support::MemoryUserPath;
    use super::*;

    const TOGGLE_ID: &str = "settings-path-toggle";
    const LINE_VALUE_ID: &str = "settings-path-line-value";
    const COPY_ID: &str = "settings-path-line";
    const HINT_ID: &str = "settings-path-line-hint";
    const PATH_KEY_ID: &str = "kv-key-将 Forge CLI 加入 PATH";

    fn path_settled(studio: &Studio, cx: &App) -> bool {
        let page = settings_state(studio).read(cx);
        page.path_enabled().is_some() && !page.path_busy()
    }

    fn expected_cli_dir(studio: &Studio, cx: &App) -> String {
        settings_state(studio)
            .read(cx)
            .effective_cli_dir()
            .expect("已定位 Forge CLI 时有生效目录")
            .display()
            .to_string()
    }

    fn stored(cx: &App) -> Option<String> {
        cx.global::<UserPathStoreOverride>()
            .0
            .read_raw()
            .expect("读注入的用户 PATH 存储")
    }

    /// 手抄行：值列在场且与复制按钮同行；下一行是终端提示。
    fn expect_line_and_hint(window: &Window) {
        let value = window.find(ElementId::from(LINE_VALUE_ID)).bounds();
        let copy = window.find(ElementId::from(COPY_ID)).bounds();
        assert!(
            copy.right() > value.right() && copy.bottom() <= value.bottom() + px(8.),
            "手抄行复制按钮应在场且位于值列右侧同行：value={value:?} copy={copy:?}"
        );
        let hint = window.find(ElementId::from(HINT_ID));
        assert!(hint.visible(), "终端提示行可见");
        assert!(
            hint.bounds().top() >= value.top(),
            "终端提示行应在手抄行下方：value={value:?} hint={:?}",
            hint.bounds()
        );
    }

    /// 根目录位（自动探测首选）放一个真能应答 `version` 的替身 CLI，定位级别为 forge-root-bin。
    fn write_forge_fixture() -> PathBuf {
        let exe = forge_infra::forge_home::forge_cli_path(&catalog::forge_home());
        std::fs::create_dir_all(exe.parent().expect("bin 目录")).expect("创建 bin 目录");
        let source = exe.with_extension("fixture.rs");
        std::fs::write(
            &source,
            "fn main() {\n    if std::env::args().nth(1).as_deref() == Some(\"version\") {\n        println!(\"0.5.0\");\n    }\n}\n",
        )
        .expect("写 CLI 夹具源码");
        let rustc = PathBuf::from(env!("CARGO"))
            .with_file_name(format!("rustc{}", std::env::consts::EXE_SUFFIX));
        let output = std::process::Command::new(rustc)
            .args([
                "--crate-name",
                "forge_cli_fixture",
                "--edition",
                "2021",
                "-o",
            ])
            .arg(&exe)
            .arg(&source)
            .output()
            .expect("编译 CLI 夹具");
        assert!(
            output.status.success(),
            "CLI 夹具编译失败：{}",
            String::from_utf8_lossy(&output.stderr)
        );
        std::fs::remove_file(&source).expect("清理 CLI 夹具源码");
        exe
    }

    pub(super) fn toggle_scenario() -> Scenario {
        let mut steps = viewport_steps();
        steps.push(Step::Act {
            describe: "回到自动探测默认态，根目录位放替身 CLI，并注入空的用户 PATH 存储",
            action: Box::new(|_, _, cx| {
                let _ = std::fs::remove_file(settings_file());
                write_forge_fixture();
                cx.set_global(UserPathStoreOverride(Arc::new(MemoryUserPath::new(None))));
            }),
        });
        steps.extend(open_settings_from_sidebar());
        steps.extend([
            settle_when("开关读写返回", |studio, window, cx| {
                visible(window, SAVE_ID) && path_settled(studio, cx)
            }),
            Step::ExpectState(Box::new(move |studio, window, cx| {
                let page = settings_state(studio);
                assert_eq!(
                    page.read(cx).path_enabled(),
                    Some(false),
                    "空用户 PATH 应为关闭"
                );
                assert_ne!(
                    window.find(ElementId::from(TOGGLE_ID)).disabled(),
                    Some(true),
                    "开关不应处于禁用态"
                );
                let cli_key = bounds_of(window, CLI_KEY_ID);
                let path_key = bounds_of(window, PATH_KEY_ID);
                assert!(
                    (cli_key.origin.x - path_key.origin.x).abs() <= px(0.5),
                    "PATH 标签列应与 Forge CLI 标签列对齐"
                );
                assert!(
                    path_key.origin.y > cli_key.origin.y,
                    "开关行应在 Forge CLI 行之下"
                );
                expect_line_and_hint(window);
            })),
            click("打开 PATH 开关", id(TOGGLE_ID)),
            settle_when("开关写入完成", |studio, _, cx| {
                let page = settings_state(studio).read(cx);
                page.path_enabled() == Some(true) && !page.path_busy()
            }),
            Step::ExpectState(Box::new(move |studio, window, cx| {
                let expected = expected_cli_dir(studio, cx);
                assert_eq!(
                    stored(cx).as_deref(),
                    Some(expected.as_str()),
                    "开启后用户 PATH 应只含生效 CLI 目录"
                );
                assert_eq!(
                    window.find(ElementId::from(TOGGLE_ID)).checked(),
                    Some(true),
                    "开关显示态 = 实际态"
                );
                expect_line_and_hint(window);
            })),
            Step::Snapshot("toggle-on"),
            click("关闭 PATH 开关", id(TOGGLE_ID)),
            settle_when("开关移除完成", |studio, _, cx| {
                let page = settings_state(studio).read(cx);
                page.path_enabled() == Some(false) && !page.path_busy()
            }),
            Step::ExpectState(Box::new(move |_, window, cx| {
                assert_eq!(
                    stored(cx).as_deref(),
                    Some(""),
                    "关闭后用户 PATH 唯一条目移除，留空串"
                );
                assert_eq!(
                    window.find(ElementId::from(TOGGLE_ID)).checked(),
                    Some(false)
                );
                expect_line_and_hint(window);
            })),
            Step::Snapshot("toggle-off-again"),
        ]);
        scenario("settings-forge-cli-path-toggle", steps)
    }
}

struct WalkHomeProbe(PathBuf);

impl WalkHomeProbe {
    fn current() -> Self {
        Self(catalog::forge_home())
    }
}

impl EnvProbe for WalkHomeProbe {
    fn env_var(&self, name: &str) -> Option<String> {
        match name {
            "FORGE_HOME" | "HOME" | "USERPROFILE" => Some(self.0.display().to_string()),
            _ => None,
        }
    }

    fn path_exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn cwd(&self) -> PathBuf {
        self.0.clone()
    }
}

fn expect_forge_home_conflict(
    studio: &Studio,
    window: &Window,
    cx: &App,
    secondary_root: &Path,
) {
    let page = settings_state(studio).read(cx);
    let active_root = catalog::forge_home();
    let active_db = forge_db_path(&active_root);
    let secondary_db = forge_db_path(secondary_root);
    assert_eq!(page.active_forge_home(), active_root.as_path());
    assert_eq!(page.active_db_path(), active_db);
    assert!(
        page.forge_db_candidates().len() >= 2,
        "多库共存时应探测到至少两个 forge.db 候选"
    );
    let warning = page
        .forge_home_conflict_warning()
        .expect("多库共存时应显式提示冲突告警");
    assert!(
        warning.contains(&active_db.display().to_string()),
        "冲突告警应包含当前所读库路径：{warning}"
    );
    assert!(
        warning.contains(&secondary_db.display().to_string()),
        "冲突告警应包含冲突候选库路径：{warning}"
    );
    assert!(visible(window, FORGE_HOME_ACTIVE_ID));
    assert!(visible(window, FORGE_DB_PATH_ID));
    assert!(visible(window, FORGE_HOME_CONFLICT_ID));
    assert!(
        bounds_of(window, FORGE_HOME_CONFLICT_ID).origin.y
            < bounds_of(window, FORGE_HOME_ACTIVE_ID).origin.y,
        "多库冲突告警应位于当前数据目录行之上"
    );
    assert_eq!(page.forge_home_input_value(cx), "");
    assert!(page.forge_home_error().is_none() && page.forge_home_save_enabled());
}

fn expect_forge_home_switched(studio: &Studio, window: &Window, cx: &App, target: &Path) {
    let probe = WalkHomeProbe::current();
    let page = settings_state(studio).read(cx);
    assert_eq!(
        read_global_pointer(&probe).expect("读取全局根指针"),
        Some(target.to_path_buf())
    );
    assert!(global_pointer_path(&probe).exists());
    assert_eq!(page.forge_home_input_value(cx), target.display().to_string());
    assert!(page.forge_home_error().is_none());
    assert_eq!(
        page.pending_forge_home(),
        None,
        "FORGE_HOME 环境变量优先于根指针：重启后仍用环境根，不显示待生效值"
    );
    assert!(
        !visible(window, FORGE_HOME_PENDING_ID) && !visible(window, FORGE_DB_PENDING_ID),
        "待生效提示不应出现"
    );
    assert!(visible(window, FORGE_HOME_STATUS_ID));
    let warning = page
        .forge_home_conflict_warning()
        .expect("切换后多库共存仍应保留冲突告警");
    assert!(
        warning.contains(&page.active_db_path().display().to_string()),
        "切换后冲突告警仍应指明当前所读库路径：{warning}"
    );
}

fn forge_home_conflict_and_switch_scenario() -> Scenario {
    let secondary_root = Rc::new(RefCell::new(None::<PathBuf>));
    let target_root = Rc::new(RefCell::new(None::<PathBuf>));
    let secondary_seed = Rc::clone(&secondary_root);
    let secondary_expect = Rc::clone(&secondary_root);
    let secondary_cleanup = Rc::clone(&secondary_root);
    let target_seed = Rc::clone(&target_root);
    let target_input = Rc::clone(&target_root);
    let target_settle = Rc::clone(&target_root);
    let target_expect = Rc::clone(&target_root);

    let mut steps = viewport_steps();
    steps.push(Step::Act {
        describe: "隔离预置第二候选 forge.db 并清空全局根指针",
        action: Box::new(move |_, _, _| {
            let probe = WalkHomeProbe::current();
            clear_global_pointer(&probe).expect("清理全局根指针");
            let secondary = user_default_root(&probe);
            let secondary_db = forge_db_path(&secondary);
            std::fs::create_dir_all(secondary_db.parent().expect("模拟第二库目录"))
                .expect("创建模拟第二库目录");
            std::fs::write(&secondary_db, b"").expect("写入模拟第二库占位文件");
            *secondary_seed.borrow_mut() = Some(secondary);
            *target_seed.borrow_mut() = Some(catalog::forge_home().join("switched-forge-home"));
        }),
    });
    steps.extend(open_settings_from_sidebar());
    steps.push(settle_when(
        "forge_home 快照与多库冲突告警就绪",
        |studio, window, cx| {
            let page = settings_state(studio).read(cx);
            page.forge_home_ready()
                && visible(window, FORGE_HOME_ACTIVE_ID)
                && visible(window, FORGE_HOME_CONFLICT_ID)
                && visible(window, FORGE_HOME_SAVE_ID)
        },
    ));
    steps.push(Step::ExpectState(Box::new(move |studio, window, cx| {
        let secondary = secondary_expect.borrow().clone().expect("预置第二候选目录");
        expect_forge_home_conflict(studio, window, cx, &secondary);
    })));
    steps.push(Step::Snapshot("conflict"));
    steps.push(Step::Act {
        describe: "输入目标绝对路径以切换 forge_home",
        action: Box::new(move |studio, window, cx| {
            let target = target_input
                .borrow()
                .as_ref()
                .expect("目标切换路径")
                .display()
                .to_string();
            let page = settings_state(studio.read(cx));
            page.update(cx, |page, cx| {
                page.set_forge_home_input(&target, window, cx);
            });
        }),
    });
    steps.push(click("点击保存全局根指针", id(FORGE_HOME_SAVE_ID)));
    steps.push(settle_when("全局根指针写入落盘", move |studio, _, cx| {
        let Some(target) = target_settle.borrow().clone() else {
            return false;
        };
        let probe = WalkHomeProbe::current();
        let page = settings_state(studio).read(cx);
        page.forge_home_save_enabled()
            && page.forge_home_input_value(cx) == target.display().to_string()
            && read_global_pointer(&probe).ok().flatten().as_deref() == Some(target.as_path())
    }));
    steps.push(Step::ExpectState(Box::new(move |studio, window, cx| {
        let target = target_expect.borrow().clone().expect("目标切换路径");
        expect_forge_home_switched(studio, window, cx, &target);
    })));
    steps.push(Step::Snapshot("switched"));
    steps.push(Step::Act {
        describe: "切换暗色主题取证",
        action: Box::new(|_, _, cx| Theme::change(ThemeMode::Dark, None, cx)),
    });
    steps.push(settle_when("暗色主题生效", |_, _, cx| {
        cx.theme().mode.is_dark()
    }));
    steps.push(Step::Snapshot("switched-dark"));
    steps.push(Step::Act {
        describe: "恢复亮色主题并清理隔离模拟文件",
        action: Box::new(move |_, _, cx| {
            Theme::change(ThemeMode::Light, None, cx);
            let probe = WalkHomeProbe::current();
            let _ = clear_global_pointer(&probe);
            if let Some(secondary) = secondary_cleanup.borrow().as_ref() {
                let _ = std::fs::remove_file(forge_db_path(secondary));
            }
        }),
    });
    steps.push(settle_when("亮色主题恢复", |_, _, cx| {
        !cx.theme().mode.is_dark()
    }));
    scenario("settings-forge-home-conflict-and-switch", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    #[cfg_attr(
        not(any(target_os = "macos", windows)),
        expect(unused_mut, reason = "开关场景仅 macOS / Windows 追加")
    )]
    let mut all = vec![
        default_scenario(),
        missing_path_scenario(),
        forge_home_conflict_and_switch_scenario(),
    ];
    #[cfg(target_os = "macos")]
    all.push(macos::toggle_scenario());
    #[cfg(windows)]
    all.push(windows::toggle_scenario());
    all
}
