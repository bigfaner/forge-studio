# 公网导入走查场景默认忽略、仅按需点名执行

- 状态：已采纳（2026-12-26）
- 关联：bug-paydown-6/4.5、缺陷 943157c2、`crates/forge-ui/tests/visual/scenarios/import_public.rs`

## 背景

公网导入走查（`import-public-git-subdir`、`import-public-git-repo`、`import-public-archive-expert`）经 `ImportRequest::system` 生产路径对真实公网 Git 仓库与压缩包地址执行 clone 与下载，用于验证公网导入真机端到端链路。常规全量 UI 走查（`--run`）在无公网、网络抖动或 DNS 异常环境下会因连接超时或失败而出现非代码原因的红灯，同时公网 clone 耗时远高于本地夹具场景。

## 决策

`crates/forge-ui/tests/visual/scenarios/import_public.rs` 中的公网导入场景统一设置 `scenario.ignored = true`，不进入默认全量走查批；仅在需要真机验证公网导入链路时，通过 `FORGE_VISUAL_ONLY` 显式点名场景名并配合 `FORGE_VISUAL_SETTLE_SECS` 放宽收敛超时来执行。

## 理由

- **隔离外部网络不确定性**：默认全量走查用于守住本地 UI 回归门禁，不能因公网可达性、外部仓库限流或 DNS 状态波动而阻塞日常提交与门禁验收。
- **保留真实生产路径取证能力**：不将公网场景删掉或替换为本地 mock，而是保留 `ImportRequest::system` 真实公网请求与隔离 `.gitconfig` 的 `curloptResolve` 定向配置，确保改动导入装配或网络层时仍可按需真机取证。
- **控制默认走查耗时**：公网 clone 与压缩包下载耗时在数秒到数十秒量级，默认跳过可保持常规走查反馈周期稳定。

## 影响

- 常规全量走查（不设 `FORGE_VISUAL_ONLY`）会跳过上述 3 个公网导入场景，不视作已覆盖公网导入真机回归。
- 修改 `ImportRequest::system`、Git clone 装配、压缩包下载或公网导入对话框逻辑时，须显式以 `FORGE_VISUAL_ONLY` 点名并按需设置 `FORGE_VISUAL_SETTLE_SECS` 执行真机取证。
- 场景文件顶部仅保留运行方式事实说明，不再维护过时编号或架构背景长注释。
