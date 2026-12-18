//! 架构边界检查与统一质量门（`cargo lint` / `cargo gate`）入口。

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

#[expect(
    clippy::print_stderr,
    reason = "CLI 入口需要向标准错误报告参数错误或定位失败"
)]
fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let command = args.next();
    if command.as_deref() == Some("commit-msg") {
        return run_commit_msg(args.next().as_deref());
    }

    let Some(root) = workspace_root() else {
        eprintln!("error[forge-lints]: 找不到工作区根目录");
        return ExitCode::FAILURE;
    };

    match command.as_deref() {
        None | Some("boundaries") => run_boundaries(&root),
        Some("comments") => run_comment_density(&root, find_ast_grep().as_deref()),
        Some("gate") => run_gate(&root),
        Some(other) => {
            eprintln!(
                "error[forge-lints]: 未知子命令 `{other}`\n   = help: 用法：`cargo lint`（边界检查）、`cargo run -p forge-lints -- comments`（注释密度）、`commit-msg <msgfile>`（提交信息校验）或 `cargo gate`（全套质量门）"
            );
            ExitCode::FAILURE
        }
    }
}

fn workspace_root() -> Option<PathBuf> {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
}

#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "CLI 边界检查需要打印诊断与通过状态"
)]
fn run_boundaries(root: &Path) -> ExitCode {
    let metadata = match forge_lints::load_metadata(root) {
        Ok(meta) => meta,
        Err(err) => {
            eprintln!("error[forge-lints]: {err}");
            return ExitCode::FAILURE;
        }
    };

    let diagnostics = forge_lints::check_workspace(&metadata);
    if diagnostics.is_empty() {
        println!(
            "PASS {} / {} / {} / {} / {}",
            forge_lints::BOUNDARIES,
            forge_lints::EXTERNAL_BOUNDARIES,
            forge_lints::NORMAL_FEATURES,
            forge_lints::PROD_NO_TEST_DEPS,
            forge_lints::WORKSPACE_LINTS
        );
        return ExitCode::SUCCESS;
    }

    for diag in &diagnostics {
        eprintln!("{diag}\n");
    }
    eprintln!("FAILED: 共 {} 处架构边界违规", diagnostics.len());
    ExitCode::FAILURE
}

#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "CLI 注释密度检查需要打印诊断与通过状态"
)]
fn run_comment_density(root: &Path, ast_grep_bin: Option<&str>) -> ExitCode {
    let Some(bin) = ast_grep_bin else {
        eprintln!("error[missing-tool]: 未找到 `ast-grep`（或 `sg`）可执行文件");
        eprintln!("   = help: 请先执行 `cargo install --locked ast-grep` 后复跑");
        return ExitCode::FAILURE;
    };

    let diagnostics = match forge_lints::check_comment_density(root, bin) {
        Ok(diags) => diags,
        Err(err) => {
            eprintln!("error[{}]: {err}", forge_lints::COMMENT_DENSITY);
            return ExitCode::FAILURE;
        }
    };

    if diagnostics.is_empty() {
        println!("PASS {}", forge_lints::COMMENT_DENSITY);
        return ExitCode::SUCCESS;
    }

    for diag in &diagnostics {
        eprintln!("{diag}\n");
    }
    eprintln!(
        "FAILED: 共 {} 个文件注释密度超标（上限 max(1 行, 非空行 5%)）",
        diagnostics.len()
    );
    ExitCode::FAILURE
}

#[expect(
    clippy::print_stderr,
    reason = "commit-msg 子命令需要打印 rustc 同形诊断与定位失败信息"
)]
fn run_commit_msg(msgfile: Option<&str>) -> ExitCode {
    let Some(msgfile) = msgfile else {
        eprintln!("error[forge-lints]: 用法：forge-lints commit-msg <msgfile>");
        return ExitCode::FAILURE;
    };

    let cwd = match env::current_dir() {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("error[forge-lints]: 无法读取当前目录：{err}");
            return ExitCode::FAILURE;
        }
    };
    let Some(root) = forge_lints::repo_root_from(&cwd) else {
        eprintln!("error[forge-lints]: 从当前目录向上找不到工作区根（需含 Cargo.toml 与 lints/）");
        return ExitCode::FAILURE;
    };

    let first_line = match forge_lints::read_first_line(Path::new(msgfile)) {
        Ok(line) => line,
        Err(err) => {
            eprintln!("error[{}]: {err}", forge_lints::COMMIT_MSG);
            return ExitCode::FAILURE;
        }
    };

    let errors = forge_lints::check_commit_msg(&first_line, &forge_lints::FsProbe::new(root));
    if errors.is_empty() {
        return ExitCode::SUCCESS;
    }

    for error in &errors {
        eprintln!("error[{}]: {}", forge_lints::COMMIT_MSG, error.message);
        eprintln!(" --> {msgfile}:1:{}", error.column);
        eprintln!("  = help: {}", forge_lints::EXPECTED_FORM);
    }
    eprintln!("提交被拒绝：修复提交信息首行后重试");
    ExitCode::FAILURE
}

struct GateStep {
    name: &'static str,
    outcome: StepOutcome,
}

enum StepOutcome {
    Passed,
    Failed { command: String, fix_hint: String },
}

enum ToolRequirement<'a> {
    None,
    CargoSubcommand {
        subcommand: &'a str,
        install_cmd: &'a str,
    },
    Binary {
        bin: &'a str,
        install_cmd: &'a str,
    },
}

struct StepSpec<'a> {
    name: &'static str,
    program: &'a Path,
    args: &'a [&'a str],
    envs: &'a [(&'a str, &'a str)],
    requirement: ToolRequirement<'a>,
    display_cmd: &'a str,
    fix_hint: &'a str,
}

#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "统一质量门入口需要逐项打印步骤标题与最终汇总"
)]
fn run_gate(root: &Path) -> ExitCode {
    let cargo = cargo_bin();
    let sg = find_ast_grep();

    let mut steps = run_lint_steps(root, sg.as_deref());
    steps.extend(run_cargo_steps(root, &cargo));

    println!("\n================ 质量门汇总 ================");
    let mut failed = 0usize;
    for step in &steps {
        match &step.outcome {
            StepOutcome::Passed => println!("  PASS  {}", step.name),
            StepOutcome::Failed { command, fix_hint } => {
                failed += 1;
                eprintln!("  FAIL  {}", step.name);
                eprintln!("        复现：{command}");
                eprintln!("        修复：{fix_hint}");
            }
        }
    }

    if failed == 0 {
        println!("ALL GATES PASSED ({}/{})", steps.len(), steps.len());
        ExitCode::SUCCESS
    } else {
        eprintln!(
            "\nGATE FAILED: {failed}/{} 项未通过（按上方指引一次修全后复跑 `cargo gate`）",
            steps.len()
        );
        ExitCode::FAILURE
    }
}

#[expect(clippy::print_stdout, reason = "打印边界与注释密度检查步骤标题")]
fn run_lint_steps(root: &Path, sg: Option<&str>) -> Vec<GateStep> {
    println!("==> 1/11 forge-lints（架构边界与 lint 继承）");
    let boundary_step = GateStep {
        name: "1/11 forge-lints（架构边界与 lint 继承）",
        outcome: if run_boundaries(root) == ExitCode::SUCCESS {
            StepOutcome::Passed
        } else {
            StepOutcome::Failed {
                command: "cargo lint".to_owned(),
                fix_hint:
                    "按上方 error[...] 中的 help 指引修正依赖边界或补全 `[lints] workspace = true`"
                        .to_owned(),
            }
        },
    };

    let ast_test = run_ast_grep_step(
        root,
        sg,
        "2/11 ast-grep test（源码规则自测）",
        &["test", "--skip-snapshot-tests"],
        "ast-grep test --skip-snapshot-tests",
        "检查 lints/rules/*.yml 与 lints/rule-tests/*.yml 的用例是否匹配",
    );
    let ast_scan = run_ast_grep_step(
        root,
        sg,
        "3/11 ast-grep scan（源码规则扫描）",
        &["scan"],
        "ast-grep scan",
        "按上方 ast-grep 输出的精确位置与 note 指引修复源码违规",
    );

    println!("\n==> 4/11 comment-density（注释密度 ≤ 5%）");
    let comment_step = GateStep {
        name: "4/11 comment-density（注释密度 ≤ 5%）",
        outcome: if run_comment_density(root, sg) == ExitCode::SUCCESS {
            StepOutcome::Passed
        } else {
            StepOutcome::Failed {
                command: "cargo run -p forge-lints -- comments".to_owned(),
                fix_hint: "删去复述代码或类型的冗余注释，使每个文件纯注释行 ≤ max(1, 非空行 5%)"
                    .to_owned(),
            }
        },
    };

    vec![boundary_step, ast_test, ast_scan, comment_step]
}

fn run_cargo_steps(root: &Path, cargo: &Path) -> Vec<GateStep> {
    let machete = PathBuf::from("cargo-machete");
    let specs = [
        StepSpec {
            name: "5/11 cargo fmt（代码格式）",
            program: cargo,
            args: &["fmt", "--all", "--", "--check"],
            envs: &[],
            requirement: ToolRequirement::None,
            display_cmd: "cargo fmt --all -- --check",
            fix_hint: "运行 `cargo fmt --all` 自动格式化后再复跑",
        },
        StepSpec {
            name: "6/11 cargo clippy（静态检查）",
            program: cargo,
            args: &[
                "clippy",
                "--workspace",
                "--all-targets",
                "--all-features",
                "--",
                "-D",
                "warnings",
            ],
            envs: &[],
            requirement: ToolRequirement::None,
            display_cmd: "cargo clippy --workspace --all-targets --all-features -- -D warnings",
            fix_hint: "按 clippy 报错位置修复；确需豁免请使用 `#[expect(..., reason = \"...\")]`",
        },
        StepSpec {
            name: "7/11 cargo doc（文档与断链检查）",
            program: cargo,
            args: &["doc", "--workspace", "--no-deps", "--all-features"],
            envs: &[("RUSTDOCFLAGS", "-D warnings")],
            requirement: ToolRequirement::None,
            display_cmd: "RUSTDOCFLAGS=\"-D warnings\" cargo doc --workspace --no-deps --all-features",
            fix_hint: "修复文档注释中的断链或裸 URL",
        },
        StepSpec {
            name: "8/11 cargo hack（feature 组合编译）",
            program: cargo,
            args: &["hack", "check", "--workspace", "--feature-powerset"],
            envs: &[],
            requirement: ToolRequirement::CargoSubcommand {
                subcommand: "hack",
                install_cmd: "cargo install --locked cargo-hack",
            },
            display_cmd: "cargo hack check --workspace --feature-powerset",
            fix_hint: "修复特定 feature 组合下的条件编译错误（如缺少 #[cfg(feature = \"...\")] 门控）",
        },
        StepSpec {
            name: "9/11 cargo deny（安全公告 / 许可证 / 依赖规范）",
            program: cargo,
            args: &["deny", "check"],
            envs: &[],
            requirement: ToolRequirement::CargoSubcommand {
                subcommand: "deny",
                install_cmd: "cargo install --locked cargo-deny",
            },
            display_cmd: "cargo deny check",
            fix_hint: "按 cargo-deny 输出的依赖链修复许可证、安全公告或工作区依赖重复问题，或经评审更新 deny.toml",
        },
        StepSpec {
            name: "10/11 cargo machete（未使用依赖检查）",
            program: &machete,
            args: &[],
            envs: &[],
            requirement: ToolRequirement::Binary {
                bin: "cargo-machete",
                install_cmd: "cargo install --locked cargo-machete",
            },
            display_cmd: "cargo machete",
            fix_hint: "移除 Cargo.toml 中未使用的依赖；骨架预留依赖需在 [package.metadata.cargo-machete] 显式登记",
        },
        StepSpec {
            name: "11/11 cargo test（工作区全量测试）",
            program: cargo,
            args: &["test", "--workspace", "--all-features"],
            envs: &[],
            requirement: ToolRequirement::None,
            display_cmd: "cargo test --workspace --all-features",
            fix_hint: "根据失败测试名称定位并修复回归",
        },
    ];
    specs
        .iter()
        .map(|spec| run_step(root, cargo, spec))
        .collect()
}

#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "打印当前执行的门禁步骤与缺失工具错误"
)]
fn run_ast_grep_step(
    root: &Path,
    bin: Option<&str>,
    name: &'static str,
    args: &[&str],
    display_cmd: &str,
    fix_hint: &str,
) -> GateStep {
    println!("\n==> {name}");
    let Some(program) = bin else {
        eprintln!("error[missing-tool]: 未找到 `ast-grep`（或 `sg`）可执行文件");
        eprintln!("   = help: 请先执行 `cargo install --locked ast-grep` 后复跑 `cargo gate`");
        return GateStep {
            name,
            outcome: StepOutcome::Failed {
                command: display_cmd.to_owned(),
                fix_hint: "先安装工具：`cargo install --locked ast-grep`".to_owned(),
            },
        };
    };

    let status = Command::new(program).args(args).current_dir(root).status();

    match status {
        Ok(exit) if exit.success() => GateStep {
            name,
            outcome: StepOutcome::Passed,
        },
        Ok(_) => GateStep {
            name,
            outcome: StepOutcome::Failed {
                command: display_cmd.to_owned(),
                fix_hint: fix_hint.to_owned(),
            },
        },
        Err(err) => {
            eprintln!("error[gate-exec]: 启动 `{program}` 失败：{err}");
            GateStep {
                name,
                outcome: StepOutcome::Failed {
                    command: display_cmd.to_owned(),
                    fix_hint: "确认 `ast-grep` 已正确安装并在 PATH 中".to_owned(),
                },
            }
        }
    }
}

#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "打印当前执行的门禁步骤与缺失工具错误"
)]
fn run_step(root: &Path, cargo: &Path, spec: &StepSpec<'_>) -> GateStep {
    println!("\n==> {}", spec.name);
    if let Some((missing_name, install_cmd)) = missing_tool(cargo, &spec.requirement) {
        eprintln!("error[missing-tool]: 未安装 `{missing_name}`");
        eprintln!("   = help: 请先执行 `{install_cmd}` 后复跑 `cargo gate`");
        return GateStep {
            name: spec.name,
            outcome: StepOutcome::Failed {
                command: spec.display_cmd.to_owned(),
                fix_hint: format!("先安装工具：`{install_cmd}`"),
            },
        };
    }

    let mut cmd = Command::new(spec.program);
    cmd.args(spec.args).current_dir(root);
    for &(key, value) in spec.envs {
        cmd.env(key, value);
    }

    match cmd.status() {
        Ok(exit) if exit.success() => GateStep {
            name: spec.name,
            outcome: StepOutcome::Passed,
        },
        Ok(_) => GateStep {
            name: spec.name,
            outcome: StepOutcome::Failed {
                command: spec.display_cmd.to_owned(),
                fix_hint: spec.fix_hint.to_owned(),
            },
        },
        Err(err) => {
            eprintln!(
                "error[gate-exec]: 启动 `{}` 失败：{err}",
                spec.program.display()
            );
            GateStep {
                name: spec.name,
                outcome: StepOutcome::Failed {
                    command: spec.display_cmd.to_owned(),
                    fix_hint: spec.fix_hint.to_owned(),
                },
            }
        }
    }
}

fn missing_tool<'a>(cargo: &Path, req: &ToolRequirement<'a>) -> Option<(&'a str, &'a str)> {
    match req {
        ToolRequirement::None => None,
        ToolRequirement::CargoSubcommand {
            subcommand,
            install_cmd,
        } => {
            let ok = Command::new(cargo)
                .args([*subcommand, "--version"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if ok {
                None
            } else {
                Some((*subcommand, *install_cmd))
            }
        }
        ToolRequirement::Binary { bin, install_cmd } => {
            if binary_available(bin) {
                None
            } else {
                Some((*bin, *install_cmd))
            }
        }
    }
}

fn cargo_bin() -> PathBuf {
    env::var_os("CARGO").map_or_else(|| PathBuf::from("cargo"), PathBuf::from)
}

fn find_ast_grep() -> Option<String> {
    ["ast-grep", "sg"]
        .into_iter()
        .find(|bin| binary_available(bin))
        .map(str::to_owned)
}

fn binary_available(program: &str) -> bool {
    Command::new(program)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
