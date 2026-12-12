# 并入根 Cargo.toml 的片段

建 Cargo 工作区时把下面两段并进根 `Cargo.toml`，各成员 crate 的 `[lints] workspace = true`。

```toml
[workspace.lints.rust]
unsafe_code = "forbid"
missing_docs = "warn"

[workspace.lints.clippy]
all = { level = "warn", priority = -1 }
pedantic = { level = "warn", priority = -1 }
unwrap_used = "warn"
expect_used = "warn"
panic = "warn"
todo = "warn"
dbg_macro = "warn"
print_stdout = "warn"
print_stderr = "warn"
```

`print_stdout` 与 `print_stderr` 在 `forge-cli` 的 `install` 里是正当的（它要给人打印清单与可复制的命令），在那几个模块上用 `#[allow(clippy::print_stdout, clippy::print_stderr)]` 逐处放开，不在 crate 级放开。

配合的质量门：`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`。
