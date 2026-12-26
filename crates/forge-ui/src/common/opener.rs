//! 生产「打开所属文件夹」装配：平台命令选择与执行缝分离，UI 回调只发请求，
//! 执行经注入的 `CommandRunner` 在后台完成，结果经 toast 回流。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_infra::ports::{CommandRunner, RunError, RunOutput};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, AppContext as _, Global, Window};

use crate::common::dialogs::{FileOpener, FolderOpener};

/// 组合根生产 opener 句柄（gpui Global，壳构造时登记一次）；走查侧仍按
/// dialogs.rs 构造参数注入替身，两条缝互不干扰。
pub struct FolderOpenerHandle(pub FolderOpener);

impl Global for FolderOpenerHandle {}

impl std::fmt::Debug for FolderOpenerHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FolderOpenerHandle").finish_non_exhaustive()
    }
}

pub struct FileOpenerHandle(pub FileOpener);

impl Global for FileOpenerHandle {}

impl std::fmt::Debug for FileOpenerHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileOpenerHandle").finish_non_exhaustive()
    }
}

/// 参数表维度：非当前平台的分支只经参数表覆盖，不做进程内执行。
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "非当前平台变体仅经参数表单测覆盖")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FolderPlatform {
    Windows,
    MacOs,
    Linux,
}

/// 「目录 → 命令」参数表行：目录以 `PathBuf` 原样作唯一参数，不改写分隔符。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FolderCommand {
    pub(crate) program: &'static str,
    pub(crate) dir: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FolderOpenPlan {
    Run(FolderCommand),
    DirNotGenerated,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FileOpenPlan {
    Run(FolderCommand),
    FileNotGenerated,
}

#[cfg(windows)]
const CURRENT_PLATFORM: FolderPlatform = FolderPlatform::Windows;
#[cfg(target_os = "macos")]
const CURRENT_PLATFORM: FolderPlatform = FolderPlatform::MacOs;
#[cfg(all(unix, not(target_os = "macos")))]
const CURRENT_PLATFORM: FolderPlatform = FolderPlatform::Linux;

fn folder_command(platform: FolderPlatform, dir: &Path) -> FolderCommand {
    let program = match platform {
        FolderPlatform::Windows => "explorer",
        FolderPlatform::MacOs => "open",
        FolderPlatform::Linux => "xdg-open",
    };
    FolderCommand {
        program,
        dir: dir.to_path_buf(),
    }
}

/// 当前平台 + 目录在场的解析入口（UI 无关，可单测）。
fn folder_open_plan(dir: &Path) -> FolderOpenPlan {
    if dir.is_dir() {
        FolderOpenPlan::Run(folder_command(CURRENT_PLATFORM, dir))
    } else {
        FolderOpenPlan::DirNotGenerated
    }
}

fn file_open_plan(file: &Path) -> FileOpenPlan {
    if file.is_file() {
        FileOpenPlan::Run(folder_command(CURRENT_PLATFORM, file))
    } else {
        FileOpenPlan::FileNotGenerated
    }
}

/// 命令 → argv：目录经 `OsStr` 原样转换，非 UTF-8 路径返回 None 由调用方出诊断。
fn command_argv(command: &FolderCommand) -> Option<Vec<String>> {
    Some(vec![command.dir.as_os_str().to_str()?.to_owned()])
}

/// 执行缝：经注入的 `CommandRunner` 跑平台命令（参数数组传递，cwd 固定 None）。
fn execute_folder_command(
    runner: &dyn CommandRunner,
    command: &FolderCommand,
    argv: &[String],
) -> Result<RunOutput, RunError> {
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    runner.run(command.program, &refs, None)
}

/// 生产 opener：目录不在场零执行并回流「目录尚未生成」；在场则把命令发到
/// 后台执行（阻塞缝不占 UI 线程），结果经 toast 回流。
#[must_use]
pub fn system_folder_opener(runner: Arc<dyn CommandRunner>) -> FolderOpener {
    Arc::new(move |dir: &Path, window: &mut Window, cx: &mut App| {
        let command = match folder_open_plan(dir) {
            FolderOpenPlan::DirNotGenerated => {
                window.push_notification(
                    Notification::error(format!("目录尚未生成：{}", dir.display())),
                    cx,
                );
                return;
            }
            FolderOpenPlan::Run(command) => command,
        };
        let Some(argv) = command_argv(&command) else {
            window.push_notification(
                Notification::error(format!("目录路径无法转为命令参数：{}", dir.display())),
                cx,
            );
            return;
        };
        let runner = Arc::clone(&runner);
        let dir_display = command.dir.display().to_string();
        let task =
            cx.background_spawn(
                async move { execute_folder_command(runner.as_ref(), &command, &argv) },
            );
        window
            .spawn(
                cx,
                async move |window_cx: &mut gpui_kit::AsyncWindowContext| {
                    let outcome = task.await;
                    let _ = window_cx.update(|window, cx| {
                        window.push_notification(folder_open_toast(&dir_display, outcome), cx);
                    });
                },
            )
            .detach();
    })
}

fn folder_open_toast(dir_display: &str, outcome: Result<RunOutput, RunError>) -> Notification {
    match outcome {
        Ok(_) => Notification::success(format!("已请求系统打开目录：{dir_display}")),
        Err(error) => Notification::error(format!("打开目录失败：{}", error.message)),
    }
}

#[must_use]
pub fn system_file_opener(runner: Arc<dyn CommandRunner>) -> FileOpener {
    Arc::new(move |file: &Path, window: &mut Window, cx: &mut App| {
        let command = match file_open_plan(file) {
            FileOpenPlan::FileNotGenerated => {
                window.push_notification(
                    Notification::error(format!("文件尚未生成：{}", file.display())),
                    cx,
                );
                return;
            }
            FileOpenPlan::Run(command) => command,
        };
        let Some(argv) = command_argv(&command) else {
            window.push_notification(
                Notification::error(format!("文件路径无法转为命令参数：{}", file.display())),
                cx,
            );
            return;
        };
        let runner = Arc::clone(&runner);
        let file_display = command.dir.display().to_string();
        let task =
            cx.background_spawn(
                async move { execute_folder_command(runner.as_ref(), &command, &argv) },
            );
        window
            .spawn(
                cx,
                async move |window_cx: &mut gpui_kit::AsyncWindowContext| {
                    let outcome = task.await;
                    let _ = window_cx.update(|window, cx| {
                        window.push_notification(file_open_toast(&file_display, outcome), cx);
                    });
                },
            )
            .detach();
    })
}

fn file_open_toast(file_display: &str, outcome: Result<RunOutput, RunError>) -> Notification {
    match outcome {
        Ok(_) => Notification::success(format!("已请求系统打开文件：{file_display}")),
        Err(error) => Notification::error(format!("打开文件失败：{}", error.message)),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[derive(Clone, Debug)]
    struct RunRecord {
        program: String,
        args: Vec<String>,
        cwd: Option<PathBuf>,
    }

    struct RecordingRunner {
        calls: Mutex<Vec<RunRecord>>,
    }

    impl RecordingRunner {
        fn new() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
            }
        }

        fn recorded(&self) -> Vec<RunRecord> {
            self.calls.lock().expect("记录锁可用").clone()
        }
    }

    impl CommandRunner for RecordingRunner {
        fn run(
            &self,
            program: &str,
            args: &[&str],
            cwd: Option<&Path>,
        ) -> Result<RunOutput, RunError> {
            self.calls.lock().expect("记录锁可用").push(RunRecord {
                program: program.to_owned(),
                args: args.iter().map(|arg| (*arg).to_owned()).collect(),
                cwd: cwd.map(Path::to_path_buf),
            });
            Ok(RunOutput {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
            })
        }
    }

    fn sample_dir() -> PathBuf {
        let dir = std::env::temp_dir().join("forge-ui-opener-sample");
        std::fs::create_dir_all(&dir).expect("样本目录可创建");
        dir
    }

    fn argv_of(command: &FolderCommand) -> Vec<String> {
        command_argv(command).expect("样本目录路径可转 argv")
    }

    #[test]
    fn parameter_table_maps_each_platform_to_its_command() {
        let dir = sample_dir();
        let expected = dir.to_str().expect("样本路径为 UTF-8").to_owned();
        let cases = [
            (FolderPlatform::Windows, "explorer"),
            (FolderPlatform::MacOs, "open"),
            (FolderPlatform::Linux, "xdg-open"),
        ];
        for (platform, program) in cases {
            let command = folder_command(platform, &dir);
            assert_eq!(command.program, program);
            assert_eq!(command.dir, dir, "目录以 PathBuf 原样进参数表");
            assert_eq!(
                argv_of(&command),
                vec![expected.clone()],
                "参数数组只有目录一项，非拼接串"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_plan_reaches_runner_with_explorer_argv() {
        assert_current_platform_runs("explorer");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_plan_reaches_runner_with_open_argv() {
        assert_current_platform_runs("open");
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn linux_plan_reaches_runner_with_xdg_open_argv() {
        assert_current_platform_runs("xdg-open");
    }

    #[cfg(any(windows, target_os = "macos", all(unix, not(target_os = "macos"))))]
    fn assert_current_platform_runs(program: &'static str) {
        let dir = sample_dir();
        let runner = RecordingRunner::new();
        match folder_open_plan(&dir) {
            FolderOpenPlan::Run(command) => {
                assert_eq!(command.program, program);
                let argv = argv_of(&command);
                execute_folder_command(&runner, &command, &argv).expect("替身执行应成功");
                let calls = runner.recorded();
                assert_eq!(calls.len(), 1, "恰一次替身调用");
                assert_eq!(calls[0].program, program);
                assert_eq!(
                    calls[0].args,
                    vec![dir.to_str().expect("样本路径为 UTF-8").to_owned()]
                );
                assert_eq!(calls[0].cwd, None, "cwd 固定 None");
            }
            FolderOpenPlan::DirNotGenerated => {
                panic!("在场目录应解析为 Run，实际 DirNotGenerated");
            }
        }
    }

    #[test]
    fn nonexistent_dir_signals_without_runner_call() {
        let missing = std::env::temp_dir().join("forge-ui-opener-missing-dir");
        assert_eq!(folder_open_plan(&missing), FolderOpenPlan::DirNotGenerated);
        let runner = RecordingRunner::new();
        match folder_open_plan(&missing) {
            FolderOpenPlan::DirNotGenerated => {
                assert!(runner.recorded().is_empty(), "目录不在场替身零调用");
            }
            FolderOpenPlan::Run(command) => {
                panic!("不在场目录应解析为 DirNotGenerated，实际 Run({command:?})");
            }
        }
    }

    #[test]
    fn existing_file_plan_reaches_runner_with_platform_command() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("walkthrough.mp4");
        std::fs::write(&file, b"mp4").expect("write sample file");
        let runner = RecordingRunner::new();
        match file_open_plan(&file) {
            FileOpenPlan::Run(command) => {
                let argv = argv_of(&command);
                execute_folder_command(&runner, &command, &argv).expect("替身执行应成功");
                let calls = runner.recorded();
                assert_eq!(calls.len(), 1);
                assert_eq!(
                    calls[0].args,
                    vec![file.to_str().expect("样本路径为 UTF-8").to_owned()]
                );
                assert_eq!(calls[0].cwd, None);
            }
            FileOpenPlan::FileNotGenerated => panic!("在场文件应解析为 Run"),
        }
    }

    #[test]
    fn nonexistent_file_signals_without_runner_call() {
        let missing = std::env::temp_dir().join("forge-ui-opener-missing-file.mp4");
        assert_eq!(file_open_plan(&missing), FileOpenPlan::FileNotGenerated);
        let runner = RecordingRunner::new();
        assert!(runner.recorded().is_empty());
    }
}
