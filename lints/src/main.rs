//! 架构边界检查与统一质量门（`cargo lint` / `cargo gate`）入口。

use std::env;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::thread::JoinHandle;

use chrono::Utc;
use forge_lints::gate_scope::{GateScope, resolve_scope};
use forge_lints::load_metadata;

const USAGE: &str = "用法：
  cargo lint                                   架构边界快检
  cargo run -p forge-lints -- comments         注释密度快检
  cargo run -p forge-lints -- commit-msg <msgfile>   提交信息校验
  cargo gate [范围参数]                         全套十一项质量门
  <任一命令> -h | --help                        查看该命令的帮助";

const GATE_HELP: &str = "cargo gate — 全套十一项质量门

用法：cargo gate [--changed[=<rev>] | -p <crate>...]

范围参数（只收窄 6 clippy / 7 doc / 8 hack / 11 test 四项，其余七项始终全量）：
  （不带参数）            全工作区；任务循环收尾、收口评审前跑一次
  --changed               相对 HEAD 的改动（含未跟踪文件）所在 crate 及其全部反向依赖
  --changed=<rev>         同上，改动相对指定提交
  -p, --package <crate>   显式指定 crate，可重复

任一改动路径落在 workspace 成员之外（根 Cargo.toml、lints/、vendor/、deny.toml 等）、
无改动或 git 执行失败时回退全工作区；crate 名不是 workspace 成员则直接报错。
全绿退出 0；失败项打印复现命令、日志路径与修复指引，退出 1。";

#[cfg(test)]
mod unformatted_files_tests {
    use super::unformatted_files;

    #[test]
    fn keeps_digits_in_file_names_and_strips_line_suffix() {
        let report =
            "Diff in Z:\\proj\\src\\foo2.rs at line 12:\nDiff in \\\\?\\Z:\\proj\\mod3.rs:7:\n";
        assert_eq!(
            unformatted_files(report),
            ["Z:\\proj\\src\\foo2.rs", "Z:\\proj\\mod3.rs"]
        );
    }
}

#[cfg(test)]
mod feature_change_tests {
    use super::feature_change_relevant;
    use std::path::PathBuf;

    fn temp_root(tag: &str, source: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-lints-feature-{tag}"));
        std::fs::create_dir_all(&dir).expect("建临时目录");
        std::fs::write(dir.join("lib.rs"), source).expect("写临时源文件");
        dir
    }

    #[test]
    fn plain_source_change_does_not_touch_feature_face() {
        let root = temp_root("plain", "fn main() {}\n");
        assert!(!feature_change_relevant(&root, &[PathBuf::from("lib.rs")]));
    }

    #[test]
    fn cfg_feature_macro_and_manifest_touch_feature_face() {
        let cfg = temp_root("cfg", "#[cfg(feature = \"x\")] fn a() {}\n");
        let cfg_bang = temp_root("bang", "let _ = cfg!(feature = \"x\");\n");
        let plain = temp_root("manifest", "fn main() {}\n");
        assert!(feature_change_relevant(&cfg, &[PathBuf::from("lib.rs")]));
        assert!(feature_change_relevant(
            &cfg_bang,
            &[PathBuf::from("lib.rs")]
        ));
        assert!(feature_change_relevant(
            &plain,
            &[PathBuf::from("crates/x/Cargo.toml")]
        ));
    }

    #[test]
    fn unreadable_source_counts_as_relevant() {
        let root = temp_root("missing", "");
        assert!(feature_change_relevant(
            &root,
            &[PathBuf::from("absent.rs")]
        ));
    }
}

#[cfg(test)]
mod doc_example_tests {
    use super::any_doc_examples;
    use std::path::PathBuf;

    fn temp_workspace(tag: &str, lib: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("forge-lints-doc-{tag}"));
        let src = root.join("crates").join("a").join("src");
        std::fs::create_dir_all(&src).expect("建临时目录");
        std::fs::write(src.join("lib.rs"), lib).expect("写临时源文件");
        root
    }

    #[test]
    fn plain_doc_comments_are_not_examples() {
        let root = temp_workspace("plain", "//! 模块说明\n/// 函数说明，无围栏\nfn f() {}\n");
        assert!(!any_doc_examples(&root));
    }

    #[test]
    fn fenced_block_in_doc_comment_is_an_example() {
        let root = temp_workspace("fenced", "/// ```\n/// let x = 1;\n/// ```\nfn f() {}\n");
        assert!(any_doc_examples(&root));
    }
}
#[expect(clippy::print_stdout, reason = "-h/--help 把用法打印到标准输出")]
fn print_help(text: &str) -> ExitCode {
    println!("{text}");
    ExitCode::SUCCESS
}

#[expect(
    clippy::print_stderr,
    reason = "CLI 入口需要向标准错误报告参数错误或定位失败"
)]
fn main() -> ExitCode {
    let mut raw = env::args().skip(1);
    let command = raw.next();
    if matches!(command.as_deref(), Some("-h" | "--help")) {
        return print_help(USAGE);
    }
    if command.as_deref() == Some("commit-msg") {
        return run_commit_msg(raw.next().as_deref());
    }
    let args: Vec<String> = raw.collect();
    let wants_help = args
        .iter()
        .any(|arg| matches!(arg.as_str(), "-h" | "--help"));

    let Some(root) = workspace_root() else {
        eprintln!("error[forge-lints]: 找不到工作区根目录");
        return ExitCode::FAILURE;
    };

    match command.as_deref() {
        Some("gate") if wants_help => print_help(GATE_HELP),
        Some("boundaries" | "comments") if wants_help => print_help(USAGE),
        None | Some("boundaries") => run_boundaries(&root),
        Some("comments") => run_comment_density(&root, find_ast_grep().as_deref()),
        Some("gate") => run_gate(&root, args.into_iter()),
        Some(other) => {
            eprintln!("error[forge-lints]: 未知子命令 `{other}`\n   = help: {USAGE}");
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
    let metadata = match load_metadata(root) {
        Ok(meta) => meta,
        Err(err) => {
            eprintln!("error[forge-lints]: {err}");
            return ExitCode::FAILURE;
        }
    };

    let mut diagnostics = forge_lints::check_workspace(&metadata);
    diagnostics.extend(forge_lints::check_githooks_executable(root));
    if diagnostics.is_empty() {
        println!(
            "PASS {} / {} / {} / {} / {} / {} / {}",
            forge_lints::BOUNDARIES,
            forge_lints::EXTERNAL_BOUNDARIES,
            forge_lints::NORMAL_FEATURES,
            forge_lints::PROD_NO_TEST_DEPS,
            forge_lints::WORKSPACE_LINTS,
            forge_lints::VERSION_LITERAL,
            forge_lints::GITHOOKS_EXEC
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
    Failed {
        command: String,
        fix_hint: String,
        log: Option<PathBuf>,
    },
    Skipped {
        reason: &'static str,
    },
}

fn step_failed(step: &GateStep) -> bool {
    matches!(step.outcome, StepOutcome::Failed { .. })
}

const SKIPPED_AFTER_FAILURE: &str = "前序失败即停，修复后整套复跑时再验";
const SKIPPED_NOT_RELEVANT: &str = "本次改动不涉及依赖与 feature，下次条件满足时再验";
const SKIPPED_NO_DOC_EXAMPLES: &str = "工作区无文档示例，出现示例时再验";

/// 工作区任一 `.rs` 的 `///` / `//!` 文档里有代码围栏才算有文档示例；读盘失败按有处理。
fn any_doc_examples(root: &Path) -> bool {
    let mut stack: Vec<PathBuf> = ["crates", "lints"]
        .iter()
        .map(|top| root.join(top))
        .collect();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                match std::fs::read_to_string(&path) {
                    Ok(source) if has_doc_fence(&source) => return true,
                    Ok(_) => {}
                    Err(_) => return true,
                }
            }
        }
    }
    false
}

fn has_doc_fence(source: &str) -> bool {
    source.lines().any(|line| {
        let line = line.trim_start();
        (line.starts_with("///") || line.starts_with("//!")) && line.contains("```")
    })
}

/// 改动是否触及 feature 面：任何 `Cargo.toml`，或改动的 `.rs` 里出现 `cfg(feature`。
fn feature_change_relevant(root: &Path, changed: &[PathBuf]) -> bool {
    let touches_feature_cfg = |path: &Path| -> bool {
        if path.extension().is_none_or(|ext| ext != "rs") {
            return false;
        }
        let Ok(source) = std::fs::read_to_string(root.join(path)) else {
            return true;
        };
        source.contains("cfg(feature") || source.contains("cfg!(feature")
    };
    changed.iter().any(|path| {
        path.file_name().is_some_and(|name| name == "Cargo.toml") || touches_feature_cfg(path)
    })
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
    args: Vec<String>,
    envs: &'a [(&'a str, &'a str)],
    requirement: ToolRequirement<'a>,
    display_cmd: String,
    fix_hint: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ScopeArg {
    Full,
    Changed(String),
    Packages(Vec<String>),
}

impl ScopeArg {
    fn parse(args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut scope = Self::Full;
        let mut packages = Vec::new();
        let mut expect_package = false;
        for arg in args {
            match (expect_package, arg.as_str()) {
                (true, name) => {
                    packages.push(name.to_owned());
                    expect_package = false;
                }
                (false, "-p" | "--package") => expect_package = true,
                (false, "--changed") => scope = Self::Changed("HEAD".to_owned()),
                (false, _) if let Some(rev) = arg.strip_prefix("--changed=") => {
                    scope = Self::Changed(rev.to_owned());
                }
                (false, other) => return Err(format!("未知参数 `{other}`")),
            }
        }
        if expect_package {
            return Err("`-p` 后缺少 crate 名".to_owned());
        }
        if !packages.is_empty() {
            if matches!(scope, Self::Changed(_)) {
                return Err("`--changed` 与 `-p` 不能同时使用".to_owned());
            }
            scope = Self::Packages(packages);
        }
        Ok(scope)
    }
}

fn resolve_gate_scope(root: &Path, arg: ScopeArg) -> Result<GateScope, String> {
    let metadata = load_metadata(root)?;
    match arg {
        ScopeArg::Full => Ok(GateScope::Workspace),
        ScopeArg::Changed(rev) => {
            let paths = changed_paths(root, &rev)?;
            let refs: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
            Ok(resolve_scope(&metadata, &refs))
        }
        ScopeArg::Packages(names) => {
            let members: Vec<&str> = metadata
                .packages
                .iter()
                .filter(|pkg| metadata.workspace_members.contains(&pkg.id))
                .map(|pkg| pkg.name.as_str())
                .collect();
            for name in &names {
                if !members.contains(&name.as_str()) {
                    return Err(format!("`{name}` 不是 workspace 成员"));
                }
            }
            Ok(GateScope::Packages(names))
        }
    }
}

fn changed_paths(root: &Path, rev: &str) -> Result<Vec<PathBuf>, String> {
    let queries = [
        ["diff", "--name-only", "-z", rev],
        ["ls-files", "--others", "--exclude-standard", "-z"],
    ];
    let mut paths = Vec::new();
    for args in queries {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .map_err(|err| format!("无法执行 `git {}`：{err}", args.join(" ")))?;
        if !output.status.success() {
            return Err(format!(
                "`git {}` 失败：{}",
                args.join(" "),
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        paths.extend(
            String::from_utf8_lossy(&output.stdout)
                .split('\0')
                .filter(|path| !path.is_empty())
                .map(PathBuf::from),
        );
    }
    Ok(paths)
}

#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "统一质量门入口需要逐项打印步骤标题与最终汇总"
)]
fn run_gate(root: &Path, args: impl Iterator<Item = String>) -> ExitCode {
    let scope_arg = match ScopeArg::parse(args) {
        Ok(arg) => arg,
        Err(err) => {
            eprintln!("error[gate-scope]: {err}");
            eprintln!(
                "   = help: 用法：`cargo gate [--changed[=<rev>] | -p <crate>...]`，详见 `cargo gate -h`"
            );
            return ExitCode::FAILURE;
        }
    };
    let scope = match resolve_gate_scope(root, scope_arg.clone()) {
        Ok(scope) => scope,
        Err(err) => {
            eprintln!("error[gate-scope]: {err}");
            eprintln!(
                "   = help: 用法：`cargo gate [--changed[=<rev>] | -p <crate>...]`，详见 `cargo gate -h`"
            );
            return ExitCode::FAILURE;
        }
    };
    let hack_off = match &scope_arg {
        ScopeArg::Changed(rev) => {
            !changed_paths(root, rev).is_ok_and(|paths| feature_change_relevant(root, &paths))
        }
        _ => false,
    };
    let cargo = cargo_bin();
    let sg = find_ast_grep();
    let stamp = utc_stamp();
    prune_gate_logs(&root.join(".forge").join("tmp").join("gate"));
    println!("==> 质量门编译与测试范围：{}", scope.describe());

    let mut steps = run_lint_steps(root, sg.as_deref(), &stamp);
    steps.push(run_fmt_step(root, &cargo));
    let light = light_step_specs();
    steps.extend(run_light_steps(root, &light, &stamp));
    let heavy = heavy_step_specs(&cargo, &scope);
    if steps.iter().any(step_failed) {
        steps.extend(skipped_steps(&heavy, SKIPPED_AFTER_FAILURE));
    } else {
        steps.extend(run_cargo_steps(
            root,
            &heavy,
            &stamp,
            hack_off,
            !any_doc_examples(root),
        ));
    }

    clean_test_pdbs(root);
    sweep_stale_artifacts(root);

    if print_summary(&steps) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// 打印逐项结果与失败汇总，返回是否全部通过。
#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "质量门汇总是给人与 agent 读的回执，逐项与末行标记都必须可见"
)]
fn print_summary(steps: &[GateStep]) -> bool {
    println!("\n================ 质量门汇总 ================");
    let mut failed = Vec::new();
    for step in steps {
        match &step.outcome {
            StepOutcome::Passed => println!("  PASS  {}", step.name),
            StepOutcome::Skipped { .. } => println!("  SKIP  {}", step.name),
            StepOutcome::Failed {
                command,
                fix_hint,
                log,
            } => {
                failed.push((step.name, command.clone()));
                eprintln!("  FAIL  {}", step.name);
                eprintln!("        复现：{command}");
                if let Some(log) = log {
                    eprintln!("        日志：{}（完整输出）", log.display());
                }
                eprintln!("        修复：{fix_hint}");
            }
        }
    }

    let passed = failed.is_empty();
    let mut skipped: Vec<(&'static str, &str)> = steps
        .iter()
        .filter_map(|step| match &step.outcome {
            StepOutcome::Skipped { reason } => Some((*reason, step.name)),
            _ => None,
        })
        .collect();
    skipped.sort_by_key(|(reason, _)| *reason);
    if passed {
        println!("ALL GATES PASSED ({}/{})", steps.len(), steps.len());
    } else {
        println!("GATE FAILED: {}/{} 项未通过", failed.len(), steps.len());
        let (cheap, expensive): (Vec<_>, Vec<_>) =
            failed.iter().partition(|(name, _)| is_cheap_step(name));
        println!("只复跑（廉价项在前，修一项跑一项）：");
        for (_, command) in cheap.iter().chain(expensive.iter()) {
            println!("    {command}");
        }
        println!("修完各失败项后用同样的参数复跑 `cargo gate` 确认全绿");
    }
    for (reason, group) in skipped
        .chunk_by(|a, b| a.0 == b.0)
        .map(|group| (group[0].0, group))
    {
        println!("未执行（{reason}）：");
        for (_, name) in group {
            println!("    {name}");
        }
    }
    println!("GATE RESULT: {}", if passed { "PASSED" } else { "FAILED" });
    passed
}

/// 轻量项 = 秒级、不编译改动闭包的步骤。
fn is_cheap_step(name: &str) -> bool {
    name.contains("forge-lints")
        || name.contains("ast-grep")
        || name.contains("comment-density")
        || name.contains("cargo fmt")
        || name.contains("cargo deny")
        || name.contains("cargo machete")
}

fn utc_stamp() -> String {
    Utc::now().format("%Y%m%dT%H%M%SZ").to_string()
}

fn collect_test_pdb_files(target_root: &Path) -> Vec<PathBuf> {
    let mut pdbs = Vec::new();
    let Ok(profiles) = std::fs::read_dir(target_root) else {
        return pdbs;
    };
    for profile in profiles.flatten() {
        let Ok(builds) = std::fs::read_dir(profile.path().join("build")) else {
            continue;
        };
        for package in builds.flatten() {
            let Ok(hashes) = std::fs::read_dir(package.path()) else {
                continue;
            };
            for hash in hashes.flatten() {
                let Ok(outputs) = std::fs::read_dir(hash.path().join("out")) else {
                    continue;
                };
                pdbs.extend(outputs.flatten().map(|entry| entry.path()).filter(
                    |path| matches!(path.extension(), Some(ext) if ext.eq_ignore_ascii_case("pdb")),
                ));
            }
        }
    }
    pdbs
}

#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "报告测试 PDB 回收结果与不可删除文件的告警"
)]
fn clean_test_pdbs(root: &Path) {
    let target_root =
        env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let mut removed = 0_u64;
    let mut freed_bytes = 0_u64;
    let mut warnings = Vec::new();

    for path in collect_test_pdb_files(&target_root) {
        let len = std::fs::metadata(&path).map_or_default(|meta| meta.len());
        match std::fs::remove_file(&path) {
            Ok(()) => {
                removed += 1;
                freed_bytes += len;
            }
            Err(err) => warnings.push(format!("{}: {err}", path.display())),
        }
    }
    if warnings.is_empty() && removed == 0 && !target_root.join("build").exists() {
        eprintln!(
            "warn[pdb-clean]: 读 {} 失败，跳过测试 PDB 回收",
            target_root.display()
        );
        return;
    }

    for warning in &warnings {
        eprintln!("warn[pdb-clean]: 未能删除 {warning}");
    }
    println!(
        "==> 测试 PDB 回收：删除 {removed} 个文件，释放 {} MB（{} 条告警）",
        freed_bytes / (1024 * 1024),
        warnings.len()
    );
}

const TARGET_SWEEP_KEEP_DAYS: &str = "7";

#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "报告构建产物按期回收结果与缺失工具的告警"
)]
fn sweep_stale_artifacts(root: &Path) {
    let cargo = cargo_bin();
    let installed = Command::new(&cargo)
        .args(["sweep", "--version"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !installed {
        eprintln!(
            "warn[target-sweep]: 未找到 cargo-sweep，跳过构建产物回收（安装：cargo install --locked cargo-sweep）"
        );
        return;
    }

    match Command::new(&cargo)
        .args(["sweep", "--time", TARGET_SWEEP_KEEP_DAYS])
        .current_dir(root)
        .output()
    {
        Ok(output) if output.status.success() => {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Some(line) = text.lines().rev().find(|line| !line.trim().is_empty()) {
                println!("==> 构建产物回收：{line}");
            }
        }
        Ok(output) => eprintln!(
            "warn[target-sweep]: cargo sweep 退出失败：{}",
            String::from_utf8_lossy(&output.stderr).trim()
        ),
        Err(err) => eprintln!("warn[target-sweep]: 启动 cargo sweep 失败：{err}"),
    }
}

const GATE_LOG_TTL: chrono::Duration = chrono::Duration::minutes(30);

fn prune_gate_logs(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let cutoff = Utc::now() - GATE_LOG_TTL;
    for entry in entries.flatten() {
        let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else {
            continue;
        };
        let modified: chrono::DateTime<Utc> = modified.into();
        if modified < cutoff {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn gate_log_path(root: &Path, stamp: &str, step: &str) -> PathBuf {
    let num = step.split('/').next().unwrap_or("0");
    let words: Vec<&str> = step
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| w.len() >= 3)
        .collect();
    let name = format!("{num}-{}", words.join("-"));
    let dir = root.join(".forge").join("tmp").join("gate");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("{stamp}-{name}.log"))
}

fn write_gate_log(path: &Path, stdout: &[u8], stderr: &[u8]) {
    use std::io::Write as _;
    if let Ok(mut file) = std::fs::File::create(path) {
        let _ = file.write_all(stdout);
        let _ = file.write_all(b"\n--- stderr ---\n");
        let _ = file.write_all(stderr);
    }
}

#[expect(clippy::print_stdout, reason = "打印边界与注释密度检查步骤标题")]
fn run_lint_steps(root: &Path, sg: Option<&str>, stamp: &str) -> Vec<GateStep> {
    println!("==> 1/11 forge-lints（架构边界与 lint 继承）");
    let boundary_step = GateStep {
        name: "1/11 forge-lints（架构边界与 lint 继承）",
        outcome: if run_boundaries(root) == ExitCode::SUCCESS {
            StepOutcome::Passed
        } else {
            StepOutcome::Failed {
                command: "cargo lint".to_owned(),
                fix_hint:
                    "按上方 error[...] 中的 help 指引修正依赖边界、补全 `[lints] workspace = true` 或给 githooks 钩子加执行位"
                        .to_owned(),
                log: None,
            }
        },
    };

    let ast_test = run_ast_grep_step(
        root,
        sg,
        stamp,
        "2/11 ast-grep test（源码规则自测）",
        &["test", "--skip-snapshot-tests"],
        "ast-grep test --skip-snapshot-tests",
        "检查 lints/rules/*.yml 与 lints/rule-tests/*.yml 的用例是否匹配",
    );
    let ast_scan = run_ast_grep_step(
        root,
        sg,
        stamp,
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
                log: None,
            }
        },
    };

    vec![boundary_step, ast_test, ast_scan, comment_step]
}

/// 单测与文档测试分两次调用：同一次调用混选多个包时，doctest 的依赖产物变体会解析错位
///（`-p forge-agents -p forge-lints` 即复现 E0463），分开调用则各自正确。
fn test_step_specs<'a>(
    cargo: &'a Path,
    test_args: &[String],
    test_display: &str,
) -> Vec<StepSpec<'a>> {
    let test = |kind: &'static str, name: &'static str| StepSpec {
        name,
        program: cargo,
        args: [
            vec!["test".to_owned()],
            test_args.to_vec(),
            vec![kind.to_owned()],
        ]
        .concat(),
        envs: &[],
        requirement: ToolRequirement::None,
        display_cmd: format!("cargo test {test_display} {kind}"),
        fix_hint: "根据失败测试名称定位并修复回归",
    };
    vec![
        test("--tests", "11/11 cargo test（单测与集成测试）"),
        test("--doc", "11/11 cargo test（文档测试）"),
    ]
}
/// 重量 cargo 项：都要编译改动闭包。
fn heavy_step_specs<'a>(cargo: &'a Path, scope: &GateScope) -> Vec<StepSpec<'a>> {
    let selector = scope.selector();
    let selector_display = selector.join(" ");
    let scoped = |args: &[&str], display: &str| {
        (
            selector
                .iter()
                .cloned()
                .chain(args.iter().map(|arg| (*arg).to_owned()))
                .collect::<Vec<_>>(),
            format!("{selector_display} {display}"),
        )
    };
    let (clippy_args, clippy_display) = scoped(
        &["--all-targets", "--all-features", "--", "-D", "warnings"],
        "--all-targets --all-features -- -D warnings",
    );
    let (doc_args, doc_display) =
        scoped(&["--no-deps", "--all-features"], "--no-deps --all-features");
    let (hack_args, hack_display) = scoped(&["--feature-powerset"], "--feature-powerset");
    let (test_args, test_display) = scoped(&["--all-features"], "--all-features");

    let heavy = vec![
        StepSpec {
            name: "8/11 cargo clippy（静态检查）",
            program: cargo,
            args: [vec!["clippy".to_owned()], clippy_args].concat(),
            envs: &[],
            requirement: ToolRequirement::None,
            display_cmd: format!("cargo clippy {clippy_display}"),
            fix_hint: "按 clippy 报错位置修复；确需豁免请使用 `#[expect(..., reason = \"...\")]`",
        },
        StepSpec {
            name: "9/11 cargo doc（文档与断链检查）",
            program: cargo,
            args: [vec!["doc".to_owned()], doc_args].concat(),
            envs: &[("RUSTDOCFLAGS", "-D warnings")],
            requirement: ToolRequirement::None,
            display_cmd: format!("RUSTDOCFLAGS=\"-D warnings\" cargo doc {doc_display}"),
            fix_hint: "修复文档注释中的断链或裸 URL",
        },
        StepSpec {
            name: "10/11 cargo hack（feature 组合编译）",
            program: cargo,
            args: [vec!["hack".to_owned(), "check".to_owned()], hack_args].concat(),
            envs: &[],
            requirement: ToolRequirement::CargoSubcommand {
                subcommand: "hack",
                install_cmd: "cargo install --locked cargo-hack",
            },
            display_cmd: format!("cargo hack check {hack_display}"),
            fix_hint: "修复特定 feature 组合下的条件编译错误（如缺少 #[cfg(feature = \"...\")] 门控）",
        },
    ];
    let mut specs = heavy;
    specs.extend(test_step_specs(cargo, &test_args, &test_display));
    specs
}

/// 轻量 cargo 项：不编译改动闭包、秒级完成，与编译结果无关，全部执行互不阻断。
fn light_step_specs<'a>() -> Vec<StepSpec<'a>> {
    static CARGO: std::sync::LazyLock<PathBuf> =
        std::sync::LazyLock::new(|| PathBuf::from("cargo"));
    static MACHETE: std::sync::LazyLock<PathBuf> =
        std::sync::LazyLock::new(|| PathBuf::from("cargo-machete"));
    vec![
        StepSpec {
            name: "6/11 cargo deny（安全公告 / 许可证 / 依赖规范）",
            program: &CARGO,
            args: vec!["deny".to_owned(), "check".to_owned()],
            envs: &[],
            requirement: ToolRequirement::CargoSubcommand {
                subcommand: "deny",
                install_cmd: "cargo install --locked cargo-deny",
            },
            display_cmd: "cargo deny check".to_owned(),
            fix_hint: "按 cargo-deny 输出的依赖链修复许可证、安全公告或工作区依赖重复问题，或经评审更新 deny.toml",
        },
        StepSpec {
            name: "7/11 cargo machete（未使用依赖检查）",
            program: &MACHETE,
            args: vec![],
            envs: &[],
            requirement: ToolRequirement::Binary {
                bin: "cargo-machete",
                install_cmd: "cargo install --locked cargo-machete",
            },
            display_cmd: "cargo machete".to_owned(),
            fix_hint: "移除 Cargo.toml 中未使用的依赖；骨架预留依赖需在 [package.metadata.cargo-machete] 显式登记",
        },
    ]
}

/// 全部执行，互不阻断（轻量项之间没有依赖关系，一项红不该掩盖另一项）。
fn run_light_steps(root: &Path, specs: &[StepSpec<'_>], stamp: &str) -> Vec<GateStep> {
    specs
        .iter()
        .map(|spec| run_step(root, spec.program, spec, stamp))
        .collect()
}

fn skipped_steps(specs: &[StepSpec<'_>], reason: &'static str) -> Vec<GateStep> {
    specs
        .iter()
        .map(|spec| GateStep {
            name: spec.name,
            outcome: StepOutcome::Skipped { reason },
        })
        .collect()
}

/// 重量项按序执行，首个失败之后的步骤不执行（记 Skipped）：前序已红时后序编译与测试只是浪费。
/// `hack_off`：改动没碰 feature 面，组合检查没有信息量；`doctest_off`：工作区没有文档示例，文档测试只会编译出 0 个用例。
fn run_cargo_steps(
    root: &Path,
    specs: &[StepSpec<'_>],
    stamp: &str,
    hack_off: bool,
    doctest_off: bool,
) -> Vec<GateStep> {
    let mut steps = Vec::new();
    let mut failed_ix = None;
    for (ix, spec) in specs.iter().enumerate() {
        let skip_reason = if hack_off && spec.name.contains("cargo hack") {
            Some(SKIPPED_NOT_RELEVANT)
        } else if doctest_off && spec.name.contains("文档测试") {
            Some(SKIPPED_NO_DOC_EXAMPLES)
        } else {
            None
        };
        if let Some(reason) = skip_reason {
            steps.extend(skipped_steps(std::slice::from_ref(spec), reason));
            continue;
        }
        let step = run_step(root, spec.program, spec, stamp);
        if step_failed(&step) {
            failed_ix = Some(ix);
        }
        steps.push(step);
        if failed_ix.is_some() {
            break;
        }
    }
    if let Some(ix) = failed_ix {
        steps.extend(skipped_steps(&specs[ix + 1..], SKIPPED_AFTER_FAILURE));
    }
    steps
}

#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "打印当前执行的门禁步骤与缺失工具错误"
)]
fn run_ast_grep_step(
    root: &Path,
    bin: Option<&str>,
    stamp: &str,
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
                log: None,
            },
        };
    };

    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(root);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            eprintln!("error[gate-exec]: 启动 `{program}` 失败：{err}");
            return GateStep {
                name,
                outcome: StepOutcome::Failed {
                    command: display_cmd.to_owned(),
                    fix_hint: "确认 `ast-grep` 已正确安装并在 PATH 中".to_owned(),
                    log: None,
                },
            };
        }
    };
    let out_reader = spawn_tee(child.stdout.take(), false);
    let err_reader = spawn_tee(child.stderr.take(), true);
    let status = child.wait();
    let out_buf = out_reader.join().unwrap_or_default();
    let err_buf = err_reader.join().unwrap_or_default();

    match status {
        Ok(exit) if exit.success() => GateStep {
            name,
            outcome: StepOutcome::Passed,
        },
        _ => {
            let log = gate_log_path(root, stamp, name);
            write_gate_log(&log, &out_buf, &err_buf);
            GateStep {
                name,
                outcome: StepOutcome::Failed {
                    command: display_cmd.to_owned(),
                    fix_hint: fix_hint.to_owned(),
                    log: Some(log),
                },
            }
        }
    }
}

/// 先自动格式化再核对：格式问题不该到检查时才暴露，门禁自己修掉并告知改了哪些文件。
#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "打印格式化步骤标题与被自动改动的文件清单"
)]
fn run_fmt_step(root: &Path, cargo: &Path) -> GateStep {
    const NAME: &str = "5/11 cargo fmt（代码格式，先自动格式化再核对）";
    println!("\n==> {NAME}");
    let probe = Command::new(cargo)
        .args(["fmt", "--all", "--", "--check"])
        .current_dir(root)
        .output();
    let Ok(probe) = probe else {
        eprintln!("error[gate-exec]: 无法执行 `cargo fmt --all`");
        return fmt_failure("确认 cargo 可用后复跑");
    };
    let pending = unformatted_files(&String::from_utf8_lossy(&probe.stdout));
    if pending.is_empty() && probe.status.success() {
        println!("   格式无需改动");
        return GateStep {
            name: NAME,
            outcome: StepOutcome::Passed,
        };
    }
    if pending.is_empty() {
        eprintln!("{}", String::from_utf8_lossy(&probe.stderr));
        return fmt_failure("按上方 rustfmt 报错修复语法后复跑");
    }
    let apply = Command::new(cargo)
        .args(["fmt", "--all"])
        .current_dir(root)
        .output();
    let applied = match apply {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(String::from_utf8_lossy(&out.stderr).into_owned()),
        Err(err) => Err(err.to_string()),
    };
    if let Err(stderr) = applied {
        eprintln!("{stderr}");
        return fmt_failure("按上方 rustfmt 报错修复语法后复跑");
    }
    println!("   已自动格式化 {} 个文件，请一并提交：", pending.len());
    for file in &pending {
        println!("   - {file}");
    }
    GateStep {
        name: NAME,
        outcome: StepOutcome::Passed,
    }
}

fn fmt_failure(fix_hint: &str) -> GateStep {
    GateStep {
        name: "5/11 cargo fmt（代码格式，先自动格式化再核对）",
        outcome: StepOutcome::Failed {
            command: "cargo fmt --all".to_owned(),
            fix_hint: fix_hint.to_owned(),
            log: None,
        },
    }
}

fn unformatted_files(check_stdout: &str) -> Vec<String> {
    check_stdout
        .lines()
        .filter_map(|line| line.trim().strip_prefix("Diff in "))
        .map(|rest| {
            let body = rest.strip_suffix(':').unwrap_or(rest);
            let file = match body.rsplit_once(" at line ") {
                Some((file, _)) => file,
                None => match body.rsplit_once(':') {
                    Some((file, line)) if line.bytes().all(|b| b.is_ascii_digit()) => file,
                    _ => body,
                },
            };
            file.trim_start_matches(r"\\?\").to_owned()
        })
        .collect()
}
#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "打印当前执行的门禁步骤与缺失工具错误"
)]
fn run_step(root: &Path, cargo: &Path, spec: &StepSpec<'_>, stamp: &str) -> GateStep {
    println!("\n==> {}", spec.name);
    if let Some((missing_name, install_cmd)) = missing_tool(cargo, &spec.requirement) {
        eprintln!("error[missing-tool]: 未安装 `{missing_name}`");
        eprintln!("   = help: 请先执行 `{install_cmd}` 后复跑 `cargo gate`");
        return GateStep {
            name: spec.name,
            outcome: StepOutcome::Failed {
                command: spec.display_cmd.clone(),
                fix_hint: format!("先安装工具：`{install_cmd}`"),
                log: None,
            },
        };
    }

    let mut cmd = Command::new(spec.program);
    cmd.args(&spec.args).current_dir(root);
    for &(key, value) in spec.envs {
        cmd.env(key, value);
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            eprintln!(
                "error[gate-exec]: 启动 `{}` 失败：{err}",
                spec.program.display()
            );
            return GateStep {
                name: spec.name,
                outcome: StepOutcome::Failed {
                    command: spec.display_cmd.clone(),
                    fix_hint: spec.fix_hint.to_owned(),
                    log: None,
                },
            };
        }
    };

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_reader = spawn_tee(stdout, false);
    let err_reader = spawn_tee(stderr, true);

    let status = child.wait();
    let out_buf = out_reader.join().unwrap_or_default();
    let err_buf = err_reader.join().unwrap_or_default();

    match status {
        Ok(exit) if exit.success() => GateStep {
            name: spec.name,
            outcome: StepOutcome::Passed,
        },
        _ => {
            let log = gate_log_path(root, stamp, spec.name);
            write_gate_log(&log, &out_buf, &err_buf);
            GateStep {
                name: spec.name,
                outcome: StepOutcome::Failed {
                    command: spec.display_cmd.clone(),
                    fix_hint: spec.fix_hint.to_owned(),
                    log: Some(log),
                },
            }
        }
    }
}

#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    clippy::disallowed_methods,
    reason = "tee 子进程输出到终端同时留副本供失败日志"
)]
fn spawn_tee(pipe: Option<impl Read + Send + 'static>, to_stderr: bool) -> JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let Some(mut reader) = pipe else {
            return buf;
        };
        let mut chunk = [0u8; 8192];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&chunk[..n]);
                    if to_stderr {
                        eprint!("{text}");
                    } else {
                        print!("{text}");
                    }
                    let _ = std::io::stdout().flush();
                    let _ = std::io::stderr().flush();
                }
            }
        }
        buf
    })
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
