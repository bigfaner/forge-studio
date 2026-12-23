//! 掩膜比对测试目标：基线自比（慢层收口）与比对器自反例单元（快层）。
//! 快层默认无 `FORGE_VISUAL_BASELINE`，`baseline_masked_compare` 空转 skip。
//! 网格采样反例也挂在本目标：visual_walkthrough 是带 `main` 的走查入口，承载不了 libtest 单测。
#[path = "visual/compare.rs"]
mod compare;
#[expect(
    dead_code,
    unused_macros,
    unused_imports,
    reason = "harness 同时被 visual_walkthrough 目标完整复用，本目标只需采样函数"
)]
#[path = "visual/harness.rs"]
mod harness;

use compare::{
    CONNECTED_DIFF_MIN_PIXELS, ElementBounds, MASK_AREA_MAX_RATIO, MaskRect, SNAPSHOT_COUNT,
    baseline_dir_from_env, compare, load_bounds, load_image, load_manifest, mask_reasons,
    walkthrough_out_dir,
};
use gpui_kit::{Bounds, Size, point, px};
use harness::{MIN_NON_CANVAS_RATIO, Rgb, non_canvas_ratio};
use std::collections::BTreeMap;

fn synthetic_pair(diff_at: Option<(u32, u32)>) -> (image::RgbaImage, image::RgbaImage) {
    let baseline = image::RgbaImage::from_pixel(200, 200, image::Rgba([255, 255, 255, 255]));
    let mut current = baseline.clone();
    if let Some((x, y)) = diff_at {
        for px in x..x + 10 {
            for py in y..y + 10 {
                *current.get_pixel_mut(px, py) = image::Rgba([0, 0, 0, 255]);
            }
        }
    }
    (baseline, current)
}

fn synthetic_bounds() -> ElementBounds {
    let mut map = BTreeMap::new();
    map.insert("preset-element".to_string(), vec![[80., 80., 60., 60.]]);
    ElementBounds {
        viewport: (200., 200.),
        map,
    }
}

fn mask(rect: (u32, u32, u32, u32), element_id: &str) -> MaskRect {
    MaskRect {
        x: rect.0,
        y: rect.1,
        w: rect.2,
        h: rect.3,
        reason: "自反例".to_string(),
        element_id: element_id.to_string(),
    }
}

#[test]
fn unmasked_10x10_change_must_be_red() {
    let (baseline, current) = synthetic_pair(Some((100, 100)));
    let outcome = compare(&baseline, &current, &[], &synthetic_bounds()).expect("合成图比对失败");
    assert!(
        !outcome.is_green(),
        "未掩膜 10×10 改动（100 px 连通）必须红，实际全绿"
    );
    assert!(
        outcome
            .blocks
            .iter()
            .any(|block| block.pixels >= CONNECTED_DIFF_MIN_PIXELS),
        "红因必须是 ≥{CONNECTED_DIFF_MIN_PIXELS}px 连通块：{:?}",
        outcome.blocks
    );
}

#[test]
fn masked_10x10_change_must_be_green() {
    let (baseline, current) = synthetic_pair(Some((100, 100)));
    let masks = [mask((95, 95, 20, 20), "preset-element")];
    let outcome =
        compare(&baseline, &current, &masks, &synthetic_bounds()).expect("合成图比对失败");
    assert!(
        outcome.is_green(),
        "掩膜内 10×10 改动（掩膜落所绑元素 bounds 内）必须绿：{:?}",
        outcome.failures
    );
    assert!(
        outcome.mask_ratio <= MASK_AREA_MAX_RATIO,
        "掩膜占比应满足前置闸：{}",
        outcome.mask_ratio
    );
}

#[test]
fn mask_outside_bound_element_must_be_red() {
    let (baseline, current) = synthetic_pair(Some((15, 15)));
    let masks = [mask((10, 10, 20, 20), "preset-element")];
    let outcome =
        compare(&baseline, &current, &masks, &synthetic_bounds()).expect("合成图比对失败");
    assert!(
        !outcome.is_green(),
        "掩膜整块落在所绑元素 bounds 外（预设无关区域）必须红，实际全绿"
    );
    assert!(
        outcome
            .failures
            .iter()
            .any(|failure| failure.contains("不相交")),
        "红因必须是掩膜与元素 bounds 不相交（预设外区域）：{:?}",
        outcome.failures
    );
}

#[test]
fn mask_bound_correctly_over_foreign_region_must_be_red() {
    let (baseline, current) = synthetic_pair(Some((100, 100)));
    let masks = [mask((10, 10, 20, 20), "preset-element")];
    let outcome =
        compare(&baseline, &current, &masks, &synthetic_bounds()).expect("合成图比对失败");
    assert!(
        !outcome.is_green(),
        "绑定在场元素但整块掩膜落在预设 bounds 外的无关区域必须红，实际全绿"
    );
}

#[test]
fn mask_bound_to_absent_element_must_be_red() {
    let (baseline, current) = synthetic_pair(Some((100, 100)));
    let masks = [mask((95, 95, 20, 20), "absent-element")];
    let outcome =
        compare(&baseline, &current, &masks, &synthetic_bounds()).expect("合成图比对失败");
    assert!(
        !outcome.is_green(),
        "绑定不在 bounds.json 中的元素必须红，实际全绿"
    );
}

#[test]
fn baseline_masked_compare() {
    let Some(baseline_dir) = baseline_dir_from_env() else {
        println!("skip: FORGE_VISUAL_BASELINE 未设置，掩膜比对空转（快层不受影响）");
        return;
    };
    let specs = load_manifest(&baseline_dir).expect("基线 manifest 解析失败");
    assert_eq!(specs.len(), SNAPSHOT_COUNT, "manifest 快照条目数不符");
    let out_dir = walkthrough_out_dir();
    let mut failures = Vec::new();
    for spec in &specs {
        let baseline_path = baseline_dir.join(&spec.file);
        let current_path = out_dir
            .join(&spec.scenario)
            .join(format!("{}.png", spec.name));
        let pair = load_image(&baseline_path).and_then(|baseline| {
            let bounds = load_bounds(&current_path)?;
            load_image(&current_path).map(|current| (baseline, current, bounds))
        });
        let outcome = pair.and_then(|(baseline, current, bounds)| {
            compare(&baseline, &current, &spec.masks, &bounds)
                .map(|outcome| (outcome, spec.masks.clone()))
        });
        match outcome {
            Ok((outcome, _masks)) if outcome.is_green() => {}
            Ok((outcome, masks)) => failures.push(format!(
                "{} / {}（掩膜理由：{}）：{}",
                spec.scenario,
                spec.name,
                mask_reasons(&masks).join("；"),
                outcome.failures.join("；")
            )),
            Err(error) => failures.push(format!("{} / {}: {error}", spec.scenario, spec.name)),
        }
    }
    assert!(
        failures.is_empty(),
        "掩膜比对 {} 项失败：\n{}",
        failures.len(),
        failures.join("\n")
    );
}

const CANVAS: Rgb = (0xf7, 0xf8, 0xfa);

fn canvas_image(width: u32, height: u32) -> image::RgbaImage {
    let mut image = image::RgbaImage::new(width, height);
    for pixel in image.pixels_mut() {
        *pixel = image::Rgba([CANVAS.0, CANVAS.1, CANVAS.2, 0xff]);
    }
    image
}

#[test]
fn blank_canvas_grid_sample_must_fail_threshold() {
    let image = canvas_image(120, 80);
    let ratio = non_canvas_ratio(&image, (0, 0, 120, 80), CANVAS);
    assert_eq!(ratio, 0.);
    assert!(
        ratio < MIN_NON_CANVAS_RATIO,
        "空白画布反例：纯画布底色合成图不得通过 {MIN_NON_CANVAS_RATIO} 门槛（ratio={ratio}）"
    );
}

#[test]
fn inked_canvas_grid_sample_must_pass_threshold() {
    let mut image = canvas_image(120, 80);
    for y in 5..=59 {
        for x in 10..=59 {
            image.put_pixel(x, y, image::Rgba([0x11, 0x18, 0x27, 0xff]));
        }
    }
    let ratio = non_canvas_ratio(&image, (0, 0, 120, 80), CANVAS);
    assert!(
        ratio >= MIN_NON_CANVAS_RATIO,
        "含墨迹合成图应通过门槛：ratio={ratio}"
    );
}

#[test]
fn node_fill_white_on_gray_canvas_counts_as_ink() {
    let mut image = canvas_image(200, 160);
    for y in 60..100 {
        for x in 60..140 {
            image.put_pixel(x, y, image::Rgba([0xff, 0xff, 0xff, 0xff]));
        }
    }
    let ratio = non_canvas_ratio(&image, (0, 0, 200, 160), CANVAS);
    assert!(
        ratio >= MIN_NON_CANVAS_RATIO,
        "节点填充 #ffffff 与画布 #f7f8fa 通道差 5 必须计入墨迹，否则只剩文字算墨迹、占比跌破门槛：ratio={ratio}"
    );
}

#[test]
fn strokes_thinner_than_min_grid_spacing_are_detected_by_strided_grid() {
    let mut image = canvas_image(400, 160);
    for y in 78..88 {
        for x in 0..400 {
            image.put_pixel(x, y, image::Rgba([0x11, 0x18, 0x27, 0xff]));
        }
    }
    let ratio = non_canvas_ratio(&image, (0, 0, 400, 160), CANVAS);
    assert!(
        ratio >= MIN_NON_CANVAS_RATIO,
        "细于最疏 5×5 网格间距的横贯笔画应被 8px 步进加密网格命中：ratio={ratio}"
    );
}

#[test]
fn rect_fully_outside_viewport_is_unsampleable() {
    let image = canvas_image(1180, 820);
    let bounds = Bounds::new(
        point(px(200.), px(900.)),
        Size {
            width: px(300.),
            height: px(150.),
        },
    );
    assert!(
        harness::element_pixel_rect(
            &image,
            Size {
                width: px(1180.),
                height: px(820.)
            },
            bounds
        )
        .is_none()
    );
}

#[test]
fn rect_partially_offscreen_is_clamped_to_image() {
    let image = canvas_image(1180, 820);
    let bounds = Bounds::new(
        point(px(0.), px(700.)),
        Size {
            width: px(600.),
            height: px(400.),
        },
    );
    let rect = harness::element_pixel_rect(
        &image,
        Size {
            width: px(1180.),
            height: px(820.),
        },
        bounds,
    )
    .expect("部分在视口内应可采样");
    assert_eq!(rect.2, 600);
    assert_eq!(rect.3, 820);
}

#[test]
fn hex_rgb_parses_svg_canvas_color() {
    assert_eq!(harness::hex_rgb("#f7f8fa"), (0xf7, 0xf8, 0xfa));
}

// ---- harness::health_check 健康度核对自测（harness 同时被 visual_walkthrough
// 复用，libtest 单测只能挂在本目标）----

#[expect(
    clippy::expect_used,
    reason = "单测夹具装配失败应立即 panic 暴露，而非静默降级"
)]
fn health_fixture_dir(tag: &str) -> std::path::PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("系统时钟早于 UNIX_EPOCH")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("forge-harness-health-{tag}-{stamp}"));
    std::fs::create_dir_all(&dir).expect("创建健康度核对夹具目录");
    dir
}

fn snapshot_only_scenario(name: &'static str) -> harness::Scenario {
    harness::Scenario {
        name,
        size: Size {
            width: px(100.),
            height: px(100.),
        },
        steps: vec![harness::Step::Snapshot("shot")],
        ignored: false,
    }
}

#[test]
fn health_check_reds_on_snapshot_only_scenario() {
    let out = health_fixture_dir("bare");
    let violations = harness::health_check(&out, &[snapshot_only_scenario("bare")], &[], &[], None);
    assert!(
        violations
            .iter()
            .any(|line| line.contains("只有截图步骤，没有任何断言")),
        "纯截图场景应记违规：{violations:?}"
    );
    assert!(
        harness::list_count_violation(26, 0)
            .is_some_and(|violation| violation.contains("场景清单不符"))
    );
    assert!(harness::list_count_violation(26, 26).is_none());
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn health_check_reds_on_duplicate_or_empty_scenario_name() {
    let out = health_fixture_dir("names");
    let scenarios = [
        snapshot_only_scenario("dup"),
        snapshot_only_scenario("dup"),
        snapshot_only_scenario(""),
    ];
    let violations = harness::health_check(&out, &scenarios, &[], &[], None);
    assert!(
        violations.iter().any(|line| line.contains("场景名重复")),
        "重名场景应记违规：{violations:?}"
    );
    assert!(
        violations.iter().any(|line| line.contains("空名场景")),
        "空名场景应记违规：{violations:?}"
    );
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn health_check_reds_on_stale_png_and_passes_on_fresh() {
    let out = health_fixture_dir("png");
    let run_started = std::time::SystemTime::now();
    let violations = harness::health_check(
        &out,
        &[snapshot_only_scenario("png-check")],
        &["png-check"],
        &[],
        Some(run_started),
    );
    assert!(
        violations.iter().any(|line| line.contains("PNG")),
        "无输出目录应记 PNG 违规：{violations:?}"
    );
    let dir = out.join("png-check");
    std::fs::create_dir_all(&dir).expect("创建场景输出目录");
    std::fs::write(dir.join("shot.png"), b"png").expect("写本轮 PNG");
    let violations = harness::health_check(
        &out,
        &[snapshot_only_scenario("png-check")],
        &["png-check"],
        &[],
        Some(run_started),
    );
    assert!(
        violations.iter().all(|line| !line.contains("PNG")),
        "本轮新 PNG 不应记违规：{violations:?}"
    );
    let _ = std::fs::remove_dir_all(&out);
}
