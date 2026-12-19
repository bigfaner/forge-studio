//! 掩膜比对器（test-strategy §2）：只读盘、不起窗口，独立 `#[test]` 由
//! `visual_compare` 目标承载；`visual_walkthrough` 不挂本模块（其 target
//! 为 `harness = false`，`#[test]` 永不执行）。无 `FORGE_VISUAL_BASELINE`
//! 时空转 skip 留痕，不使快层失败。
use std::path::{Path, PathBuf};

use image::RgbaImage;

pub(crate) const MASK_AREA_MAX_RATIO: f64 = 0.05;
pub(crate) const UNMASKED_DIFF_MAX_RATIO: f64 = 0.02;
pub(crate) const CONNECTED_DIFF_MIN_PIXELS: usize = 64;
pub(crate) const CHANNEL_TOLERANCE: u32 = 12;
pub(crate) const SNAPSHOT_COUNT: usize = 9;

#[derive(Debug, Clone)]
pub(crate) struct MaskRect {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) reason: String,
}

#[derive(Debug, Clone)]
pub(crate) struct SnapshotSpec {
    pub(crate) scenario: String,
    pub(crate) name: String,
    pub(crate) file: String,
    pub(crate) masks: Vec<MaskRect>,
}

#[derive(Debug)]
pub(crate) struct DiffBlock {
    pub(crate) bbox: (u32, u32, u32, u32),
    pub(crate) pixels: usize,
}

#[derive(Debug)]
pub(crate) struct CompareOutcome {
    pub(crate) mask_ratio: f64,
    pub(crate) blocks: Vec<DiffBlock>,
    pub(crate) failures: Vec<String>,
}

impl CompareOutcome {
    pub(crate) fn is_green(&self) -> bool {
        self.failures.is_empty()
    }
}

pub(crate) fn baseline_dir_from_env() -> Option<PathBuf> {
    std::env::var_os("FORGE_VISUAL_BASELINE").map(PathBuf::from)
}

pub(crate) fn walkthrough_out_dir() -> PathBuf {
    std::env::var_os("FORGE_VISUAL_OUT").map_or_else(
        || {
            let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            manifest
                .join("..")
                .join("..")
                .join(".forge")
                .join("tmp")
                .join("walkthrough")
                .join("visual")
        },
        PathBuf::from,
    )
}

fn table_text<'a, T: toml_edit::TableLike>(table: &'a T, key: &str) -> Option<&'a str> {
    table.get(key).and_then(|item| item.as_str())
}

fn table_integer<T: toml_edit::TableLike>(table: &T, key: &str) -> Option<i64> {
    table.get(key).and_then(toml_edit::Item::as_integer)
}

fn parse_masks(value: Option<&toml_edit::Item>) -> Result<Vec<MaskRect>, String> {
    let Some(items) = value.and_then(toml_edit::Item::as_array) else {
        return Ok(Vec::new());
    };
    items
        .iter()
        .map(|item| {
            let table = item
                .as_inline_table()
                .ok_or_else(|| "掩膜项必须是内联表".to_string())?;
            let reason = table_text(table, "reason")
                .filter(|reason| !reason.trim().is_empty())
                .ok_or_else(|| "掩膜块 reason 必填".to_string())?;
            let field = |key: &str| -> Result<u32, String> {
                table_integer(table, key)
                    .ok_or_else(|| format!("掩膜块缺 {key}"))
                    .and_then(|raw| u32::try_from(raw).map_err(|_| format!("{key} 超出 u32")))
            };
            Ok(MaskRect {
                x: field("x")?,
                y: field("y")?,
                w: field("w")?,
                h: field("h")?,
                reason: reason.to_string(),
            })
        })
        .collect()
}

pub(crate) fn load_manifest(dir: &Path) -> Result<Vec<SnapshotSpec>, String> {
    let raw = std::fs::read_to_string(dir.join("manifest.toml"))
        .map_err(|error| format!("读 manifest.toml 失败：{error}"))?;
    let document: toml_edit::DocumentMut = raw
        .parse()
        .map_err(|error| format!("manifest.toml 解析失败：{error}"))?;
    let snapshots = document
        .get("snapshot")
        .and_then(toml_edit::Item::as_array_of_tables)
        .ok_or_else(|| "manifest.toml 缺 [[snapshot]] 表".to_string())?;
    snapshots
        .iter()
        .map(|table| {
            let text = |key: &str| -> Result<String, String> {
                table_text(table, key)
                    .map(str::to_string)
                    .ok_or_else(|| format!("[[snapshot]] 缺 {key}"))
            };
            Ok(SnapshotSpec {
                scenario: text("scenario")?,
                name: text("name")?,
                file: text("file")?,
                masks: parse_masks(table.get("masks"))?,
            })
        })
        .collect()
}

pub(crate) fn load_image(path: &Path) -> Result<RgbaImage, String> {
    Ok(image::open(path)
        .map_err(|error| format!("读图 {} 失败：{error}", path.display()))?
        .into_rgba8())
}

fn mask_area(masks: &[MaskRect], width: u32, height: u32) -> u64 {
    masks
        .iter()
        .map(|mask| {
            let right = mask.x.saturating_add(mask.w).min(width);
            let bottom = mask.y.saturating_add(mask.h).min(height);
            let left = mask.x.min(right);
            let top = mask.y.min(bottom);
            u64::from(right - left) * u64::from(bottom - top)
        })
        .sum()
}

fn channels_near(left: image::Rgba<u8>, right: image::Rgba<u8>) -> bool {
    left.0[..3]
        .iter()
        .zip(right.0[..3].iter())
        .all(|(&a, &b)| i32::from(a).abs_diff(i32::from(b)) <= CHANNEL_TOLERANCE)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "像素索引小于图像总面积，截断到 u32 不丢信息"
)]
fn pixel_coords(index: usize, width: u32) -> (u32, u32) {
    let index = index as u32;
    (index % width, index / width)
}

fn flat_index(x: u32, y: u32, width: u32) -> usize {
    (y * width + x) as usize
}

fn flood_fill_blocks(diff: &[bool], width: u32, height: u32) -> Vec<DiffBlock> {
    let mut visited = vec![false; diff.len()];
    let mut blocks = Vec::new();
    for (start, &seed) in diff.iter().enumerate() {
        if !seed || visited[start] {
            continue;
        }
        let mut stack = vec![start];
        visited[start] = true;
        let (mut min_x, mut min_y) = (u32::MAX, u32::MAX);
        let (mut max_x, mut max_y) = (0_u32, 0_u32);
        let mut pixels = 0_usize;
        while let Some(index) = stack.pop() {
            let (x, y) = pixel_coords(index, width);
            pixels += 1;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
            let neighbors = [
                x.checked_sub(1).map(|nx| (nx, y)),
                (x + 1 < width).then_some((x + 1, y)),
                y.checked_sub(1).map(|ny| (x, ny)),
                (y + 1 < height).then_some((x, y + 1)),
            ];
            for neighbor in neighbors.into_iter().flatten() {
                let index = flat_index(neighbor.0, neighbor.1, width);
                if diff[index] && !visited[index] {
                    visited[index] = true;
                    stack.push(index);
                }
            }
        }
        blocks.push(DiffBlock {
            bbox: (min_x, min_y, max_x - min_x + 1, max_y - min_y + 1),
            pixels,
        });
    }
    blocks
}

pub(crate) fn compare(
    baseline: &RgbaImage,
    current: &RgbaImage,
    masks: &[MaskRect],
) -> Result<CompareOutcome, String> {
    if baseline.dimensions() != current.dimensions() {
        return Err(format!(
            "尺寸不一致：基线 {:?} ≠ 当前 {:?}",
            baseline.dimensions(),
            current.dimensions()
        ));
    }
    let (width, height) = baseline.dimensions();
    let total_pixels = width as usize * height as usize;
    let mask_pixels = mask_area(masks, width, height);
    #[expect(
        clippy::cast_precision_loss,
        reason = "面积比转浮点比较，40 万像素级精度足够"
    )]
    let mask_ratio = mask_pixels as f64 / total_pixels as f64;
    let mut failures = Vec::new();
    if mask_ratio > MASK_AREA_MAX_RATIO {
        failures.push(format!(
            "掩膜面积占比 {mask_ratio:.4} 超 {MASK_AREA_MAX_RATIO}（{mask_pixels} / {total_pixels} px）"
        ));
    }

    let mut diff = vec![false; total_pixels];
    let mut unmasked_diff_pixels = 0_usize;
    for (index, (baseline_pixel, current_pixel)) in
        baseline.pixels().zip(current.pixels()).enumerate()
    {
        if channels_near(*baseline_pixel, *current_pixel) {
            continue;
        }
        let (x, y) = pixel_coords(index, width);
        let masked = masks.iter().any(|mask| {
            x >= mask.x
                && x < mask.x.saturating_add(mask.w)
                && y >= mask.y
                && y < mask.y.saturating_add(mask.h)
        });
        if !masked {
            diff[index] = true;
            unmasked_diff_pixels += 1;
        }
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "像素占比转浮点比较，40 万像素级精度足够"
    )]
    let unmasked_diff_ratio = unmasked_diff_pixels as f64 / total_pixels as f64;
    if unmasked_diff_ratio > UNMASKED_DIFF_MAX_RATIO {
        failures.push(format!(
            "未掩膜差异占比 {unmasked_diff_ratio:.4} 超 {UNMASKED_DIFF_MAX_RATIO}（{unmasked_diff_pixels} / {total_pixels} px）"
        ));
    }
    let blocks = flood_fill_blocks(&diff, width, height);
    let oversized = blocks
        .iter()
        .filter(|block| block.pixels >= CONNECTED_DIFF_MIN_PIXELS);
    for block in oversized {
        failures.push(format!(
            "连通差异区 {} px ≥ {CONNECTED_DIFF_MIN_PIXELS}，bbox=({}, {}, {}, {})",
            block.pixels, block.bbox.0, block.bbox.1, block.bbox.2, block.bbox.3
        ));
    }
    Ok(CompareOutcome {
        mask_ratio,
        blocks,
        failures,
    })
}

pub(crate) fn mask_reasons(masks: &[MaskRect]) -> Vec<String> {
    masks.iter().map(|mask| mask.reason.clone()).collect()
}
