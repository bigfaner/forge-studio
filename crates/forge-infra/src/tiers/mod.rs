//! 交付档位词表：六档封闭集、各档含义文本、旧值换算与保序去重归一。

use std::collections::HashSet;
use std::str::FromStr;

#[cfg(test)]
mod tests;

/// 交付档位六值封闭集，顺序即总纲渲染顺序。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Tier {
    /// 终端用户界面交互。
    Ui,
    /// 系统边界之外的调用接口。
    PublicApi,
    /// 系统边界之内的接口。
    InternalApi,
    /// 替身可全验的实现。
    Function,
    /// 行为中性的工程事务。
    Chore,
    /// 给人读的说明。
    Docs,
}

impl Tier {
    /// 词表值（与 dsh 的字符串值逐字一致）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ui => "ui",
            Self::PublicApi => "public-api",
            Self::InternalApi => "internal-api",
            Self::Function => "function",
            Self::Chore => "chore",
            Self::Docs => "docs",
        }
    }
}

impl FromStr for Tier {
    type Err = ();

    fn from_str(v: &str) -> Result<Self, Self::Err> {
        Self::parse(v).ok_or(())
    }
}

impl Tier {
    /// 词表值解析：仅接受六值封闭集，词表外返回 `None`。
    #[must_use]
    pub fn parse(v: &str) -> Option<Self> {
        match v {
            "ui" => Some(Self::Ui),
            "public-api" => Some(Self::PublicApi),
            "internal-api" => Some(Self::InternalApi),
            "function" => Some(Self::Function),
            "chore" => Some(Self::Chore),
            "docs" => Some(Self::Docs),
            _ => None,
        }
    }
}

/// 交付档位六值词表（顺序即总纲渲染顺序）。
pub const DELIVERY_TIERS: [Tier; 6] = [
    Tier::Ui,
    Tier::PublicApi,
    Tier::InternalApi,
    Tier::Function,
    Tier::Chore,
    Tier::Docs,
];

/// 单档含义三要素：交付物 / 交付做法 / 验证方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TierMeaning {
    /// 交付物。
    pub deliverable: &'static str,
    /// 交付做法。
    pub practice: &'static str,
    /// 验证方式。
    pub verification: &'static str,
}

/// 六档含义表，顺序与 [`DELIVERY_TIERS`] 一一对应。
pub const TIER_MEANINGS: [TierMeaning; 6] = [
    TierMeaning {
        deliverable: "终端用户界面交互，只是形态或平台不同",
        practice: "原型走查",
        verification: "e2e：起真实应用黑盒驱动",
    },
    TierMeaning {
        deliverable: "系统边界之外的调用接口：HTTP、gRPC、WebSocket、命令行等",
        practice: "契约文档，命令行的契约是用法说明",
        verification: "e2e：起真实服务黑盒调用，偏契约测试",
    },
    TierMeaning {
        deliverable: "系统边界之内的接口，验证需要真实模块或外部资源参与",
        practice: "无",
        verification: "集成：测试进程内组装真实模块",
    },
    TierMeaning {
        deliverable: "验证可以全部用替身完成的实现，含类型声明、schema 与提示词",
        practice: "无",
        verification: "单元：白盒单测",
    },
    TierMeaning {
        deliverable: "行为中性的工程事务：版本递增、登记与清理、配置；改变对外行为的配置改动不属此档",
        practice: "无",
        verification: "质量门与逐条判据",
    },
    TierMeaning {
        deliverable: "给人读的说明",
        practice: "无",
        verification: "质量门与逐条判据",
    },
];

/// 取单档含义（与 [`DELIVERY_TIERS`] 的下标一一对应）。
#[must_use]
pub const fn tier_meaning(tier: Tier) -> &'static TierMeaning {
    &TIER_MEANINGS[tier as usize]
}

/// 存量旧值 → 档位：覆盖 task-loop 现行 facets 十五值与旧四值词表的直通值。
/// 未登记值返回 `None`，由调用方决定丢弃或报错。
#[must_use]
pub fn legacy_tier_to_tier(v: &str) -> Option<Tier> {
    match v {
        "ui" | "desktop" | "mobile-app" | "tui" | "browser-extension" => Some(Tier::Ui),
        "web-server" | "cli" => Some(Tier::PublicApi),
        "api" | "mq" | "cron" | "db-migration" => Some(Tier::InternalApi),
        "library" | "sdk" | "pure-logic" => Some(Tier::Function),
        "docs" => Some(Tier::Docs),
        _ => None,
    }
}

/// 批量归一：旧值换算、已是新值的原样保留，词表外值丢弃；按输入顺序保序去重；空输入归空。
/// 读侧换算与写侧归一共享本函数。
#[must_use]
pub fn normalize_tiers(values: &[String]) -> Vec<Tier> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for value in values {
        let tier = Tier::parse(value).or_else(|| legacy_tier_to_tier(value));
        if let Some(tier) = tier
            && seen.insert(tier)
        {
            result.push(tier);
        }
    }
    result
}

/// tiers 六档含义的程序生成文本（每档一行：`  - ui：交付物是…；交付做法是…；验证方式是…。`）。
/// 含义单源 = [`TIER_MEANINGS`]，说明文本不手抄。
#[must_use]
pub fn tiers_description() -> String {
    DELIVERY_TIERS
        .iter()
        .map(|tier| {
            let m = tier_meaning(*tier);
            format!(
                "  - {}：交付物是{}；交付做法是{}；验证方式是{}。",
                tier.as_str(),
                m.deliverable,
                m.practice,
                m.verification
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}
