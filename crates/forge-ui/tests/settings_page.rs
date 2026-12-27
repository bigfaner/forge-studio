//! 设置页「Forge CLI」卡：路径项回显、留空保存恢复自动探测、保存后集成页按新路径重扫。

#![expect(clippy::expect_used, reason = "夹具与断言失败即红，不静默降级")]
#![expect(clippy::panic, reason = "夹具与断言失败即红，不静默降级")]
#![expect(
    clippy::default_trait_access,
    reason = "装载器类型未经 crate 根 re-export，按既有壳测试口径写 Default"
)]

use std::path::Path;
use std::sync::Arc;

use forge_infra::forge_home::settings::{self, StudioSettings};
use forge_ui::Studio;
use forge_ui::integration_page::IntegrationPage;
use forge_ui::pages::project::tree_source::load_tree_rail;
use forge_ui::pages::settings::SettingsPage;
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
    std::fs::write(path, "#!/bin/sh\n").expect("写可执行文件");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("加执行位");
    }
}

#[gpui_kit::test]
fn settings_page_echoes_saved_path_and_restores_auto_detection(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().expect("forge 根");
    let home = home.path();
    let auto_exe = home.join("bin").join("forge");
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
    let auto_exe = home.join("bin").join("forge");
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
    assert_eq!(
        integration.read_with(cx, |page, _| page.env_exe()),
        Some(explicit.clone()),
        "保存后集成页按新路径重扫"
    );
}
