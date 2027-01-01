# design：Studio 导入技能与专家（URL / 本地来源）

```yaml
spec: studio-capability-import
tiers: ui / internal-api / function / chore
产物:
  architecture.md  — architect：forge-agents 导入模块结构与边界、注入缝、落盘语义、依赖选型、forge-ui 落点
  ui-usage.md      — ui-designer：导入对话框组件对位、状态清单、文案表、走查核对表
  wireframe.md     — ui-designer：四个关键状态线框
  test-strategy.md — test-master：49 条 AC 的层 / 文件 / 替身分配、真机取证清单、假绿断言、复合 AC 拆分
```

本文是索引与对齐表：实现者按 Goal 找到对应产物章节即可开工；各产物的设计结论以原文件为准，本文不复述。

## 1. 模块与数据流

```mermaid
flowchart LR
  D[common/widgets/import_dialog.rs<br/>共享对话框] --> S[skills_page.rs<br/>run_import]
  D --> E[experts_page.rs<br/>run_import]
  S & E -->|ImportRequest| I[forge-agents capabilities/import.rs<br/>单一管道]
  I -->|git| R[CommandRunner]
  I -->|HTTP / 本地字节| B[ByteSource]
  I -->|临时根| T[TempRoot]
  I -->|创建独占 rename| C[(capabilities/skills | experts)]
  I --> M[manifest.json sources]
```

来源：architecture.md §0–§1。

## 2. 逐 Goal 对齐

| Goal | AC 数 | 设计落点 |
|---|---|---|
| G1 导入能力 | 27 | architecture.md §1（公开面与管道）、§2（创建独占落盘）、§3（互斥锁与写入顺序）、§4（naming 与调用点）、§5（临时目录与 Windows 隔离）、§6（依赖）；测试见 test-strategy.md §1 G1 表 |
| G2 界面入口 | 14 | ui-usage.md §0（组件对位）、§1–§5（入口、结构、各段、预览、状态 S1–S7）、§6（文案）、§7（走查核对）；wireframe.md 四态线框；architecture.md §7（组件落点与处理函数签名）；测试见 test-strategy.md §1 G2 表 |
| G3 真机取证与质量门 | 8 | test-strategy.md §3（Windows 专有夹具）、§4（真机取证清单）、§1 G3 表 |

## 3. 设计期裁决

| 事项 | 裁决 | 落点 |
|---|---|---|
| 错误类型 | 独立 `ImportError`，`code()` 稳定码 `ERR_IMPORT_*`，重名与名称类复用 `ERR_CAPABILITY_*` | architecture.md §1 |
| 落盘语义 | 创建独占 rename，不复用 install 的替换式 swap；重名裁决收敛到 rename | architecture.md §2 |
| 锁 | 进程内 `static Mutex`，粒度整次导入；顺序正本 → digests → sources；后段失败不回滚正本 | architecture.md §3 |
| 临时目录 token | pid + 进程内计数器，Drop guard 清理，不引入 uuid | architecture.md §5 |
| 依赖 | `ureq` / `zip`(deflate) / `tar` / `flate2`(rust_backend)，依赖树无可复用项 | architecture.md §6 |
| 界面控件 | 全部复用 gpui-kit 或 forge-ui 既有薄包装，自建件为零；专家页两段 = 只传两枚 options | ui-usage.md §0 |
| busy 态 | 按钮 disabled + 预览行 Spinner，不内嵌 Spinner 进按钮 | ui-usage.md §5 S5 |
| 三项上限初值 | 压缩体积 10 MiB / 解压后 10 MiB / 文件数 512；本地文件夹的压缩体积取目录总体积 | architecture.md §1、spec.md 方案 |
| frontmatter 名称不一致 | 拒绝导入（`NameMismatch` 透传）；frontmatter 缺失或畸形视为无不一致 | architecture.md §4 |
| Git 子目录语法 | 只支持 `…/tree/<ref>/<dir>` | spec.md G1-01 |
| 派生名不合法 | 导入放行并列出；安装时报 `ERR_CAPABILITY_NAME_INVALID`；预览警告不阻断 | architecture.md §4、ui-usage.md §4 |
| 既有条目校验 | read / save / delete / set_enabled 改用 `check_component`；`validate_name` 留在 `create_*` 并新增到 `install_custom_*` | architecture.md §4 |
| G2-13 验证形态 | 结构守卫（处理函数无测试分支）而非运行时测试 | test-strategy.md §1 |

## 4. 文案补充

ui-usage.md §6 错误表在 architecture.md §4 裁决后需补一行：

| 错误类 | 文案 |
|---|---|
| frontmatter 名称不一致 | `来源内 {file} 声明的名称「{declared}」与导入名称「{name}」不一致，请修正后重试` |

## 5. 未决事项（实现期裁决）

| 事项 | 来源 | 处理 |
|---|---|---|
| `ureq` / `zip` / `tar` / `flate2` 过 `cargo deny` 与 `cargo machete` | architecture.md §9 | 实跑为准，被拒则换型回报 |
| G2-04 `PathPromptOptions` 过滤构造抽纯函数 | test-strategy.md | 实现者确认；抽不出则降为走查观察 + G3-04 真机取证 |
| G1-10 权限位断言在 Windows 的语义 | test-strategy.md | unix 断言 + Windows 结构断言分摊，评审裁决 |
| junction 夹具 dev-dependency 选型 | test-strategy.md | 过 cargo deny 白名单后定 |
| G3 公网取证样本地址 | test-strategy.md | Git 子目录形态用 `https://github.com/oil-oil/oil-ui/tree/main/skills/oil-ux`（单文件技能，名合法，frontmatter name 与目录名一致）；压缩包与直指 `.md` 样本取证时定 |

## 7. 设计走查

按 oil-ux Skill（`oil-oil/oil-ui` 仓库 `skills/oil-ux`，v0.38.0）做独立静态走查：任务能办成，无阻断；三处问题已采纳修订——段切换保留各段输入、名称警告文案补当下可做的动作、busy 态加「正在导入…」并明确 Esc / ✕ 无效且等待有界；另改专家页「.md 不唯一」文案为可执行动作。落 ui-usage.md 与 wireframe.md。

## 6. file 级触点

见 architecture.md §8。
