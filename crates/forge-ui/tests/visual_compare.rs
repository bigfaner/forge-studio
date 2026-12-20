//! 掩膜比对测试目标：基线自比（慢层收口）与比对器自反例单元（快层）。
//! 快层默认无 `FORGE_VISUAL_BASELINE`，`baseline_masked_compare` 空转 skip。
#[path = "visual/compare.rs"]
mod compare;

use compare::{
    CONNECTED_DIFF_MIN_PIXELS, ElementBounds, MASK_AREA_MAX_RATIO, MaskRect, SNAPSHOT_COUNT,
    baseline_dir_from_env, compare, load_bounds, load_image, load_manifest, mask_reasons,
    walkthrough_out_dir,
};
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
