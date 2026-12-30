//! 设置页「Forge CLI」卡：路径项回显、留空保存恢复自动探测、保存后集成页按新路径重扫。

#![expect(clippy::expect_used, reason = "夹具与断言失败即红，不静默降级")]
#![expect(clippy::panic, reason = "夹具与断言失败即红，不静默降级")]
#![expect(
    clippy::default_trait_access,
    reason = "装载器类型未经 crate 根 re-export，按既有壳测试口径写 Default"
)]

#[cfg(windows)]
#[path = "support/user_path.rs"]
mod user_path_support;

use std::path::Path;
use std::sync::Arc;

use forge_infra::forge_home::settings::{self, StudioSettings};
use forge_ui::Studio;
use forge_ui::integration_page::IntegrationPage;
use forge_ui::pages::project::tree_source::load_tree_rail;
use forge_ui::pages::settings::{
    SettingsPage, linux_path_command, path_line_hint, windows_path_command,
};
use forge_ui::pages::{NavTarget, PageId};
use forge_ui::studio_read::{list_projects, stderr_diag_sink};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext, WindowHandle};

fn open_studio(home: &Path, cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<Studio>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        forge_ui::apply_studio_theme(cx);
    });
    let mut entity = None;
    let window = cx.add_window(|window, cx| {
        let studio = cx.new(|cx| {
            Studio::with_loaders_at(
                home,
                Arc::new(|_, _| Default::default()),
                Arc::new(|root, reader| list_projects(root, &reader, stderr_diag_sink())),
                Arc::new(|_, _| Default::default()),
                Arc::new(|r, k| load_tree_rail(r, k, stderr_diag_sink())),
                cx,
            )
        });
        entity = Some(studio.clone());
        Root::new(studio, window, cx)
    });
    let studio = entity.expect("壳实体");
    cx.run_until_parked();
    (window, studio)
}

fn render(window: WindowHandle<Root>, cx: &mut TestAppContext) {
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .expect("渲染窗口");
    cx.run_until_parked();
}

fn navigate(
    studio: &Entity<Studio>,
    window: WindowHandle<Root>,
    cx: &mut TestAppContext,
    target: NavTarget,
) {
    studio.update(cx, |studio, _| studio.navigate(target, None));
    render(window, cx);
    render(window, cx);
}

fn page_view<T: 'static>(
    studio: &Entity<Studio>,
    window: WindowHandle<Root>,
    cx: &mut TestAppContext,
    page: PageId,
) -> Entity<T> {
    let mut previous = None;
    for _ in 0..5 {
        render(window, cx);
        let view = studio.read_with(cx, |studio, _| {
            studio
                .page_view(page)
                .expect("页面已挂载")
                .downcast::<T>()
                .expect("页面类型匹配")
        });
        if previous == Some(view.entity_id()) {
            return view;
        }
        previous = Some(view.entity_id());
    }
    panic!("页面视图未稳定");
}

fn click(window: WindowHandle<Root>, cx: &mut TestAppContext, id: &'static str) {
    render(window, cx);
    cx.update_window(window.into(), |_, window, cx| window.click(id, cx))
        .expect("点击");
    cx.run_until_parked();
}

fn set_input(
    settings: &Entity<SettingsPage>,
    window: WindowHandle<Root>,
    cx: &mut TestAppContext,
    text: &str,
) {
    cx.update_window(window.into(), |_, window, cx| {
        settings.update(cx, |page, cx| page.set_path_input(text, window, cx));
    })
    .expect("写入输入框");
    cx.run_until_parked();
}

fn wait_forge_cli_ready(settings: &Entity<SettingsPage>, cx: &mut TestAppContext) {
    for _ in 0..20 {
        if settings.read_with(cx, |page, _| page.forge_cli_ready()) {
            return;
        }
        cx.run_until_parked();
    }
    panic!("设置页装配读未返回");
}

fn write_executable(path: &Path) {
    std::fs::create_dir_all(path.parent().expect("父目录")).expect("建目录");
    #[cfg(not(windows))]
    {
        std::fs::write(
            path,
            "#!/bin/sh\nif [ \"$1\" = \"version\" ]; then echo '0.5.0'; exit 0; fi\nexit 1\n",
        )
        .expect("写可执行文件");
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("加执行位");
    }

    #[cfg(windows)]
    {
        let source = path.with_extension("fixture.rs");
        std::fs::write(
            &source,
            "fn main() {\n    if std::env::args().nth(1).as_deref() == Some(\"version\") {\n        println!(\"0.5.0\");\n    }\n}\n",
        )
        .expect("写 CLI 夹具源码");
        let rustc = std::path::PathBuf::from(env!("CARGO"))
            .with_file_name(format!("rustc{}", std::env::consts::EXE_SUFFIX));
        let output = std::process::Command::new(rustc)
            .args([
                "--crate-name",
                "forge_cli_fixture",
                "--edition",
                "2021",
                "-o",
            ])
            .arg(path)
            .arg(&source)
            .output()
            .expect("编译 CLI 夹具");
        assert!(
            output.status.success(),
            "CLI 夹具编译失败：{}",
            String::from_utf8_lossy(&output.stderr)
        );
        std::fs::remove_file(&source).expect("清理 CLI 夹具源码");
    }
}

#[gpui_kit::test]
fn settings_page_echoes_saved_path_and_restores_auto_detection(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().expect("forge 根");
    let home = home.path();
    let auto_exe = forge_infra::forge_home::forge_cli_path(home);
    write_executable(&auto_exe);
    let explicit = home.join("custom").join("forge-cli");
    write_executable(&explicit);
    settings::store(
        home,
        &StudioSettings {
            forge_cli_path: Some(explicit.clone()),
        },
    )
    .expect("预置设置");

    let (window, studio) = open_studio(home, cx);
    navigate(&studio, window, cx, NavTarget::Settings);
    let settings_page = page_view::<SettingsPage>(&studio, window, cx, PageId::Settings);
    wait_forge_cli_ready(&settings_page, cx);
    assert_eq!(
        settings_page.read_with(cx, SettingsPage::path_input_value),
        explicit.display().to_string(),
        "回显已保存值"
    );
    assert_eq!(
        settings_page.read_with(cx, |page, _| page.effective_path_label()),
        format!("当前生效：{}", explicit.display())
    );

    navigate(
        &studio,
        window,
        cx,
        NavTarget::AgentIntegration { highlight: None },
    );
    let integration = page_view::<IntegrationPage>(&studio, window, cx, PageId::Integration);
    assert_eq!(
        integration.read_with(cx, |page, _| page.env_exe()),
        Some(explicit.clone()),
        "集成页装配按显式路径"
    );

    navigate(&studio, window, cx, NavTarget::Settings);
    let settings_page = page_view::<SettingsPage>(&studio, window, cx, PageId::Settings);
    wait_forge_cli_ready(&settings_page, cx);
    set_input(&settings_page, window, cx, "");
    assert!(
        settings_page.read_with(cx, |page, _| page.forge_cli_ready()),
        "装配读返回后才允许改输入框"
    );
    click(window, cx, "settings-forge-cli-save");
    let settings_page = page_view::<SettingsPage>(&studio, window, cx, PageId::Settings);
    assert_eq!(
        settings_page.read_with(cx, SettingsPage::path_input_value),
        "",
        "留空保存后输入框保持为空"
    );
    assert_eq!(
        settings_page.read_with(cx, |page, _| page.effective_path_label()),
        format!("当前生效：{}", auto_exe.display()),
        "留空保存后当前生效改为自动探测命中项"
    );
    assert_eq!(
        settings::load(home).0.forge_cli_path,
        None,
        "studio-settings.json 为 forge_cli_path: null"
    );
    assert_eq!(
        integration.read_with(cx, |page, _| page.env_exe()),
        Some(auto_exe.clone()),
        "保存后集成页立即按新路径重扫"
    );
}

#[gpui_kit::test]
fn settings_page_saves_new_path_and_integration_rescans(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().expect("forge 根");
    let home = home.path();
    let auto_exe = forge_infra::forge_home::forge_cli_path(home);
    write_executable(&auto_exe);
    let explicit = home.join("custom").join("forge-cli");
    write_executable(&explicit);

    let (window, studio) = open_studio(home, cx);
    navigate(
        &studio,
        window,
        cx,
        NavTarget::AgentIntegration { highlight: None },
    );
    let integration = page_view::<IntegrationPage>(&studio, window, cx, PageId::Integration);
    assert_eq!(
        integration.read_with(cx, |page, _| page.env_exe()),
        Some(auto_exe.clone()),
        "装配期自动探测"
    );

    navigate(&studio, window, cx, NavTarget::Settings);
    let settings_page = page_view::<SettingsPage>(&studio, window, cx, PageId::Settings);
    wait_forge_cli_ready(&settings_page, cx);
    assert_eq!(
        settings_page.read_with(cx, SettingsPage::path_input_value),
        "",
        "未保存时输入框为空"
    );
    set_input(&settings_page, window, cx, &explicit.display().to_string());
    click(window, cx, "settings-forge-cli-save");
    let settings_page = page_view::<SettingsPage>(&studio, window, cx, PageId::Settings);

    assert_eq!(
        settings::load(home).0.forge_cli_path,
        Some(explicit.clone()),
        "新路径落盘"
    );
    assert_eq!(
        settings_page.read_with(cx, |page, _| page.effective_path_label()),
        format!("当前生效：{}", explicit.display())
    );
    let cli_dir = explicit.parent().expect("显式 CLI 所在目录").to_path_buf();
    #[cfg(windows)]
    let expected_line = windows_path_command(&cli_dir);
    #[cfg(all(unix, not(target_os = "macos")))]
    let expected_line = linux_path_command(&cli_dir);
    #[cfg(target_os = "macos")]
    let expected_line = forge_infra::forge_home::zshrc::path_line(&cli_dir);
    assert_eq!(
        settings_page.read_with(cx, |page, _| page.path_line_command()),
        Some(expected_line),
        "「加入 PATH」手抄行应随显式设置的 CLI 目录"
    );
    assert_eq!(
        integration.read_with(cx, |page, _| page.env_exe()),
        Some(explicit.clone()),
        "保存后集成页按新路径重扫"
    );
}

mod path_validation {
    use gpui_kit::base::test_support::ElementSnapshot;

    use super::*;

    const SAVE_ID: &str = "settings-forge-cli-save";
    const ERROR_ID: &str = "settings-forge-cli-path-error";
    const EFFECTIVE_ID: &str = "settings-forge-cli-effective";

    fn open_settings(
        forge_root: &Path,
        cx: &mut TestAppContext,
    ) -> (WindowHandle<Root>, Entity<SettingsPage>) {
        let (window, studio) = open_studio(forge_root, cx);
        navigate(&studio, window, cx, NavTarget::Settings);
        let page = page_view::<SettingsPage>(&studio, window, cx, PageId::Settings);
        (window, page)
    }

    fn wait_check_settled(
        page: &Entity<SettingsPage>,
        window: WindowHandle<Root>,
        cx: &mut TestAppContext,
    ) {
        for _ in 0..20 {
            let settled = page.read_with(cx, |page, _| {
                page.path_error().is_some() || page.save_enabled()
            });
            render(window, cx);
            if settled {
                return;
            }
        }
        panic!("路径校验未返回");
    }

    fn find(
        window: WindowHandle<Root>,
        cx: &mut TestAppContext,
        id: &'static str,
    ) -> Option<ElementSnapshot> {
        cx.update_window(window.into(), |_, window, _| window.try_find(id))
            .expect("查找元素")
    }

    fn save_disabled(window: WindowHandle<Root>, cx: &mut TestAppContext) -> Option<bool> {
        find(window, cx, SAVE_ID).expect("保存按钮在场").disabled()
    }

    fn settings_file(forge_root: &Path) -> Option<Vec<u8>> {
        std::fs::read(forge_root.join(settings::FILE_NAME)).ok()
    }

    #[gpui_kit::test]
    fn missing_path_shows_error_disables_save_and_keeps_stored_value(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().expect("forge 根");
        let home = home.path();
        let saved = home.join("custom").join("forge-cli");
        write_executable(&saved);
        settings::store(
            home,
            &StudioSettings {
                forge_cli_path: Some(saved.clone()),
            },
        )
        .expect("预置设置");
        let before = settings_file(home);

        let (window, page) = open_settings(home, cx);
        wait_forge_cli_ready(&page, cx);
        let missing = home.join("custom").join("missing-cli");
        set_input(&page, window, cx, &missing.display().to_string());
        wait_check_settled(&page, window, cx);
        assert_eq!(
            page.read_with(cx, |page, _| page.path_error()),
            Some("路径不存在")
        );
        assert!(
            find(window, cx, ERROR_ID).is_some_and(|snapshot| snapshot.visible()),
            "校验失败时值列下一行显示「路径不存在」错误行"
        );
        assert!(
            find(window, cx, EFFECTIVE_ID).is_none(),
            "错误行取代「当前生效」"
        );
        assert_eq!(save_disabled(window, cx), Some(true), "校验失败时保存禁用");
        assert_eq!(
            page.read_with(cx, SettingsPage::path_input_value),
            missing.display().to_string(),
            "输入保留，不清空不回滚"
        );

        click(window, cx, SAVE_ID);
        cx.run_until_parked();
        assert_eq!(settings_file(home), before, "studio-settings.json 未变");
        assert_eq!(
            settings::load(home).0.forge_cli_path,
            Some(saved.clone()),
            "旧值仍在磁盘"
        );
        assert_eq!(
            page.read_with(cx, SettingsPage::path_input_value),
            missing.display().to_string(),
            "触发保存后输入仍保留"
        );

        set_input(&page, window, cx, &saved.display().to_string());
        wait_check_settled(&page, window, cx);
        assert_eq!(
            page.read_with(cx, |page, _| page.path_error()),
            None,
            "修正后提示消失"
        );
        assert!(find(window, cx, ERROR_ID).is_none(), "错误行消失");
        assert!(
            find(window, cx, EFFECTIVE_ID).is_some_and(|snapshot| snapshot.visible()),
            "次行回到「当前生效」"
        );
        assert!(
            page.read_with(cx, |page, _| page.save_enabled()),
            "修正后保存可用"
        );
        assert_ne!(save_disabled(window, cx), Some(true), "保存按钮不再禁用");
    }

    #[gpui_kit::test]
    fn relative_path_shows_error_and_never_writes(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().expect("forge 根");
        let home = home.path();
        let before = settings_file(home);

        let (window, page) = open_settings(home, cx);
        wait_forge_cli_ready(&page, cx);
        set_input(&page, window, cx, "bin/forge");
        wait_check_settled(&page, window, cx);
        assert_eq!(
            page.read_with(cx, |page, _| page.path_error()),
            Some("请填绝对路径")
        );
        assert!(
            find(window, cx, ERROR_ID).is_some_and(|snapshot| snapshot.visible()),
            "相对路径显示「请填绝对路径」错误行"
        );
        assert_eq!(save_disabled(window, cx), Some(true), "相对路径时保存禁用");

        click(window, cx, SAVE_ID);
        cx.run_until_parked();
        assert_eq!(settings_file(home), before, "相对路径不落盘");
        assert_eq!(
            page.read_with(cx, SettingsPage::path_input_value),
            "bin/forge",
            "输入保留"
        );
    }

    #[gpui_kit::test]
    fn non_forge_executable_shows_error_and_disables_save(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().expect("forge 根");
        let home = home.path();
        let foreign = home.join("custom").join("forge");
        std::fs::create_dir_all(foreign.parent().expect("父目录")).expect("建目录");
        std::fs::write(&foreign, "#!/bin/sh\necho 'forge Version: 0.2.0'\nexit 2\n")
            .expect("写同名外部二进制");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&foreign, std::fs::Permissions::from_mode(0o755))
                .expect("加执行位");
        }
        let before = settings_file(home);

        let (window, page) = open_settings(home, cx);
        wait_forge_cli_ready(&page, cx);
        set_input(&page, window, cx, &foreign.display().to_string());
        wait_check_settled(&page, window, cx);
        assert_eq!(
            page.read_with(cx, |page, _| page.path_error()),
            Some("这不是 Forge CLI"),
            "同名外部二进制须即时提示「这不是 Forge CLI」"
        );
        assert!(
            find(window, cx, ERROR_ID).is_some_and(|snapshot| snapshot.visible()),
            "显示身份校验错误行"
        );
        assert_eq!(
            save_disabled(window, cx),
            Some(true),
            "身份校验失败时保存禁用"
        );

        click(window, cx, SAVE_ID);
        cx.run_until_parked();
        assert_eq!(settings_file(home), before, "非 Forge CLI 不得落盘");
    }
}

#[cfg(target_os = "macos")]
mod path_toggle {
    use forge_infra::forge_home::zshrc::{self, MARKER};
    use forge_ui::pages::settings::ZshrcHomeOverride;
    use gpui_kit::base::test_support::{ElementSnapshot, TextSnapshot};
    use gpui_kit::component::WindowExt as _;

    use super::*;

    const TOGGLE_ID: &str = "settings-path-toggle";
    const LINE_VALUE_ID: &str = "settings-path-line-value";

    fn set_home(home: Option<&Path>, cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_global(ZshrcHomeOverride(home.map(Path::to_path_buf))));
    }

    fn open_settings(
        forge_root: &Path,
        cx: &mut TestAppContext,
    ) -> (WindowHandle<Root>, Entity<SettingsPage>) {
        let (window, studio) = open_studio(forge_root, cx);
        navigate(&studio, window, cx, NavTarget::Settings);
        let page = page_view::<SettingsPage>(&studio, window, cx, PageId::Settings);
        wait_forge_cli_ready(&page, cx);
        wait_path_settled(&page, cx);
        (window, page)
    }

    fn wait_path_settled(page: &Entity<SettingsPage>, cx: &mut TestAppContext) {
        for _ in 0..40 {
            let settled = page.read_with(cx, |page, _| {
                page.path_enabled().is_some() && !page.path_busy()
            });
            if settled {
                return;
            }
            cx.run_until_parked();
        }
        panic!("PATH 开关读写未返回");
    }

    fn render(window: WindowHandle<Root>, cx: &mut TestAppContext) -> Vec<TextSnapshot> {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            gpui_kit::base::test_support::texts(window)
        })
        .expect("渲染窗口")
    }

    fn find(
        window: WindowHandle<Root>,
        cx: &mut TestAppContext,
        id: &'static str,
    ) -> Option<ElementSnapshot> {
        cx.update_window(window.into(), |_, window, _| window.try_find(id))
            .expect("查找元素")
    }

    fn toggle(
        window: WindowHandle<Root>,
        page: &Entity<SettingsPage>,
        cx: &mut TestAppContext,
    ) -> bool {
        click(window, cx, TOGGLE_ID);
        wait_path_settled(page, cx);
        page.read_with(cx, |page, _| page.path_enabled())
            .expect("读写返回后开关有确定态")
    }

    fn marker_lines(content: &str) -> Vec<&str> {
        content
            .lines()
            .filter(|line| line.contains(MARKER))
            .collect()
    }

    #[gpui_kit::test]
    fn path_toggle_writes_and_removes_marker_line_idempotently(cx: &mut TestAppContext) {
        let user_home = tempfile::tempdir().expect("HOME");
        let forge_root = tempfile::tempdir().expect("forge 根");
        let zshrc_path = user_home.path().join(".zshrc");
        std::fs::write(&zshrc_path, "# existing\n").expect("预置 ~/.zshrc");
        set_home(Some(user_home.path()), cx);

        let (window, page) = open_settings(forge_root.path(), cx);
        assert_eq!(
            page.read_with(cx, |page, _| page.path_enabled()),
            Some(false),
            "无标记行时为关"
        );
        render(window, cx);
        assert_eq!(
            find(window, cx, TOGGLE_ID).expect("开关在场").checked(),
            Some(false),
            "开关显示态 = 实际态"
        );
        assert_eq!(
            find(window, cx, LINE_VALUE_ID).map(|snapshot| snapshot.visible()),
            Some(true),
            "手抄行常显，与开关状态无关"
        );

        assert!(toggle(window, &page, cx), "开启后重读为开");
        render(window, cx);
        assert_eq!(
            find(window, cx, TOGGLE_ID).expect("开关在场").checked(),
            Some(true)
        );
        let content = std::fs::read_to_string(&zshrc_path).expect("读 ~/.zshrc");
        assert!(content.contains("# existing\n"), "原内容保留");
        assert_eq!(
            marker_lines(&content),
            vec![zshrc::path_line(forge_root.path()).as_str()],
            "写入的标记行即 zshrc::path_line，与手抄行同源"
        );

        assert!(!toggle(window, &page, cx), "关闭后重读为关");
        assert_eq!(
            std::fs::read_to_string(&zshrc_path).expect("读 ~/.zshrc"),
            "# existing\n",
            "只移除标记行"
        );

        assert!(toggle(window, &page, cx), "再次开启");
        assert!(!toggle(window, &page, cx), "再次关闭");
        assert!(toggle(window, &page, cx), "第三次开启");
        let content = std::fs::read_to_string(&zshrc_path).expect("读 ~/.zshrc");
        assert_eq!(marker_lines(&content).len(), 1, "反复开启不重复追加");
        assert_eq!(content.matches("# existing").count(), 1, "原内容不被复制");
    }

    #[gpui_kit::test]
    fn path_toggle_reports_missing_home_without_writing(cx: &mut TestAppContext) {
        let user_home = tempfile::tempdir().expect("HOME");
        let forge_root = tempfile::tempdir().expect("forge 根");
        set_home(Some(user_home.path()), cx);
        let (window, page) = open_settings(forge_root.path(), cx);
        assert_eq!(
            page.read_with(cx, |page, _| page.path_enabled()),
            Some(false),
            ".zshrc 缺失时读回关且开关可用"
        );

        set_home(None, cx);
        assert!(!toggle(window, &page, cx), "失败后保持操作前实际态");
        let toasts = cx
            .update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                window.notifications(cx).len()
            })
            .expect("读 toast");
        assert_eq!(toasts, 1, "失败弹错误 toast，成功不弹");
        assert_eq!(
            page.read_with(cx, |page, _| page.path_enabled()),
            Some(false),
            "失败后开关回到可用态且保持实际态"
        );
        assert!(
            !user_home.path().join(".zshrc").exists(),
            "失败不得创建 ~/.zshrc"
        );
    }
}

#[cfg(windows)]
mod path_toggle {
    use forge_ui::pages::settings::UserPathStoreOverride;
    use gpui_kit::base::test_support::ElementSnapshot;
    use gpui_kit::component::WindowExt as _;

    use super::user_path_support::MemoryUserPath;
    use super::*;

    const TOGGLE_ID: &str = "settings-path-toggle";
    const LINE_VALUE_ID: &str = "settings-path-line-value";
    const HINT_ID: &str = "settings-path-line-hint";
    const EXISTING: &str = r"C:\Windows";

    fn set_store(store: Arc<MemoryUserPath>, cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_global(UserPathStoreOverride(store)));
    }

    fn open_settings(
        forge_root: &Path,
        cx: &mut TestAppContext,
    ) -> (WindowHandle<Root>, Entity<SettingsPage>) {
        let (window, studio) = open_studio(forge_root, cx);
        navigate(&studio, window, cx, NavTarget::Settings);
        let page = page_view::<SettingsPage>(&studio, window, cx, PageId::Settings);
        wait_forge_cli_ready(&page, cx);
        wait_path_settled(&page, cx);
        (window, page)
    }

    fn wait_path_settled(page: &Entity<SettingsPage>, cx: &mut TestAppContext) {
        for _ in 0..40 {
            let settled = page.read_with(cx, |page, _| {
                page.path_enabled().is_some() && !page.path_busy()
            });
            if settled {
                return;
            }
            cx.run_until_parked();
        }
        panic!("PATH 开关读写未返回");
    }

    fn find(
        window: WindowHandle<Root>,
        cx: &mut TestAppContext,
        id: &'static str,
    ) -> Option<ElementSnapshot> {
        cx.update_window(window.into(), |_, window, _| window.try_find(id))
            .expect("查找元素")
    }

    fn toggle(
        window: WindowHandle<Root>,
        page: &Entity<SettingsPage>,
        cx: &mut TestAppContext,
    ) -> bool {
        click(window, cx, TOGGLE_ID);
        wait_path_settled(page, cx);
        page.read_with(cx, |page, _| page.path_enabled())
            .expect("读写返回后开关有确定态")
    }

    fn forge_root_with_cli() -> tempfile::TempDir {
        let home = tempfile::tempdir().expect("forge 根");
        write_executable(&forge_infra::forge_home::forge_cli_path(home.path()));
        home
    }

    #[gpui_kit::test]
    fn path_toggle_writes_and_removes_cli_dir_in_user_path(cx: &mut TestAppContext) {
        let home = forge_root_with_cli();
        let store = Arc::new(MemoryUserPath::new(Some(EXISTING.to_owned())));
        set_store(Arc::clone(&store), cx);
        let (window, page) = open_settings(home.path(), cx);
        let cli_dir = page
            .read_with(cx, |page, _| page.effective_cli_dir())
            .expect("已定位 Forge CLI 时有生效目录");
        assert_eq!(
            page.read_with(cx, |page, _| page.path_enabled()),
            Some(false),
            "用户 PATH 不含 CLI 目录时为关"
        );
        render(window, cx);
        assert_eq!(
            find(window, cx, TOGGLE_ID).expect("开关在场").checked(),
            Some(false),
            "开关显示态 = 实际态"
        );
        assert_eq!(
            find(window, cx, LINE_VALUE_ID).map(|snapshot| snapshot.visible()),
            Some(true),
            "手抄行常显作兜底"
        );
        assert_eq!(
            find(window, cx, HINT_ID).map(|snapshot| snapshot.visible()),
            Some(true),
            "手抄行下常显终端提示"
        );

        assert!(toggle(window, &page, cx), "开启后重读为开");
        assert_eq!(
            store.raw(),
            Some(format!("{EXISTING};{}", cli_dir.display())),
            "只追加生效 CLI 目录，原有条目前置保留"
        );
        assert!(!toggle(window, &page, cx), "关闭后重读为关");
        assert_eq!(store.raw(), Some(EXISTING.to_owned()), "只移除 CLI 目录");

        assert!(toggle(window, &page, cx), "再次开启");
        assert!(!toggle(window, &page, cx), "再次关闭");
        assert_eq!(
            store.raw(),
            Some(EXISTING.to_owned()),
            "反复开关不残留、不重复追加"
        );
    }

    #[gpui_kit::test]
    fn path_toggle_reports_write_failure_and_keeps_actual_state(cx: &mut TestAppContext) {
        let home = forge_root_with_cli();
        set_store(Arc::new(MemoryUserPath::new(Some(EXISTING.to_owned()))), cx);
        let (window, page) = open_settings(home.path(), cx);
        assert_eq!(
            page.read_with(cx, |page, _| page.path_enabled()),
            Some(false)
        );

        let failing = Arc::new(MemoryUserPath::failing());
        set_store(Arc::clone(&failing), cx);
        assert!(!toggle(window, &page, cx), "失败后保持操作前实际态");
        assert_eq!(failing.writes(), 1, "失败的那次写入已尝试");
        let toasts = cx
            .update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                window.notifications(cx).len()
            })
            .expect("读 toast");
        assert_eq!(toasts, 1, "失败弹错误 toast，成功不弹");
        assert_eq!(
            page.read_with(cx, |page, _| page.path_enabled()),
            Some(false),
            "失败后开关回到可用态且保持实际态"
        );
        render(window, cx);
        assert_eq!(
            find(window, cx, TOGGLE_ID).expect("开关在场").checked(),
            Some(false)
        );
    }
}

#[test]
fn windows_path_command_takes_cli_directory() {
    assert_eq!(
        windows_path_command(Path::new(r"C:\Users\dev\.forge\bin")),
        r"[Environment]::SetEnvironmentVariable('Path', [Environment]::GetEnvironmentVariable('Path','User') + ';C:\Users\dev\.forge\bin', 'User')"
    );
}

#[gpui_kit::test]
fn path_line_hint_row_sits_below_command_on_hand_copy_platforms(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().expect("forge 根");
    let home = home.path();
    write_executable(&forge_infra::forge_home::forge_cli_path(home));

    let (window, studio) = open_studio(home, cx);
    navigate(&studio, window, cx, NavTarget::Settings);
    let settings_page = page_view::<SettingsPage>(&studio, window, cx, PageId::Settings);
    wait_forge_cli_ready(&settings_page, cx);
    render(window, cx);

    let (line_top, hint) = cx
        .update_window(window.into(), |_, window, _| {
            let line_top = window
                .try_find("settings-path-line-value")
                .expect("手抄行在场")
                .bounds()
                .top();
            let hint = window
                .try_find("settings-path-line-hint")
                .map(|snapshot| (snapshot.visible(), snapshot.bounds()));
            (line_top, hint)
        })
        .expect("渲染窗口");
    match path_line_hint() {
        Some(_) => {
            let (visible, bounds) = hint.expect("手抄行下方有终端提示行");
            assert!(visible, "终端提示行可见");
            assert!(bounds.top() >= line_top, "终端提示行在手抄行下方");
        }
        None => assert_eq!(hint, None, "macOS 由开关代写，无终端提示行"),
    }
}

#[test]
fn linux_path_command_takes_cli_directory() {
    assert_eq!(
        linux_path_command(Path::new("/home/dev/.forge/bin")),
        r#"export PATH="/home/dev/.forge/bin:$PATH""#
    );
}

mod pending_forge_home {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use forge_infra::ports::EnvProbe;
    use gpui_kit::WindowHandle;

    use super::*;

    struct HomeProbe {
        home: PathBuf,
        vars: BTreeMap<&'static str, String>,
    }

    impl EnvProbe for HomeProbe {
        fn env_var(&self, name: &str) -> Option<String> {
            if name == "USERPROFILE" {
                return Some(self.home.display().to_string());
            }
            self.vars.get(name).cloned()
        }

        fn path_exists(&self, _: &Path) -> bool {
            false
        }

        fn cwd(&self) -> PathBuf {
            self.home.clone()
        }
    }

    fn frame(window: WindowHandle<Root>, cx: &mut TestAppContext) {
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .expect("渲染设置页");
        cx.run_until_parked();
    }

    fn wait_for(
        window: WindowHandle<Root>,
        cx: &mut TestAppContext,
        what: &str,
        ready: impl Fn(&gpui_kit::Window) -> bool,
    ) {
        for _ in 0..60 {
            frame(window, cx);
            let done = cx
                .update_window(window.into(), |_, window, _| ready(window))
                .expect("读设置页");
            if done {
                return;
            }
        }
        panic!("{what} 未收敛");
    }

    fn visible(window: &gpui_kit::Window, id: &'static str) -> bool {
        window
            .try_find(gpui_kit::ElementId::from(id))
            .is_some_and(|element| element.visible())
    }

    fn type_into(window: WindowHandle<Root>, cx: &mut TestAppContext, text: &str) {
        cx.update_window(window.into(), |_, window, cx| {
            window.click("settings-forge-home-input", cx);
            window.press("ctrl-a", cx);
            window.input(text, cx);
            window.press("enter", cx);
        })
        .expect("输入目标根");
        cx.run_until_parked();
    }

    fn click_save(window: WindowHandle<Root>, cx: &mut TestAppContext) {
        cx.update_window(window.into(), |_, window, cx| {
            window.click("settings-forge-home-save", cx);
        })
        .expect("点击保存");
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn saving_pointer_shows_pending_root_until_it_equals_current(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            forge_ui::apply_studio_theme(cx);
        });
        let tmp = tempfile::tempdir().expect("临时目录");
        let current_root = tmp.path().join("current");
        let target = tmp.path().join("switched");
        let probe = Arc::new(HomeProbe {
            home: tmp.path().join("home"),
            vars: BTreeMap::new(),
        });
        let window = cx.add_window(|window, cx| {
            Root::new(
                SettingsPage::with_probe(current_root.clone(), probe, window, cx),
                window,
                cx,
            )
        });

        wait_for(window, cx, "forge_home 快照就绪", |window| {
            visible(window, "settings-forge-home-save")
        });
        let pending_before = cx
            .update_window(window.into(), |_, window, _| {
                visible(window, "settings-forge-home-pending")
            })
            .expect("读设置页");
        assert!(!pending_before, "未切换时不显示待生效值");

        type_into(window, cx, &target.display().to_string());
        click_save(window, cx);
        wait_for(window, cx, "待生效新根出现", |window| {
            visible(window, "settings-forge-home-pending")
        });
        cx.update_window(window.into(), |_, window, _| {
            for id in [
                "settings-forge-home-pending",
                "settings-forge-home-pending-note",
                "settings-forge-db-pending",
            ] {
                assert!(
                    visible(window, id),
                    "{id} 应在场：待生效根 / 说明 / 待生效库路径"
                );
            }
        })
        .expect("读待生效行");

        type_into(window, cx, &current_root.display().to_string());
        click_save(window, cx);
        wait_for(
            window,
            cx,
            "待生效值随新根等于当前根而消失",
            |window| !visible(window, "settings-forge-home-pending"),
        );
    }
}
