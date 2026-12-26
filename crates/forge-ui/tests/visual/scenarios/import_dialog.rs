//! 导入对话框走查：入口与结构（spec G2-01/02/03/14）与预览 / 名称警告 /
//! 成功 / 失败态（G2-05/06/07/09/10）。

use std::cell::Cell;
use std::io::Write as _;
use std::net::TcpListener;
use std::rc::Rc;

use super::support::{
    capability_home, click, click_sidebar, page_of, page_text, preset_walk_skill, scenario,
    select_skill,
};
use forge_ui::common::widgets::ImportSpec;
use forge_ui::experts_page::ExpertsPage;
use forge_ui::pages::PageId;
use forge_ui::skills_page::SkillsPage;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{App, ElementId, Keystroke, Modifiers, Window, px};

use crate::harness::{Scenario, Step, id, segment, settle_stable, settle_when};

fn visible(window: &Window, name: &str) -> bool {
    window
        .try_find(ElementId::from(name.to_owned()))
        .is_some_and(|element| element.visible() && element.bounds().size.height > px(0.))
}

fn is_tab(index: usize, element: &gpui_kit::base::test_support::ElementSnapshot) -> bool {
    element.path().iter().any(|id| id.to_string() == "import-source")
        && element
            .path()
            .iter()
            .any(|id| matches!(id, ElementId::Integer(n) if *n == index as u64))
}

fn tab_registered(window: &Window, index: usize) -> bool {
    window.elements().iter().any(|element| is_tab(index, element))
}

fn tab_selected(window: &Window, index: usize) -> bool {
    window
        .elements()
        .iter()
        .any(|element| is_tab(index, element) && element.selected() == Some(true))
}

fn expect_entry(prefix: &'static str, tabs: usize) -> Step {
    Step::ExpectState(Box::new(move |_: &forge_ui::Studio, window: &Window, _: &App| {
        assert!(visible(window, &format!("{prefix}-url")), "URL 输入应在场");
        assert!(visible(window, &format!("{prefix}-hint")), "提示行应在场");
        assert!(
            window
                .try_find(ElementId::from(format!("{prefix}-pick-button")))
                .is_none(),
            "默认 URL 段不应渲染来源选择按钮"
        );
        assert!(tab_selected(window, 0), "默认应选中 URL 段");
        for index in 0..tabs {
            assert!(tab_registered(window, index), "Tab {index} 应注册");
        }
        assert!(
            !tab_registered(window, tabs),
            "分段应只有 {tabs} 个 Tab，不应有第 {} 个",
            tabs + 1
        );
        // 按钮行锚点与 dialog_footer_buttons 既有场景（skill-install 等）同构。
        assert!(visible(window, &format!("{prefix}-cancel")), "取消按钮应在场");
        assert!(visible(window, &format!("{prefix}-confirm")), "导入按钮应在场");
    }))
}

fn expect_tab(prefix: &'static str, index: usize, url_tab: bool) -> Step {
    Step::ExpectState(Box::new(move |_: &forge_ui::Studio, window: &Window, _: &App| {
        assert!(tab_selected(window, index), "第 {index} 段应处于选中态");
        if url_tab {
            assert!(visible(window, &format!("{prefix}-url")), "URL 输入应在场");
            assert!(
                window
                    .try_find(ElementId::from(format!("{prefix}-pick-button")))
                    .is_none(),
                "URL 段不应渲染来源选择按钮"
            );
        } else {
            assert!(
                visible(window, &format!("{prefix}-pick-button")),
                "来源选择按钮应在场"
            );
            assert!(
                window
                    .try_find(ElementId::from(format!("{prefix}-url")))
                    .is_none(),
                "文件/文件夹段不应渲染 URL 输入"
            );
        }
    }))
}

fn import_scenario() -> Scenario {
    let mut steps = click_sidebar(PageId::Skills);
    steps.extend(vec![
        click("技能页头「导入」按钮", id("skill-import")),
        settle_stable("技能页导入对话框入场收敛", "skill-import-url"),
        expect_entry("skill-import", 3),
        Step::Snapshot("skills-import-url"),
        click("分段：文件", segment("import-source", 1)),
        settle_when("文件段切换收敛", |_, window, _| {
            tab_selected(window, 1) && visible(window, "skill-import-pick-button")
        }),
        expect_tab("skill-import", 1, false),
        Step::Snapshot("skills-import-file"),
        click("分段：文件夹", segment("import-source", 2)),
        settle_when("文件夹段切换收敛", |_, window, _| {
            tab_selected(window, 2) && visible(window, "skill-import-pick-button")
        }),
        expect_tab("skill-import", 2, false),
        Step::Snapshot("skills-import-dir"),
        click("导入对话框取消", id("skill-import-cancel")),
        settle_when("技能页导入对话框关闭收敛", |_, window, _| {
            window
                .try_find(ElementId::from("skill-import-cancel"))
                .is_none()
        }),
    ]);
    steps.extend(click_sidebar(PageId::Experts));
    steps.extend(vec![
        click("专家团页头「导入」按钮", id("expert-import")),
        settle_stable("专家团页导入对话框入场收敛", "expert-import-url"),
        expect_entry("expert-import", 2),
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            assert!(
                !tab_registered(window, 2),
                "专家页对话框不应注册文件夹段 Tab"
            );
            assert!(
                window
                    .try_find(ElementId::from("expert-import-pick-button"))
                    .is_none(),
                "专家页默认 URL 段不应渲染来源选择按钮"
            );
        })),
        Step::Snapshot("experts-import-url"),
        click("分段：文件", segment("import-source", 1)),
        settle_when("文件段切换收敛", |_, window, _| {
            tab_selected(window, 1) && visible(window, "expert-import-pick-button")
        }),
        expect_tab("expert-import", 1, false),
        Step::Snapshot("experts-import-file"),
        click("导入对话框取消", id("expert-import-cancel")),
        settle_when("专家团页导入对话框关闭收敛", |_, window, _| {
            window
                .try_find(ElementId::from("expert-import-cancel"))
                .is_none()
        }),
    ]);
    scenario("import-dialog", steps)
}

fn text_has(window: &Window, needle: &str) -> bool {
    page_text(window).contains(needle)
}

fn assert_clickable(window: &Window, control_id: &str) {
    let button = window.find(ElementId::from(control_id.to_owned()));
    // 组件只在禁用时登记 disabled，未登记即未禁用（可点击）。
    assert_ne!(
        button.disabled(),
        Some(true),
        "{control_id} 不应处于禁用态"
    );
}

fn assert_disabled(window: &Window, control_id: &str) {
    let button = window.find(ElementId::from(control_id.to_owned()));
    assert_eq!(
        button.disabled(),
        Some(true),
        "{control_id} 应处于禁用态"
    );
}

fn entry_in_list(window: &Window, name: &str) -> bool {
    window
        .try_find(ElementId::from(format!("skill-toggle-{name}")))
        .is_some()
}

/// URL 文本逐字符构造 Keystroke 派发：解析式按键会把 `imported-skill` 里的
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

/// 校验失败臂：错误文案含原因与下一步、主按钮禁用、地址跨段保留、
/// 修正后错误退场按钮恢复。
fn invalid_address_steps() -> Vec<Step> {
    vec![
        click("URL 输入框", id("skill-import-url")),
        Step::Keystrokes { text: "ctrl-a" },
        Step::Keystrokes { text: "backspace" },
        type_url("键入不合法地址", || "::bad address".to_owned()),
        settle_when("地址不合法错误锚点出现", |_, window, _| {
            visible(window, "skill-import-preview-error")
        }),
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            let label = window
                .find(ElementId::from("skill-import-preview-error"))
                .label()
                .unwrap_or_default()
                .to_owned();
            assert!(
                label.contains("地址不合法"),
                "错误文案应含地址不合法：{label}"
            );
            assert!(
                label.contains("请输入"),
                "错误文案应含下一步指引：{label}"
            );
            // 校验失败：主按钮禁用，修正前不可点。
            assert_disabled(window, "skill-import-confirm");
            assert_clickable(window, "skill-import-cancel");
        })),
        Step::Snapshot("import-preview-bad-address"),
        // 失败后保留地址（G2-10 URL 臂）：切段清错后再切回，
        // 预览错误由保留的地址文本重新推导复现。
        click("分段：文件", segment("import-source", 1)),
        settle_when("文件段切换收敛", |_, window, _| {
            visible(window, "skill-import-pick-button")
        }),
        click("分段：URL", segment("import-source", 0)),
        settle_when("地址保留：切回后预览错误复现", |_, window, _| {
            visible(window, "skill-import-preview-error")
        }),
        Step::Snapshot("import-bad-address-retained"),
        // 修正地址：错误行退场、主按钮恢复。
        click("URL 输入框", id("skill-import-url")),
        Step::Keystrokes { text: "ctrl-a" },
        Step::Keystrokes { text: "backspace" },
        type_url("键入修正后的地址", || {
            "https://walkthrough.test/imported-skill".to_owned()
        }),
        settle_when("修正后错误行退场", |_, window, _| {
            !visible(window, "skill-import-preview-error")
        }),
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            // 恢复态画面与最初合法地址帧完全同形（字节级重复会被 harness 判红），
            // 恢复以断言取证：错误行退场、主按钮恢复可点。
            assert_clickable(window, "skill-import-confirm");
        })),
    ]
}

fn import_preview_scenario() -> Scenario {
    let mut steps = click_sidebar(PageId::Skills);
    steps.extend(vec![
        click("技能页头「导入」按钮", id("skill-import")),
        settle_stable("导入对话框入场收敛", "skill-import-url"),
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            assert!(
                window
                    .try_find(ElementId::from("import-preview-name"))
                    .is_none(),
                "未输入地址时不应显示预览"
            );
        })),
        type_url("键入 Git 仓库地址", || {
            "https://walkthrough.test/imported-skill".to_owned()
        }),
        settle_when("预览锚点出现", |_, window, _| {
            visible(window, "import-preview-name")
        }),
        expect_preview("imported-skill", "Git 仓库"),
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            assert_clickable(window, "skill-import-confirm");
        })),
        Step::Snapshot("import-preview-git-url"),
        click("分段：文件", segment("import-source", 1)),
        settle_when("文件段切换收敛", |_, window, _| {
            visible(window, "skill-import-pick-button")
        }),
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            assert!(
                window
                    .try_find(ElementId::from("import-preview-name"))
                    .is_none(),
                "切段后无来源时预览应消失"
            );
        })),
        click("分段：URL", segment("import-source", 0)),
        settle_when("切回 URL 段预览恢复", |_, window, _| {
            visible(window, "import-preview-name")
        }),
        expect_preview("imported-skill", "Git 仓库"),
        Step::Snapshot("import-preview-restored"),
        click("URL 输入框", id("skill-import-url")),
        Step::Keystrokes { text: "ctrl-a" },
        Step::Keystrokes { text: "backspace" },
        type_url("键入非法名地址", || {
            "https://walkthrough.test/Bad_Name".to_owned()
        }),
        settle_when("名称警告锚点出现", |_, window, _| {
            visible(window, "skill-import-name-warning")
        }),
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            // 警告正文单行截断，全文经 aria_label 可读。
            let label = window
                .find(ElementId::from("skill-import-name-warning"))
                .label()
                .unwrap_or_default()
                .to_owned();
            assert!(label.contains("Bad_Name"), "警告应含派生名：{label}");
            assert!(
                label.contains("无法直接导入"),
                "警告应说明非法名无法直接导入：{label}"
            );
            assert!(
                visible(window, "skill-import-target-name"),
                "非法名称时应提供当场改名输入框"
            );
            assert_disabled(window, "skill-import-confirm");
        })),
        Step::Snapshot("import-preview-name-warning"),
        click("点击当场改名输入框", id("skill-import-target-name")),
        Step::Keystrokes { text: "ctrl-a" },
        Step::Keystrokes { text: "backspace" },
        Step::Keystrokes { text: "bad-name" },
        settle_when("改名为合法名后警告消失且确认可用", |_, window, _| {
            window
                .try_find(ElementId::from("skill-import-name-warning"))
                .is_none()
                && window
                    .find(ElementId::from("skill-import-confirm"))
                    .disabled()
                    != Some(true)
        }),
    ]);
    steps.extend(invalid_address_steps());
    steps.extend(vec![
        click("导入对话框取消", id("skill-import-cancel")),
        settle_when("导入对话框关闭收敛", |_, window, _| {
            window
                .try_find(ElementId::from("skill-import-cancel"))
                .is_none()
        }),
    ]);
    scenario("import-dialog-preview", steps)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "表下标 0..256 截断无损；zip 夹具字节构造按位掩码后必落 u8"
)]
fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (index, slot) in table.iter_mut().enumerate() {
        let mut value = index as u32;
        for _ in 0..8 {
            value = if value & 1 != 0 {
                0xEDB8_8320 ^ (value >> 1)
            } else {
                value >> 1
            };
        }
        *slot = value;
    }
    let mut crc = 0xFFFF_FFFF;
    for &byte in data {
        crc = table[((crc ^ u32::from(byte)) & 0xff) as usize] ^ (crc >> 8);
    }
    !crc
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "按位掩码 0xff 后必落 u8；zip 夹具字节构造逐字段小端写入"
)]
fn push_le(bytes: &mut Vec<u8>, value: usize, width: usize) {
    for shift in 0..width {
        bytes.push(((value >> (shift * 8)) & 0xff) as u8);
    }
}

/// 最小 stored（无压缩）zip 字节：夹具不引入 zip 依赖。
/// `mode` 落 central directory 外属性（system=Unix），用于构造型非常规文件。
fn stored_zip_bytes(entries: &[(&str, u32, &[u8])]) -> Vec<u8> {
    struct Central {
        name: String,
        crc: u32,
        size: usize,
        offset: usize,
        mode: u32,
    }
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, mode, data) in entries {
        let name_bytes = name.as_bytes();
        let checksum = crc32(data);
        let offset = out.len();
        out.extend_from_slice(&[0x50, 0x4B, 0x03, 0x04]);
        push_le(&mut out, 20, 2);
        push_le(&mut out, 0, 2);
        push_le(&mut out, 0, 2);
        push_le(&mut out, 0, 4);
        push_le(&mut out, checksum as usize, 4);
        push_le(&mut out, data.len(), 4);
        push_le(&mut out, data.len(), 4);
        push_le(&mut out, name_bytes.len(), 2);
        push_le(&mut out, 0, 2);
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);
        central.push(Central {
            name: (*name).to_owned(),
            crc: checksum,
            size: data.len(),
            offset,
            mode: *mode,
        });
    }
    let central_offset = out.len();
    for entry in &central {
        let name_bytes = entry.name.as_bytes();
        out.extend_from_slice(&[0x50, 0x4B, 0x01, 0x02]);
        push_le(&mut out, 0x0314, 2);
        push_le(&mut out, 20, 2);
        push_le(&mut out, 0, 2);
        push_le(&mut out, 0, 2);
        push_le(&mut out, 0, 4);
        push_le(&mut out, entry.crc as usize, 4);
        push_le(&mut out, entry.size, 4);
        push_le(&mut out, entry.size, 4);
        push_le(&mut out, name_bytes.len(), 2);
        push_le(&mut out, 0, 2);
        push_le(&mut out, 0, 2);
        push_le(&mut out, 0, 2);
        push_le(&mut out, 0, 2);
        push_le(&mut out, (entry.mode as usize) << 16, 4);
        push_le(&mut out, entry.offset, 4);
        out.extend_from_slice(name_bytes);
    }
    let central_size = out.len() - central_offset;
    out.extend_from_slice(&[0x50, 0x4B, 0x05, 0x06]);
    push_le(&mut out, 0, 2);
    push_le(&mut out, 0, 2);
    push_le(&mut out, 1, 2);
    push_le(&mut out, 1, 2);
    push_le(&mut out, central_size, 4);
    push_le(&mut out, central_offset, 4);
    push_le(&mut out, 0, 2);
    out
}

fn run_git(repo: &std::path::Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .unwrap_or_else(|error| panic!("应能启动 git：{error}"));
    assert!(
        output.status.success(),
        "git {args:?} 失败：{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// 本机回环 HTTP 字节源：HttpFetcher 经真实 GET 取隔离目录里的压缩包字节，
/// 走查不触公网。
fn serve_zip(listener: TcpListener, path: std::path::PathBuf) {
    std::thread::spawn(move || {
        let bytes = std::fs::read(&path).expect("读取压缩包夹具字节");
        for mut stream in listener.incoming().flatten() {
            // 先读掉请求再回写：请求未读即关流会发 RST，客户端只见连接中止。
            let mut request = [0u8; 4096];
            let _ = std::io::Read::read(&mut stream, &mut request);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&bytes);
            let _ = stream.flush();
        }
    });
}

fn expect_detail_anchors(name: &'static str) -> Vec<Step> {
    let settle = settle_when("详情头操作锚点出现", move |_, window, _| {
        visible(window, &format!("skill-edit-{name}"))
    });
    let expect = Step::ExpectState(Box::new(move |_: &forge_ui::Studio, window: &Window, _: &App| {
        for prefix in ["skill-edit", "skill-delete"] {
            assert!(
                visible(window, &format!("{prefix}-{name}")),
                "条目 {name} 的 {prefix} 操作锚点应在场"
            );
        }
        assert!(
            entry_in_list(window, name),
            "条目 {name} 的启停锚点应在场"
        );
    }));
    vec![settle, expect]
}

#[expect(
    clippy::too_many_lines,
    reason = "失败态与成功态两段走查共用同一场景时序，拆场景会丢「失败后修正再成功」的连续性"
)]
fn import_lifecycle_scenario() -> Scenario {
    let port: Rc<Cell<Option<u16>>> = Rc::new(Cell::new(None));
    let port_for_fixture = Rc::clone(&port);
    let port_for_url = Rc::clone(&port);
    let mut steps = vec![
        preset_walk_skill(),
        Step::Act {
            describe: "预置导入夹具：Git 仓库、不安全压缩包与回环字节源",
            action: Box::new(move |_, _, _| {
                let fixtures = capability_home().join("import-walk-fixtures");
                let repo = fixtures.join("imported-skill");
                std::fs::create_dir_all(&repo).expect("创建夹具仓库目录");
                std::fs::write(
                    repo.join("SKILL.md"),
                    "---\nname: imported-skill\ndescription: 导入走查技能\n---\n\n# 导入走查\n",
                )
                .expect("写入夹具 SKILL.md");
                for index in 0..40 {
                    std::fs::write(
                        repo.join(format!("asset-{index:03}.txt")),
                        format!("fixture {index}"),
                    )
                    .expect("写入夹具填充文件");
                }
                run_git(&repo, &["init"]);
                run_git(&repo, &["add", "-A"]);
                run_git(
                    &repo,
                    &["-c", "user.name=walk", "-c", "user.email=walk@example.com", "commit", "-m", "fixture"],
                );
                // git clone 走 https 形态地址、由隔离 HOME 内的 .gitconfig
                // insteadOf 重写到本地仓库：URL 导入全程零公网且经真实 git。
                // 重写是前缀拼接：base 以 / 收尾才能保住地址末段。
                let base = fixtures.display().to_string().replace('\\', "/") + "/";
                std::fs::write(
                    capability_home().join(".gitconfig"),
                    format!("[url \"{base}\"]\n\tinsteadOf = https://walkthrough.test/\n"),
                )
                .expect("写入隔离 git 配置");
                let zip_path = fixtures.join("unsafe-pack.zip");
                // 符号链接型条目（非常规 mode）→ 内核拒绝码 UnsafeArchive。
                std::fs::write(
                    &zip_path,
                    stored_zip_bytes(&[("link.txt", 0o120_777, b"evil bytes")]),
                )
                .expect("写入不安全压缩包夹具");
                let listener = TcpListener::bind("127.0.0.1:0").expect("绑定回环端口");
                port_for_fixture.set(Some(listener.local_addr().expect("取端口").port()));
                serve_zip(listener, zip_path);
            }),
        },
    ];
    steps.extend(click_sidebar(PageId::Skills));
    steps.extend(vec![
        click("技能页头「导入」按钮", id("skill-import")),
        settle_stable("导入对话框入场收敛", "skill-import-url"),
        type_url("键入回环压缩包链接", move || {
            format!(
                "http://127.0.0.1:{}/unsafe-pack.zip",
                port_for_url.get().unwrap_or_default()
            )
        }),
        settle_when("压缩包预览锚点出现", |_, window, _| {
            visible(window, "import-preview-name")
        }),
        expect_preview("unsafe-pack", "压缩包链接"),
        Step::Snapshot("import-unsafe-preview"),
        click("确认导入不安全压缩包", id("skill-import-confirm")),
        settle_when("导入失败错误锚点出现", |_, window, _| {
            visible(window, "skill-import-error")
        }),
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            let label = window
                .find(ElementId::from("skill-import-error"))
                .label()
                .unwrap_or_default()
                .to_owned();
            assert!(
                label.contains("不安全的路径或链接"),
                "错误文案应含压缩包不安全语义：{label}"
            );
            assert!(
                visible(window, "skill-import-url"),
                "失败后对话框不应关闭"
            );
        })),
        Step::Snapshot("import-unsafe-error"),
        click("分段：文件", segment("import-source", 1)),
        settle_when("文件段切换收敛", |_, window, _| {
            visible(window, "skill-import-pick-button")
        }),
        click("分段：URL", segment("import-source", 0)),
        settle_when("地址保留：预览由保留地址复现", |_, window, _| {
            visible(window, "import-preview-name")
        }),
        click("以保留地址重试导入", id("skill-import-confirm")),
        settle_when("同一失败由保留地址复现", |_, window, _| {
            visible(window, "skill-import-error")
        }),
        Step::Snapshot("import-unsafe-address-retained"),
        // 本地路径不存在（G2-09 文件臂）：来源选择器无替身，经 2.5 公开的
        // run_import 直调注入不存在的隔离目录内路径，断言错误文案与对话框保留。
        Step::Act {
            describe: "直调 run_import：传入不存在的本地压缩包路径",
            action: Box::new(|studio, _, cx| {
                let missing = capability_home()
                    .join("import-walk-fixtures")
                    .join("missing-pack.zip");
                let page = page_of(studio.read(cx), PageId::Skills)
                    .downcast::<SkillsPage>()
                    .expect("技能页视图类型不符");
                page.update(cx, |page, cx| {
                    page.run_import(ImportSpec::File(missing), None, false, cx);
                });
            }),
        },
        settle_when("本地路径不存在错误锚点出现", |_, window, _| {
            visible(window, "skill-import-error")
        }),
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            let label = window
                .find(ElementId::from("skill-import-error"))
                .label()
                .unwrap_or_default()
                .to_owned();
            assert!(
                label.contains("本地路径不存在"),
                "错误文案应含本地路径不存在语义：{label}"
            );
            assert!(
                visible(window, "skill-import-url"),
                "失败后对话框不应关闭"
            );
        })),
        Step::Snapshot("import-missing-path-error"),
        click("导入对话框取消", id("skill-import-cancel")),
        settle_when("对话框关闭收敛", |_, window, _| {
            window
                .try_find(ElementId::from("skill-import-cancel"))
                .is_none()
        }),
        click("技能页头「导入」按钮", id("skill-import")),
        settle_stable("导入对话框重开收敛", "skill-import-url"),
        Step::Keystrokes { text: "ctrl-a" },
        Step::Keystrokes { text: "backspace" },
        type_url("键入 Git 仓库地址", || {
            "https://walkthrough.test/imported-skill".to_owned()
        }),
        settle_when("成功预览锚点出现", |_, window, _| {
            visible(window, "import-preview-name")
        }),
        expect_preview("imported-skill", "Git 仓库"),
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            assert!(
                !entry_in_list(window, "imported-skill"),
                "确认前列表不应含新条目"
            );
        })),
        Step::Snapshot("import-success-preview"),
        click("确认导入", id("skill-import-confirm")),
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            assert!(visible(window, "skill-import-busy"), "busy 行应在场");
            // busy 文案「正在导入…」是普通绘制文本，测试面只登记 observed 文本，
            // 机器不可断言；文案由同帧截图 import-busy-esc-blocked 目视取证。
            assert!(
                visible(window, "skill-import-cancel"),
                "busy 态对话框应保持打开"
            );
            assert!(
                !entry_in_list(window, "imported-skill"),
                "导入完成前列表不应含新条目（后台执行）"
            );
        })),
        Step::Keystrokes { text: "escape" },
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            assert!(visible(window, "skill-import-busy"), "busy 中 Esc 不应关框");
            assert!(
                visible(window, "skill-import-cancel"),
                "busy 中 Esc 后对话框应仍在场"
            );
        })),
        Step::Snapshot("import-busy-esc-blocked"),
        settle_when("导入完成：busy 清、列表含新条目、toast 出现", |studio, window, _| {
            !visible(window, "skill-import-busy")
                && entry_in_list(window, "imported-skill")
                && window
                    .try_find(ElementId::from("skill-import-cancel"))
                    .is_none()
                && window.try_find(ElementId::from("notification")).is_some()
                && studio.current_page() == PageId::Skills
        }),
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            assert!(
                window.try_find(ElementId::from("notification")).is_some(),
                "toast 锚点应在场"
            );
            // toast 文案是普通绘制文本，测试面不可断言；
            // 「含条目名」由同帧截图 import-success-toast 目视取证。
        })),
        Step::Snapshot("import-success-toast"),
    ]);
    steps.push(select_skill("imported-skill"));
    steps.extend(expect_detail_anchors("imported-skill"));
    steps.push(Step::Snapshot("import-entry-detail"));
    steps.push(select_skill("walk-skill"));
    steps.extend(expect_detail_anchors("walk-skill"));
    steps.push(Step::Snapshot("import-entry-consistency"));
    scenario("import-dialog-import-lifecycle", steps)
}

const LOCAL_SKILL: &str = "local-walk-skill";
const LOCAL_EXPERT: &str = "local-walk-expert";

fn local_import_fixtures() -> Step {
    Step::Act {
        describe: "预置本地来源夹具：技能文件夹与专家 .md（隔离数据目录内）",
        action: Box::new(|_, _, _| {
            let fixtures = capability_home().join("import-walk-fixtures");
            let skill_dir = fixtures.join(LOCAL_SKILL);
            std::fs::create_dir_all(&skill_dir).expect("创建技能夹具目录");
            std::fs::write(
                skill_dir.join("SKILL.md"),
                format!(
                    "---\nname: {LOCAL_SKILL}\ndescription: 本地来源直调走查技能\n---\n\n# 本地来源走查\n"
                ),
            )
            .expect("写入技能夹具 SKILL.md");
            std::fs::write(
                fixtures.join(format!("{LOCAL_EXPERT}.md")),
                format!(
                    "---\nname: {LOCAL_EXPERT}\ndescription: 本地来源直调走查专家\n---\n\n# 本地来源走查\n"
                ),
            )
            .expect("写入专家夹具 .md");
        }),
    }
}

fn direct_import(
    describe: &'static str,
    page: PageId,
    spec: impl Fn() -> ImportSpec + 'static,
) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |studio, _, cx| {
            let view = page_of(studio.read(cx), page);
            match page {
                PageId::Skills => view
                    .downcast::<SkillsPage>()
                    .expect("技能页视图类型不符")
                    .update(cx, |page, cx| page.run_import(spec(), None, false, cx)),
                PageId::Experts => view
                    .downcast::<ExpertsPage>()
                    .expect("专家页视图类型不符")
                    .update(cx, |page, cx| page.run_import(spec(), None, false, cx)),
                _ => panic!("直调导入不支持页面 {page:?}"),
            }
        }),
    }
}

fn expect_entry_and_tree(
    kind: forge_agents::capabilities::CapabilityKind,
    anchor: fn(&str) -> String,
    name: &'static str,
    tree: &std::path::Path,
) -> Step {
    let tree = tree.to_path_buf();
    Step::ExpectState(Box::new(move |_: &forge_ui::Studio, window: &Window, _: &App| {
        let entry = window
            .try_find(ElementId::from(anchor(name)))
            .expect("列表应出现新条目");
        assert!(
            entry.bounds().size.height > px(0.),
            "新条目 {name} 行应已渲染"
        );
        let imported = match kind {
            forge_agents::capabilities::CapabilityKind::Skill => forge_ui::catalog::skills(),
            forge_agents::capabilities::CapabilityKind::Expert => forge_ui::catalog::experts(),
        };
        assert!(
            imported.iter().any(|entry| entry.name == name),
            "能力读面应含新条目 {name}"
        );
        assert!(tree.exists(), "落盘树应存在：{}", tree.display());
    }))
}

/// 本地来源直调走查（G3-03）：不经系统对话框——ImportSpec 由夹具路径直接构造，
/// 页面 run_import 处理函数真实执行落盘（真实窗口 + 真实文件系统）。
fn import_local_direct_scenario() -> Scenario {
    let skill_tree = capability_home()
        .join("capabilities")
        .join("skills")
        .join(LOCAL_SKILL);
    let expert_tree = capability_home()
        .join("capabilities")
        .join("experts")
        .join(format!("{LOCAL_EXPERT}.md"));
    let mut steps = vec![
        local_import_fixtures(),
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            assert!(
                window
                    .try_find(ElementId::from(format!("skill-toggle-{LOCAL_SKILL}")))
                    .is_none(),
                "导入前列表不应含新条目"
            );
            assert!(
                window
                    .try_find(ElementId::from("skill-import-cancel"))
                    .is_none(),
                "直调不经系统对话框：导入对话框不应在场"
            );
        })),
    ];
    steps.extend(click_sidebar(PageId::Skills));
    steps.extend(vec![
        direct_import(
            "直调 run_import：本地技能文件夹路径",
            PageId::Skills,
            || {
                ImportSpec::Dir(
                    capability_home()
                        .join("import-walk-fixtures")
                        .join(LOCAL_SKILL),
                )
            },
        ),
        settle_when("技能导入完成：busy 清、列表含新条目", |_, window, _| {
            !visible(window, "skill-import-busy") && entry_in_list(window, LOCAL_SKILL)
        }),
        expect_entry_and_tree(
            forge_agents::capabilities::CapabilityKind::Skill,
            |name| format!("skill-toggle-{name}"),
            LOCAL_SKILL,
            &skill_tree,
        ),
        Step::Snapshot("import-local-dir-success"),
    ]);
    steps.extend(click_sidebar(PageId::Experts));
    steps.extend(vec![
        direct_import(
            "直调 run_import：本地专家 .md 路径",
            PageId::Experts,
            || {
                ImportSpec::File(
                    capability_home()
                        .join("import-walk-fixtures")
                        .join(format!("{LOCAL_EXPERT}.md")),
                )
            },
        ),
        settle_when("专家导入完成：列表含新条目", |_, window, _| {
            window
                .try_find(ElementId::from(format!("expert-toggle-{LOCAL_EXPERT}")))
                .is_some()
        }),
        expect_entry_and_tree(
            forge_agents::capabilities::CapabilityKind::Expert,
            |name| format!("expert-toggle-{name}"),
            LOCAL_EXPERT,
            &expert_tree,
        ),
        Step::Snapshot("import-local-expert-success"),
    ]);
    scenario("import-dialog-local-direct", steps)
}

const NATIVE_PICK_SKILL: &str = "native-pick-skill";

/// 原生选取走查（G3-04 真机取证）：真实系统文件对话框（prompt_for_paths）完成
/// 路径选取并导入成功。`ignored: true`——仅 FORGE_VISUAL_ONLY 点名时执行；
/// 原生对话框由外部驱动器（进程外）注入夹具路径并确认，场景内只断言
/// 选取后的预览与导入结果。
fn native_pick_scenario() -> Scenario {
    let zip = capability_home()
        .join("import-walk-fixtures")
        .join(format!("{NATIVE_PICK_SKILL}.zip"));
    let tree = capability_home()
        .join("capabilities")
        .join("skills")
        .join(NATIVE_PICK_SKILL);
    let marker = std::env::temp_dir().join("forge-native-pick-fixture.txt");
    let mut steps = vec![Step::Act {
        describe: "预置系统对话框选取夹具：合法压缩包与路径标记文件",
        action: Box::new(move |_, _, _| {
            std::fs::create_dir_all(zip.parent().expect("夹具应有父目录"))
                .expect("创建夹具目录");
            std::fs::write(
                &zip,
                stored_zip_bytes(&[(
                    "SKILL.md",
                    0o100_644,
                    format!(
                        "---\nname: {NATIVE_PICK_SKILL}\ndescription: 原生选取走查技能\n---\n\n# 原生选取走查\n"
                    )
                    .as_bytes(),
                )]),
            )
            .expect("写入合法压缩包夹具");
            std::fs::write(&marker, zip.display().to_string()).expect("写路径标记文件");
            // 系统对话框初始目录解析到隔离根下的 Desktop（prompt_for_paths 的
            // 初始目录取 HOME 面），隔离走查根不存在该目录会让对话框落在
            // 「位置不可用」上：预置空 Desktop 保证对话框初始位置有效。
            std::fs::create_dir_all(capability_home().join("Desktop")).expect("创建隔离 Desktop 目录");
        }),
    }];
    steps.extend(click_sidebar(PageId::Skills));
    steps.extend(vec![
        click("技能页头「导入」按钮", id("skill-import")),
        settle_stable("导入对话框入场收敛", "skill-import-url"),
        click("分段：文件", segment("import-source", 1)),
        settle_when("文件段切换收敛", |_, window, _| {
            visible(window, "skill-import-pick-button")
        }),
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            assert!(
                !entry_in_list(window, NATIVE_PICK_SKILL),
                "导入前列表不应含新条目"
            );
        })),
        Step::Snapshot("native-pick-file-seg"),
        click(
            "选择文件按钮：弹系统对话框，由外部驱动器注入夹具路径并确认",
            id("skill-import-pick-button"),
        ),
        settle_when("系统对话框选取完成：预览出现", |_, window, _| {
            visible(window, "import-preview-name")
        }),
        expect_preview(NATIVE_PICK_SKILL, "本地压缩包"),
        Step::Snapshot("native-pick-preview"),
        click("确认导入", id("skill-import-confirm")),
        settle_when("导入完成：busy 清、列表含新条目", |_, window, _| {
            !visible(window, "skill-import-busy") && entry_in_list(window, NATIVE_PICK_SKILL)
        }),
        expect_entry_and_tree(
            forge_agents::capabilities::CapabilityKind::Skill,
            |name| format!("skill-toggle-{name}"),
            NATIVE_PICK_SKILL,
            &tree,
        ),
        Step::Snapshot("native-pick-imported-list"),
    ]);
    let mut picked = scenario("import-dialog-native-pick", steps);
    picked.ignored = true;
    picked
}

const OVERWRITE_SKILL: &str = "imported-skill";

fn overwrite_scenario() -> Scenario {
    let preset = Step::Act {
        describe: "预置与来源同名的自定义技能",
        action: Box::new(|_, _, _| {
            let dir = capability_home()
                .join("capabilities")
                .join("skills")
                .join(OVERWRITE_SKILL);
            std::fs::create_dir_all(&dir).expect("创建预置技能目录");
            std::fs::write(
                dir.join("SKILL.md"),
                "---\nname: imported-skill\ndescription: 旧内容\n---\n\n旧正文\n",
            )
            .expect("写入预置 SKILL.md");
        }),
    };
    let mut steps = click_sidebar(PageId::Skills);
    steps.push(preset);
    steps.extend(vec![
        click("技能页头「导入」按钮", id("skill-import")),
        settle_stable("导入对话框入场收敛", "skill-import-url"),
        type_url("键入与预置同名的地址", || {
            "https://walkthrough.test/imported-skill".to_owned()
        }),
        settle_when("覆盖警告锚点出现", |_, window, _| {
            visible(window, "skill-import-overwrite-warning")
        }),
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            assert_eq!(
                window.find(ElementId::from("skill-import-confirm")).label(),
                Some("确认"),
                "页脚确认按钮文案统一为确认"
            );
            assert!(
                visible(window, "skill-import-target-name"),
                "重名时也应提供当场改名输入框"
            );
            assert!(
                window
                    .try_find(ElementId::from("skill-import-name-warning"))
                    .is_none(),
                "合法名不应同时出现名称警告"
            );
        })),
        Step::Snapshot("import-overwrite-warning"),
        click("导入对话框取消", id("skill-import-cancel")),
    ]);
    scenario("import-dialog-overwrite", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        import_scenario(),
        import_preview_scenario(),
        overwrite_scenario(),
        import_lifecycle_scenario(),
        import_local_direct_scenario(),
        native_pick_scenario(),
    ]
}
