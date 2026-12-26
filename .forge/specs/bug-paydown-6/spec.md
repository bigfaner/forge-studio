# 缺陷清偿批次 6：台账未承接项与深度评审零散缺陷

## 用户旅程

```mermaid
flowchart LR
  U(("开发者")) --> L["台账里每条 open 缺陷都有 spec 承接"]
  U --> C["能力页<br/>删除对话框 · toast 落位 · 编辑不吞错"]
  U --> P["项目页<br/>侧栏徽标 · 泳道 · DAG · 弹窗不谎报"]
  U --> K["内核与工程<br/>导入 · vendor 残件 · lint 口径"]
```

**根本需求界定**：bug-paydown-5 只收公共弹窗、集成页、弹窗装配、走查证据与共享层依赖五面；2026-12-26 对账发现另有 34 条 open 缺陷不在任何 spec 的 AC 里（逐条回源码核实仍存在），加上同日深度评审里不属于任何既有 spec 的零散缺陷，按面归并一次清偿。

**意图**：`fix`。来源全部是台账 open 缺陷，根因、复现与期望以台账为准，本文不复述。

**边界**：

- 已在 `bug-paydown-5`、`capability-scope-consolidation`、`capability-page-shared-shell`、`forge-ui-layering-read-paths` 承接的不重复列。
- 走查负载时序三条（a0b8a8eb、d8f61702、3abdbb83）的 harness 侧共同成因由 `bug-paydown-5` Goal 4 修（收敛等待自适应）；本批只做场景侧复核，harness 修完后仍红的才改场景。
- `bc3cc487`（专家 tools 白名单逗号并接）现象面在 DSH 派发运行时，本仓库无实现面：先实跑派发复现，不能复现则按台账流程结案。

## 方案

- **能力页删除与反馈**：删除对话框补取消回调与扫描失败分组；toast 统一落位（右下、按高度堆叠），不再遮详情头；启用/禁用文案进词表；编辑既有专家读取失败弹错且不进空草稿。
- **校验同源**：能力名与相对路径校验改调内核 `check_component` / `validate_rel_path`，非法即时给出具体原因；Hook 两级合并改按（事件，匹配器）对齐。
- **弹窗诚实**：Diff 解析失败显示失败态；提交详情弹窗不在每帧克隆整对象；commit 哈希 pill 统一用带完整哈希提示的那一种；提交详情装配四处收敛为一份。
- **图与泳道**：DAG 每层节点在画布内水平居中，指向同一节点的连线共用一个箭头；泳道列宽随内容自适应并设上限。
- **工程**：导入 staging 移出正本目录；`ImportRequest` 公开签名去 forge-infra 字面路径并走 crate 根 re-export；forge-project 去 gpui-kit dev 依赖；vendor registry 残件清除；概览不再重复读项目树；lint 补 rsplit 形态并与 gate 的 test 口径对齐；FORGE-PATCHES 补登记。

## 改动范围

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-ui/src/skills_page.rs`、`experts_page.rs` | 改 | 删除对话框取消回调、扫描失败分组、失败原因行、编辑读取失败、启用文案、导入后列表锚定 |
| `crates/forge-ui/src/common/widgets/detail.rs`、`tag.rs`、`common/dialogs.rs`、`theme.rs` | 改 | toast 落位、pill 语义统一、Diff 失败态、弹窗克隆、注释 |
| `crates/forge-ui/src/shell.rs`、`common/wire.rs`、`pages/project/spec_detail/views/{dag,swimlane}.rs` | 改 | 侧栏徽标、树线、DAG 居中与箭头汇合、泳道列宽 |
| `crates/forge-ui/src/pages/project/{overview,ledger}.rs`、`spec_detail/{bugs,evidence}.rs` | 改 | 提交详情装配收敛、概览裸标识、重复读项目树 |
| `crates/forge-ui/src/hooks_page.rs`、`catalog.rs` | 改 | Hook 合并键；名称与路径校验改调内核 |
| `crates/forge-agents/src/`（capabilities、import） | 改 | staging 目录位置、`ImportRequest` 签名、根 re-export |
| `crates/forge-project/Cargo.toml`、`vendor/gpui-component/`、`FORGE-PATCHES.md` | 改 | dev 依赖、registry 残件、补登记 |
| `lints/`、`lints/README.md` | 改 | 路径分隔符规则补 rsplit；README 的 test 口径对齐 gate；受保护文件，改动须用户批准 |
| `crates/forge-ui/tests/visual/scenarios/{import_hidden_windows,import_store}.rs` | 改 | Windows 专有场景标 ignored；注释里的判据编号清零 |
| `.forge/specs/studio-capability-import/design/architecture.md` | 改 | 补「导入请求由 catalog 装配、不经 `ImportRequest::system`」的偏差裁决 |

## tiers 交付档位

- `ui`：能力页反馈、弹窗、图与泳道、侧栏。
- `internal-api`：导入内核、校验同源、Hook 合并。
- `chore`：vendor、依赖、lint、文档登记、流程类。

## Goals 与 AC

### Goal 1 走查场景侧收尾

- 修复 a0b8a8eb：harness 收敛自适应落地后，全量批跑下项目级重挂与落盘收敛场景稳定绿。〔chore〕
- 修复 d8f61702：全量批跑下 experts 禁用 toast 断言稳定绿。〔chore〕
- 修复 3abdbb83：全量批跑下 xray-dialog-spec-ac 导航稳定绿。〔chore〕
- 修复 cda68bdb：import-hidden-windows 标为 Windows 专有 ignored，文件头写明取舍。〔chore〕
- 修复 ea0bf9ac：测试源文件里的判据编号引用式注释清零。〔chore〕
- 复现 bc3cc487：实跑派发；能复现则修白名单拆分并结 fixed，不能复现则按台账流程结案并写明原因。〔internal-api〕

### Goal 2 能力页删除与反馈

- 修复 617bc206：删除对话框对扫描失败的项目渲染失败组头与灰字。〔ui〕
- 修复 27f91cf4：删除对话框取消后清空待定选择。〔ui〕
- 修复 b30a97cf：删除级联失败行的原因完整可读，文案不重复。〔ui〕
- 修复 650b0d34：toast 不遮挡详情头，多条按高度堆叠不重叠。〔ui〕
- 修复 d3a0df9a：公网专家导入成功后新条目在列表中可见。〔ui〕
- 修复 2f448526：启用 / 禁用结果文案只在词表定义一次。〔chore〕
- 修复 6c4b2020：编辑自定义专家时正本读取失败弹错误提示且不进入空草稿。〔ui〕
- 新建能力名与新建文件名的校验与内核同规则（含 Windows 保留名、尾点、空段），非法时即时提示具体原因。〔internal-api〕
- Hook 两级入口按（事件，匹配器）对齐合并，不按下标。〔internal-api〕

### Goal 3 项目页弹窗与呈现

- 修复 bbf1e326：侧栏待裁决徽标两位数完整显示。〔ui〕
- 修复 b54d735a：概览「Bug 台账」行红 pill 有可读文字。〔ui〕
- 修复 e687a9b4：项目树子级不再出现无约定的灰色竖线。〔ui〕
- 修复 4fda0a0f：概览进行中与时间线行不显示裸 uuid 与 stream 内部标识。〔ui〕
- 修复 7c9c1665：Diff 解析失败显示失败态，不显示空视图。〔ui〕
- 修复 cd5d0838：文档弹窗状态注释与枚举变体一致。〔chore〕
- 修复 741c2d82：提交详情弹窗渲染路径不每帧克隆整对象。〔chore〕
- 修复 133b3e28：bug 卡与证据行的 commit 哈希 pill 同一种，悬停显示完整哈希。〔ui〕
- 修复 a931d733：提交详情弹窗的打开与装配只有一份实现。〔chore〕
- 修复 6f9055a1：任务 DAG 每层节点在画布内水平居中；指向同一节点的连线共用一个箭头。〔ui〕
- 修复 25840372：任务泳道列宽随内容自适应并设上限，卡内不留半张空白。〔ui〕

### Goal 4 内核、vendor 与 lint

- 修复 63246335：导入 staging 目录不在正本目录内，列表读不到幻影条目。〔internal-api〕
- 修复 2fa3bb8b：`ImportRequest` 公开签名不出现 forge-infra 路径。〔internal-api〕
- 修复 348680c4：catalog.rs 取导入类型走 crate 根 re-export。〔chore〕
- 修复 943157c2：导入设计文档写明请求由 catalog 装配的现状，并补偏差裁决。〔docs〕
- 修复 c9a2eb6e：forge-project 的 dev 依赖不引 gpui-kit。〔chore〕
- 修复 5b06c922：vendor 目录无 registry 解包残件。〔chore〕
- 修复 4f0cffd1：概览挂载不再重复读项目树。〔internal-api〕
- 修复 dcda1b17：壳层不直接依赖页面内部模块 `tree_source`。〔chore〕
- 修复 320a1da6：FORGE-PATCHES 补登记 dispatch_anchor.rs 与接线。〔docs〕
- 修复 0ae5bb5e：路径分隔符 lint 覆盖 rsplit 形态。〔chore〕
- 修复 7f1ddb67：lints README 的 ast-grep test 口径与 gate 一致。〔docs〕
- 修复 ae4407f7：超清单改动回填任务 scope，流程约定落文档。〔docs〕

## 设计引用

流程与交互口径见 `docs/design/flow-and-interaction.md`（旅程 A ①④、旅程 B 的 DAG 与泳道；横切约定的零散点位）；页面布局以 `.forge/specs/forge-studio/design/ui-design.md` 为正本。
