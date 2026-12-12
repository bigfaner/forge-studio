//! 档位词表单元测试：六值封闭集、含义文本快照、旧值换算与归一，期望值对照参照实现。

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{
    DELIVERY_TIERS, TIER_MEANINGS, Tier, legacy_tier_to_tier, normalize_tiers, tier_meaning,
    tiers_description,
};

const fn strings() -> [&'static str; 6] {
    [
        "ui",
        "public-api",
        "internal-api",
        "function",
        "chore",
        "docs",
    ]
}

#[test]
fn six_tier_vocabulary_matches_reference() {
    let values: Vec<&str> = DELIVERY_TIERS.iter().map(|t| t.as_str()).collect();
    assert_eq!(values, strings());
    for value in strings() {
        assert_eq!(
            Tier::parse(value),
            DELIVERY_TIERS.iter().find(|t| t.as_str() == value).copied()
        );
    }
    assert_eq!(Tier::parse("no-such-tier"), None);
}

#[test]
fn tier_meanings_match_reference_wording() {
    let meanings: [(&str, &str, &str, &str); 6] = [
        (
            "ui",
            "终端用户界面交互，只是形态或平台不同",
            "原型走查",
            "e2e：起真实应用黑盒驱动",
        ),
        (
            "public-api",
            "系统边界之外的调用接口：HTTP、gRPC、WebSocket、命令行等",
            "契约文档，命令行的契约是用法说明",
            "e2e：起真实服务黑盒调用，偏契约测试",
        ),
        (
            "internal-api",
            "系统边界之内的接口，验证需要真实模块或外部资源参与",
            "无",
            "集成：测试进程内组装真实模块",
        ),
        (
            "function",
            "验证可以全部用替身完成的实现，含类型声明、schema 与提示词",
            "无",
            "单元：白盒单测",
        ),
        (
            "chore",
            "行为中性的工程事务：版本递增、登记与清理、配置；改变对外行为的配置改动不属此档",
            "无",
            "质量门与逐条判据",
        ),
        ("docs", "给人读的说明", "无", "质量门与逐条判据"),
    ];
    for (tier, (value, deliverable, practice, verification)) in DELIVERY_TIERS.iter().zip(meanings)
    {
        assert_eq!(tier.as_str(), value);
        let m = tier_meaning(*tier);
        assert_eq!(m.deliverable, deliverable);
        assert_eq!(m.practice, practice);
        assert_eq!(m.verification, verification);
    }
    for m in &TIER_MEANINGS {
        assert_ne!(m.deliverable, "");
        assert_ne!(m.verification, "");
    }
}

#[test]
fn legacy_values_map_to_six_tiers() {
    let cases: [(&str, Tier); 15] = [
        ("ui", Tier::Ui),
        ("desktop", Tier::Ui),
        ("mobile-app", Tier::Ui),
        ("tui", Tier::Ui),
        ("browser-extension", Tier::Ui),
        ("web-server", Tier::PublicApi),
        ("cli", Tier::PublicApi),
        ("api", Tier::InternalApi),
        ("mq", Tier::InternalApi),
        ("cron", Tier::InternalApi),
        ("db-migration", Tier::InternalApi),
        ("library", Tier::Function),
        ("sdk", Tier::Function),
        ("pure-logic", Tier::Function),
        ("docs", Tier::Docs),
    ];
    for (legacy, expected) in cases {
        assert_eq!(legacy_tier_to_tier(legacy), Some(expected));
    }
    assert_eq!(legacy_tier_to_tier("no-such-tier"), None);
}

fn strings_of(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}

#[test]
fn normalize_maps_legacy_and_keeps_new_values() {
    assert_eq!(
        normalize_tiers(&strings_of(&["ui", "api", "function", "pure-logic"])),
        vec![Tier::Ui, Tier::InternalApi, Tier::Function]
    );
    assert_eq!(
        normalize_tiers(&strings_of(&["pure-logic", "library", "pure-logic", "sdk"])),
        vec![Tier::Function]
    );
}

#[test]
fn normalize_dedups_and_drops_out_of_vocabulary() {
    assert_eq!(
        normalize_tiers(&strings_of(&["ui", "desktop", "ui"])),
        vec![Tier::Ui]
    );
    assert_eq!(
        normalize_tiers(&strings_of(&["api", "pure-logic"])),
        vec![Tier::InternalApi, Tier::Function]
    );
    assert_eq!(normalize_tiers(&strings_of(&[])), Vec::new());
    assert_eq!(
        normalize_tiers(&strings_of(&["ui", "no-such-tier", "docs"])),
        vec![Tier::Ui, Tier::Docs]
    );
}

#[test]
fn tiers_description_is_program_generated_from_meanings() {
    let description = tiers_description();
    let lines: Vec<&str> = description.lines().collect();
    assert_eq!(lines.len(), 6);
    for (line, tier) in lines.iter().zip(DELIVERY_TIERS) {
        let m = tier_meaning(tier);
        assert_eq!(
            line,
            &format!(
                "  - {}：交付物是{}；交付做法是{}；验证方式是{}。",
                tier.as_str(),
                m.deliverable,
                m.practice,
                m.verification
            )
        );
    }
}
