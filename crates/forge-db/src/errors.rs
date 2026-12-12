//! 开库与迁移的错误类型。

/// 开库、迁移与迁移前备份过程中的错误。
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// SQLite 层错误原样上抛，含忙错误（不重试包装）。
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// 文件系统错误（建目录、备份落位等）。
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// 外键约束无法开启：`foreign_keys` 是逐连接 PRAGMA，回读非 1 即拒开。
    #[error("foreign keys unavailable")]
    ForeignKeysUnavailable,
    /// PRAGMA 配置未被应用（fail-closed）。
    #[error("pragma {name} was not applied")]
    PragmaUnapplied {
        /// 未生效的 PRAGMA 名。
        name: &'static str,
    },
    /// 已应用版本的语句集指纹与当前代码不一致（迁移被直改），明确拒开。
    #[error("migration digest mismatch at version {version}")]
    DigestMismatch {
        /// 指纹不一致的迁移版本。
        version: u32,
        /// 当前代码语句集算出的指纹。
        expected: String,
        /// 库内现存指纹。
        found: String,
    },
    /// 库内本域版本高于本应用支持的版本上限，明确拒开。
    #[error("schema version {found} is ahead of supported maximum {max}")]
    VersionAhead {
        /// 库内现版本。
        found: u32,
        /// 代码支持的版本上限。
        max: u32,
    },
    /// 迁移前备份失败：fail-closed，不应用任何迁移。
    #[error("backup before migration failed: {0}")]
    Backup(String),
}
