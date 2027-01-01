# Studio 导入技能与专家（URL / 本地来源）

## 用例

```mermaid
flowchart LR
  U((用户)) --> UC1[技能页：导入]
  U --> UC2[专家团页：导入]
  UC1 --> S[对话框：来源三段切换]
  UC2 --> S
  S --> A[URL：Git 仓库 / 子目录 / 压缩包链接]
  S --> B[文件：压缩包或 .md]
  S --> C[文件夹：仅技能页]
  A --> P[预览名称与来源形态]
  B --> P
  C --> P
  P --> I[确认 → 后台导入]
  I --> R[toast + 自动重扫]
  I --> E[按类报错，零落盘]
```

## 用户旅程

技能页与专家团页的自定义条目目前只能手建（输入名称 + 源文模板）。用户想导入位于远端的技能（一个带 `SKILL.md` 的目录）或专家（一个 md 文件），或手上的本地压缩包 / `.md` / 文件夹时，没有入口（台账 31992461）。

**根本需求**：一个「导入」入口，三种来源——URL、本地文件、本地文件夹——都变成与手建完全同路径的自定义条目。意图为 **new-feature**：草稿期内由「仅 URL」扩为「URL + 本地」，不新开 spec。

## 用户裁决（2026-12-20、2026-12-23）

- 来源三种都支持：Git 仓库地址（可带子目录）、zip / tar 下载链接、本地压缩包、本地 `.md`、本地文件夹
- 技能页与专家团页**同构支持**；本地文件夹仅技能页
- 本地压缩包格式与 URL 口径一致：zip / tar / tar.gz / tgz
- 对话框合并为一个，内含来源三段切换：URL｜文件｜文件夹；不做独立按钮，不做拖拽
- 本地来源记 `local:<文件或目录名>`，不记本机绝对路径
- **不复制任何隐藏文件**，三种来源统一；隐藏判定跨平台：名字以 `.` 开头全平台都算隐藏，本地文件夹在 Windows 额外把带 `FILE_ATTRIBUTE_HIDDEN` 属性的条目算隐藏（压缩包内属性不可靠，只按名字判）
- **只做界面**，命令行本期不加导入子命令（解析下载能力仍落 forge-agents，便于日后接 CLI）

## 评审裁决（2026-12-23）

- 专家页 URL 段**保留** Git 子目录形态：取子目录内唯一的 `.md`，多于一个即拒绝
- 评审推翻：派生名不合法**允许导入**，安装到 agent 时再报错，由用户修正
- 随之放宽既有条目的读/存/删/启停校验为单路径分量安全检查

## 方案

```mermaid
flowchart LR
  UI[导入对话框] -->|来源切换| S{字节来源}
  S -->|URL| D[HTTP 下载 / git clone]
  S -->|文件| F[读本地压缩包或 .md]
  S -->|文件夹| G[复制目录树到临时目录]
  D --> X[解压到临时目录]
  F --> X
  G --> H[过滤隐藏文件]
  X --> H
  H --> V[校验：结构 / 重名 / 穿越与链接 / 上限]
  V -->|通过| W[原子写正本 + 记 sources]
  V -->|失败| Z[零落盘]
```

- **单一管道**：过滤、校验、落盘函数只有一份实现，三种来源只替换「字节获取」段
- **来源与注入缝**：
  - git 经既有 `CommandRunner` 注入，测试用替身
  - HTTP 下载 | 本地读取经新增字节来源 trait 注入，测试用替身
  - 临时目录根经注入的路径提供方，不直接调 `std::env::temp_dir`，测试侧传受控临时根
  - 系统文件对话框 `App::prompt_for_paths` 不是 trait、无注入缝，不设替身；对话框把选定路径交给页面的单一处理函数，该函数是对话框确认的唯一正式路径，不存在仅供测试的旁路入口
- **名称**：
  - 技能名 = Git 子目录名 / 压缩包顶层目录名 / 本地文件夹名
  - 专家名 = `.md` 文件名去扩展名：URL 直指单个 `.md`、Git 子目录内唯一的 `.md`（多于一个即拒绝）、压缩包内恰含一个 `.md`（位置不限，多于一个即拒绝）、本地 `.md`
  - 派生名**不在导入时校验**：不合法名照常落正本并列出；安装到 agent 时由 `read_skill` / `read_expert` 以 `ERR_CAPABILITY_NAME_INVALID` 拒绝，文案提示合法字符集（小写字母、数字、连字符）；预览阶段对不合法名显示警告但仍允许确认
  - 为此既有条目的读、存、删、启停（`read_skill` / `read_expert` / `save_skill` / `save_expert` / `delete` / `set_enabled`）改用「单路径分量」安全检查（含 `..`、路径分隔符、盘符的名字仍拒），不再以 `validate_name` 拒绝；`validate_name` 保留在 `create_*` 与安装路径
  - 用户修正路径：改来源名 → 删除旧条目 → 重导；本期不做重命名
  - 与内置清单或既有自定义条目重名即拒绝
- **落正本**：与手建条目完全同路径——`capabilities/skills/<name>/` 或 `capabilities/experts/<name>.md`；**创建独占语义**：staging 目录 rename 到目标位，目标已存在即失败报重名，不用带备份的替换式 swap；重名裁决收敛到 rename 这一步；frontmatter 与名称一致性校验从 `save_skill` / `save_expert` 抽出复用，不另起写路径
- **来源记录**：`capabilities/manifest.json` 新增 `sources` 一节（name → 地址或 `local:<名>`），仅供展示与追溯；sources 更新与落正本在同一把导入互斥锁内串行，先写正本后写 manifest
- **临时目录**：每次导入用进程内唯一 token 命名，Drop guard 兜底清理（panic 与早退路径都清）；显式清理失败仅告警
- **隐藏文件**：名字以 `.` 开头的文件与目录三种来源都跳过；本地文件夹在 Windows 额外跳过带 `FILE_ATTRIBUTE_HIDDEN` 的条目（位测试，经 `symlink_metadata` 取属性；`#[cfg(windows)]` 隔离在 forge-agents `import.rs` 的复制遍历内，不落 UI）；压缩包只按名字判
- **安全边界**：
  - 先到临时目录再校验，通过才落正本；不执行来源里的任何脚本或钩子
  - 解压逐条目流式：每条目先经既有 `validate_rel_path` 校验相对路径（覆盖 `..`、盘符绝对/相对、UNC、ADS 冒号、反斜杠）再落字节，以组装出的相对路径落盘；tar 按 mode 位、zip 按外部属性判符号链接 / 硬链接 / 非常规类型，解压即拒
  - 条目名另拒 Windows 保留设备名（含带扩展名形式）与以 `.` 或空格结尾的段
  - 压缩体积、解压后体积、文件数边解边累计，越限即中止并清空临时目录；上限初值 10 MiB / 10 MiB / 512（本地文件夹的「压缩体积」取目录总体积）；嵌套压缩包不递归，视为普通文件
  - tar 不保留权限位，不用 `Archive::unpack` 一把梭
  - 本地文件夹逐条目复制，每条目复制前当场重取 `symlink_metadata` 复查：带 `FILE_ATTRIBUTE_REPARSE_POINT` 即拒（junction / symlink / 挂载点一律拒），符号链接与非常规文件即拒；任何一条失败即中止并清空临时目录；目录总体积与文件数边复制边累计
- **本地来源只读**：导入不修改、不移动、不删除用户的原文件或目录；本地来源全程不发起网络请求
- **不执行**：全程只读字节，不执行来源里的任何脚本、钩子或程序；解压不保留权限位、不设置可执行位
- **失败**：按类报错——地址不合法、不可达、不是 Git 仓库、子目录不存在、本地路径不存在或不可读、不是技能/专家结构、来源含多个条目、重名、frontmatter 名称与派生名不一致、超出上限、压缩包不安全。任何失败零落盘
- **界面**：三段切换对话框实现为 forge-ui 内单一共享组件，来源段按页面参数显隐「文件夹」段，两页只装配；走查以临时目录路径调用处理函数完成本地导入

## 改动范围

| 触点 | 改动 |
|---|---|
| `crates/forge-agents/src/capabilities/import.rs`（新建） | 来源解析、字节来源 trait、临时目录提供方、流式解压、逐条目复制、隐藏文件过滤、校验、创建独占落盘、导入互斥锁 |
| `crates/forge-agents/src/capabilities/mod.rs` | 导入模块 re-export；从 `save_skill` / `save_expert` 抽出 frontmatter 一致性校验供复用；既有条目读/存/删/启停改用单路径分量检查 |
| `crates/forge-agents/src/capabilities/naming.rs` | 新增单路径分量检查函数；`validate_name` 不变 |
| `crates/forge-agents/src/capabilities/manifest.rs` | `sources` 一节（`#[serde(default)]`），含 `local:` 值 |
| `crates/forge-ui/src/common/` 下新增导入对话框组件（单一共享） | 三段切换、`prompt_for_paths` 构造、预览、错误文案 |
| `crates/forge-ui/src/skills_page.rs` | 「导入」入口、装配对话框、路径处理函数 |
| `crates/forge-ui/src/experts_page.rs` | 同构，无「文件夹」段 |
| `crates/forge-ui/tests/` | 本地来源走查场景（技能文件夹、专家 `.md` 各一例） |

复用核销：**界面控件优先复用 gpui-kit 组件**（Dialog、Tabs、Input、Button、Attachment、DescriptionList、Alert、Notification、Spinner 等），gpui-kit 无对位时才自建并写明原因；原生文件对话框用 gpui 0.3 自带 `App::prompt_for_paths(PathPromptOptions)`，不新增依赖；对话框按钮行复用 `widgets::dialog_footer_buttons`；相对路径校验复用 `naming::validate_rel_path`；目录键经 forge_dirs 登记解析，不自拼路径。平台专有逻辑（文件属性位、重解析点）隔离在 `#[cfg(windows)]`。

新增依赖：HTTP 客户端与归档解压各一，须通过 `cargo deny`（许可证、安全公告、来源白名单）与 `cargo machete`。forge-ui 的内部依赖仍只有 forge-agents 与 forge-mcp；导入能力全部经 forge-agents 公开面暴露。临时目录经系统临时目录，导入结束（成功或失败）即清理。

## tiers 交付档位

`ui / internal-api / function / chore`，与扩范围前一致；本地来源不引入新档位。

## 不在范围

- 命令行导入子命令
- 从一个来源导入多个条目（一个地址或路径一个条目）
- 拖拽到页面
- 已导入条目的「检查更新 / 重新拉取」
- 镜像、代理、鉴权配置（走系统 git 与环境代理设置）
