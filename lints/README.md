# lint

架构与代码规范的机械检查，用 Rust 写成，只依赖标准库，跨平台。

## 运行

```text
cargo run -p forge-lints
```

违规时逐条打印 `FAIL <规则> <位置与说明>`，退出码为 1。它和 `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings` 一起构成提交前的质量门。

## 它守什么

| 规则 | 在哪改 |
|---|---|
| crate 间依赖方向、外部库归属（`rmcp`、`rusqlite`、`tokio`、`clap` 各只能出现在哪些 crate） | `src/lib.rs` 的 `internal_allowed` 与 `external_forbidden` |
| 每个 `crates/` 下的 crate 都已登记、都用 `[lints] workspace = true` 继承工作区 lint | 同上，`check_crate_boundaries` |
| `forge-infra` 不引用规格域（只认 `forge_spec`、`spec::`、`Spec` 开头再接大写字母的类型名三种写法；目录键名 `spec.dir`、`spec.dossier_dir` 是字符串数据，已放行） | `source_rule_hits` |
| `forge-db` 只有数据库 | 同上 |
| `forge-mcp` 不往标准输出写非协议内容（`eprintln!` 不算） | 同上 |
| 错误码名全大写 | 同上 |
| 注释不写任务号、bug 编号、文件与行号引用 | 同上 |

编译警告、禁 `unwrap` 与 `panic`、格式由工作区 lint 配置与 clippy、rustfmt 承担，配置在根 `Cargo.toml` 的 `[workspace.lints]`。`install` 要给人打印清单，在那几个模块上逐处 `#[allow(clippy::print_stdout, clippy::print_stderr)]`。

## 新增规则

规则是普通代码：在 `source_rule_hits` 或边界表里加一条，同时在 `tests/self_test.rs` 里加一个「该报的能报、不该报的不报」的用例，再跑 `cargo test -p forge-lints`。

新增 crate 时先在 `internal_allowed` 登记它的依赖边界，没登记的 crate 会被判失败。

## 无法机械判定、靠评审的几条

- 错误按码判断，不按 message 文案判断。
- 写事务要短，事务内不做慢操作。
- 测试替身只经构造参数注入，正式路径不读任何测试配置。
