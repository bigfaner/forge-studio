# 测试策略：Studio 导入技能与专家（URL / 本地来源）

Spec：`.forge/specs/studio-capability-import/spec.md`（已批准）。AC 编号 = acProjection 顺序：G1-01…G1-27、G2-01…G2-14、G3-01…G3-08，共 49 条。

分层判据从装配位置出发：被测逻辑在测试进程内组装（import.rs、naming.rs、mod.rs 内函数）→ function 单元；跨「导入函数 + capabilities 正本落盘 + manifest」真实模块契约 → internal-api 集成；经真实 GPUI 窗口与真实页面驱动 → ui 走查；质量门命令与真机取证 → chore / G3。层间不降级不越级。

## 1. AC → 层 → 测试文件 → 替身/夹具

### G1 导入能力（27 条）

| AC | 内容摘要 | 层 | 测试文件 | 替身 / 夹具 |
|---|---|---|---|---|
| G1-01 | 三类来源接受、其余拒绝精确错误码 | function | `crates/forge-agents/src/capabilities/import.rs` 内 `#[cfg(test)]` | 字节来源 trait fake、RefuseRunner、tempdir 临时根 |
| G1-02 | 本地来源全程零网络 | function | import.rs `#[cfg(test)]` | 记录型网络字节来源 fake + 记录型 CommandRunner，断言两替身零调用 |
| G1-03 | git 克隆参数数组、无 shell 拼接 | function | import.rs `#[cfg(test)]` | RecordingRunner（抄 `install/registry.rs` 先例），断言 argv 逐参数 |
| G1-04 | Git 四形态真实仓库 | internal-api | `crates/forge-agents/tests/import_git.rs`（新） | 真实 git 二进制经真实 runner 在 tempdir 内 `git init` + commit 建夹具仓库；零网络（本地路径 clone） |
| G1-05 | 压缩包流式解压 + 三限累计超限中止 | function | import.rs `#[cfg(test)]` | 字节来源 fake 供给测试内构造的 zip/tar 字节（构造 helper 备 zip+tar+tar.gz 各一）；三限各一独立超限例 + 贴界不超一例 |
| G1-06 | 条目路径经 validate_rel_path（.. / 盘符 / UNC / ADS / 反斜杠） | function | import.rs `#[cfg(test)]`（naming.rs 既有 validate_rel_path 单测不重复） | 恶意相对路径条目预置进测试压缩包字节 |
| G1-07 | 符号链接 / 硬链接 / 非常规类型解压即拒 | function | import.rs `#[cfg(test)]` | tar mode 位构造型夹具 + zip 外部属性构造型夹具 |
| G1-08 | 保留设备名 / `. ` 与空格结尾段拒绝 | function | import.rs `#[cfg(test)]` | 条目名表驱动夹具（含带扩展名形式 `CON.txt`） |
| G1-09 | 嵌套压缩包不递归、按普通文件落盘 | function | import.rs `#[cfg(test)]` | 内嵌 zip 的外层 zip 字节夹具 |
| G1-10 | 不保留权限位 / 可执行位 | function | import.rs `#[cfg(test)]` | tar mode 0755 夹具；`#[cfg(unix)]` 断言落盘 mode 不含执行位，Windows 侧断言不触碰 unix mode 字段（豁免随平台） |
| G1-11 | 本地文件夹逐条目复制、原目录不被修改 | function | import.rs `#[cfg(test)]` | tempdir 源夹具；复制前对源做递归清单（相对路径+内容哈希+mtime+属性）快照，复制后重取比对相等 |
| G1-12 | 文件夹 reparse point / symlink / 非常规即拒 | function | import.rs `#[cfg(test)]`，`#[cfg(windows)]` 隔离 junction/属性例 | Windows：junction 夹具（见 §3）；unix：`symlink_metadata` 可判的 symlink 夹具 |
| G1-13 | 文件夹体积 / 文件数超限即拒 | function | import.rs `#[cfg(test)]` | tempdir 源夹具；体积、文件数各一超限例 + 贴界例 |
| G1-14 | 三来源条目树不含 `.` 开头文件与目录 | function | import.rs `#[cfg(test)]` | 三来源各一夹具，条目树内预置 `.` 开头文件与目录；断言落盘树与来源记录均无 |
| G1-15 | Windows 隐藏属性跳过，`#[cfg(windows)]` 隔离 | function | import.rs `#[cfg(test)]`，整模块 `#[cfg(windows)]` | SetFileAttributesW 夹具（见 §3）；非 Windows 仅跑 G1-14 名字规则（豁免理由：属性 API 平台专有，落 spec AC 文本，不写代码注释） |
| G1-16 | 专家来源 .md 数为零或多个即拒 | function | import.rs `#[cfg(test)]` | 每来源形态各一零例 / 两例夹具（含「Git 子目录多 .md」「压缩包任意位置多 .md」两裁决点） |
| G1-17 | 派生名不校验、照常落正本并列出 | internal-api | `crates/forge-agents/tests/import_store.rs`（新） | 真实 tempdir capabilities 根；派生名含非法字符夹具；断言正本在位且列读面返回 |
| G1-18 | 既有条目 read/save/delete/set_enabled 不再 validate_name 拒非法名 | function | `capabilities/mod.rs` 内 `#[cfg(test)]` | tempdir 根 + 预置非法名条目夹具 |
| G1-19 | 同上但含 `..` / 分隔符 / 盘符仍拒 | function | `capabilities/mod.rs` `#[cfg(test)]` | 恶意名表驱动 |
| G1-20 | 安装不合法名 ERR_CAPABILITY_NAME_INVALID 且 agent 侧零文件 | function | `install/skill.rs` / `install/experts`（按既有 `#[cfg(test)]` 位置）+ `tests/install_run.rs` 补一例 | RefuseRunner；断言错误码 + agent 安装布局目录逐级 read_dir 为空 |
| G1-21 | 创建独占落正本、目标已存在即重名失败不替换 | internal-api | tests/import_store.rs | 预置同名既有条目的真实根；断言失败后旧条目字节原样（内容哈希不变） |
| G1-22 | frontmatter 与名称一致性校验拒绝 | internal-api | tests/import_store.rs | frontmatter name ≠ 派生名的夹具；另回归 save_skill / save_expert 既有行为不回退 |
| G1-23 | sources 记录地址 / `local:<名>`，无绝对路径 | internal-api | tests/import_store.rs | 真实根导入后读 manifest.json 断言 sources 值形态；本地例断言值不含夹具临时根路径前缀 |
| G1-24 | 失败零落盘：无正本、无半态、sources 不写 | internal-api | tests/import_store.rs | 每失败类（§5 表）各一例；断言见 §5「零落盘」真红断言 |
| G1-25 | 临时目录唯一 token、并发互不干扰 | function | import.rs `#[cfg(test)]` | 受控临时根提供方注入同一 tempdir；两线程并发导入不同来源，断言两 token 目录并存、结果互不污染 |
| G1-26 | sources 与落正本同锁串行、先正本后 manifest | internal-api | tests/import_store.rs | 并发两导入同一根；断言 manifest 出现时两正本均已在位（反向时刻不存在），无半写 manifest |
| G1-27 | capabilities 根经 forge_dirs 登记键解析 | chore（验证=质量门 + 既有单测） | `capabilities/mod.rs` `#[cfg(test)]` 既有 `capabilities_root_*` 测试延伸 | tempdir home；断言经登记键而非自拼路径 |

### G2 界面入口（14 条）

| AC | 内容摘要 | 层 | 测试文件 | 替身 / 夹具 |
|---|---|---|---|---|
| G2-01 | 两页各有导入入口、共享对话框 | ui | `crates/forge-ui/tests/visual/scenarios/import_dialog.rs`（新，登记进 `mod.rs` 清单） | 两场景各自从技能页 / 专家团页点击真实侧栏入口进入再点「导入」；断言对话框锚点在场（N 入口 N 断言） |
| G2-02 | 三段切换 URL｜文件｜文件夹 | ui | import_dialog.rs | `segment` 步骤切换三段，各段断言对应控件锚点在场 |
| G2-03 | 专家页无文件夹段 | ui | import_dialog.rs | 负断言：文件夹段锚点 `visible()` 为假 |
| G2-04 | PathPromptOptions 过滤与页匹配 | function | 对话框组件文件内 `#[cfg(test)]`（要求实现把过滤扩展名构造抽成纯函数，如 `prompt_options(page)`） | 表驱动断言技能页 / 专家页扩展名集合 |
| G2-05 | 选定路径 / 输入地址后显示预览再确认 | ui | import_dialog.rs | 走查以受控临时根路径直接调用页面处理函数产生预览态；断言预览锚点（名称 + 来源形态文案） |
| G2-06 | 预览对不合法名显示警告仍可确认 | ui | import_dialog.rs | 非法名夹具路径；断言警告锚点在场 + 确认按钮可点且点击后导入完成 |
| G2-07 | 确认后台导入 + toast + 自动重扫 + 外观一致 | ui | import_dialog.rs（复合，拆分结算见 §6） | 临时根夹具 + 预置一个手建条目作外观对照 |
| G2-08 | 错误码→文案映射逐类完备 | function | 文案映射所在文件 `#[cfg(test)]` | 全错误码表驱动：每码断言非空中文文案；名称不合法文案含合法字符集字样 |
| G2-09 | 走查抽样三类错误文案 | ui | import_dialog.rs | 三场景：地址不合法、本地路径不存在、压缩包不安全（压缩包夹具字节由临时根提供）；断言对话框内错误文案锚点 |
| G2-10 | 失败后保留已输入地址 / 已选路径 | ui | import_dialog.rs | 失败场景后断言输入框 / 路径显示态仍含原值 |
| G2-11 | 处理函数完成技能文件夹导入、不经对话框 | ui | import_dialog.rs | 临时根文件夹夹具；直接调用处理函数；不经 `prompt_for_paths` |
| G2-12 | 处理函数完成专家 .md 导入、不经对话框 | ui | import_dialog.rs | 临时根 `.md` 夹具；同上 |
| G2-13 | 处理函数是对话框确认唯一正式路径、无测试分支 | chore（结构守卫） | 评审 + 结构 pin（grep 断言：处理函数无 `#[cfg(test)]` / 测试参数 / 环境开关） | 可红方式：结构 pin 脚本或评审清单项命中即红 |
| G2-14 | 按钮行与其它对话框共用同一组件 | ui | import_dialog.rs 场景内 | 结构守卫：断言按钮行锚点 id 与 `dialog_footer_buttons` 既有场景锚点一致 |

### G3 真机取证与质量门（8 条）

| AC | 内容摘要 | 层 | 形式 | 见 |
|---|---|---|---|---|
| G3-01 | 公网端到端：技能一例、专家一例 | ui | 真机人工取证 | §4 |
| G3-02 | 公网取证 Git 与压缩包各一例 | ui | 真机人工取证 | §4 |
| G3-03 | 本地来源真机：技能文件夹、专家 .md | ui | 走查场景即真机（真实窗口 + 真实文件系统），截图归档 | §4 |
| G3-04 | 系统文件对话框完成一次导入 | ui | 真机人工取证（prompt_for_paths 无替身、不可自动化） | §4 |
| G3-05 | Windows 隐藏属性真机一例 | ui | 走查场景（`#[cfg(windows)]` 场景）+ 截图 | §4 |
| G3-06 | cargo deny | chore | 质量门命令，末行 `GATE RESULT: PASSED` | — |
| G3-07 | cargo machete + forge-ui 依赖边界 | chore | 质量门；另核 forge-ui Cargo.toml 内部依赖仅 forge-agents / forge-mcp | — |
| G3-08 | cargo gate 全绿 | chore | `cargo gate`（全量只在收口跑一次；任务内 `--changed`） | — |

预算配比：function 单测约 30 条（快层，进提交门禁 `cargo test -p forge-agents`）；internal-api 约 6 条（同门禁）；ui 走查约 13 条（慢层，`--profile walkthrough`，单点迭代用 `FORGE_VISUAL_ONLY`，全量只在收口跑）；chore / G3 质量门 5 条 + 真机人工取证 5 条。慢层不堆安全感用例：走查只收对话框驱动面与外观一致性，字节级安全语义全部压在 forge-agents 两层。

## 2. 替身装配位置

| 替身 | 生产形态 | 测试注入点 | 形态 |
|---|---|---|---|
| 字节来源 trait | HTTP 下载 / 本地读取实现，经导入入口构造参数传入 | 单元：import.rs `#[cfg(test)]` 内 fake（`FakeBytes`：URL/路径 → 预置字节或错误码，含记录调用计数版供 G1-02 零网络断言）；集成：tests/*.rs 用本地读取真实现或 fake | 进程内，测试组合根 = 各测试模块的 fixture 构造函数 |
| CommandRunner | 真实 spawn git | `tests/common/mod.rs` 的 `RefuseRunner`（拒一切）/ `RecordingRunner`（记录 argv、可注入失败）复用先例 | 进程内 |
| 临时目录根提供方 | 系统临时目录包装（不直调 `std::env::temp_dir`） | 导入入口以参数接收临时根路径（或 trait）；测试侧传 `tempdir()` 路径；G1-25 传同一受控根 | 进程内，受控路径 |
| 系统文件对话框 `App::prompt_for_paths` | 无 trait、无注入缝 | 不设替身。走查侧不触对话框：页面处理函数（路径 → 导入）是对话框确认的唯一正式路径，走查直接以临时根路径调用该函数；对话框本身的可见性由 G3-04 真机取证覆盖 | 进程外 → 真机取证 |
| 正式装配 | `main` / 页面装配恒不接受测试配置切换 | 零测试后门（硬红线 5） | — |

## 3. Windows 专有 AC 测试形态

- 归置：全部隔离在 forge-agents `import.rs` 复制遍历的 `#[cfg(windows)]` 内；对应测试 `#[cfg(windows)]` 标注，非 Windows 上 `cargo test` 静默跳过——豁免声明落 spec AC 文本（已写明「属性 API 平台专有」）与 PR 结算 notes，不写代码注释。
- 隐藏属性夹具：`#[cfg(windows)]` 测试内经 `SetFileAttributesW`（经 `windows-sys`，加 `[dev-dependencies]` 前按 coding.md#deps 先跑 `cargo lint`）对 tempdir 内条目置 `FILE_ATTRIBUTE_HIDDEN`；被测代码按 spec 经 `symlink_metadata` 位测试取属性。
- junction 夹具：优先用 `junction` 类 dev-dependency（或 `windows-sys` `CreateFileW` + `FSCTL_SET_REPARSE_POINT`）建真 junction；不 spawn `cmd /c mklink`（硬红线 6 禁壳包装，且 mklink 需 shell）。符号链接 `symlink_dir` 需特权，测试不依赖：reparse 拒绝例以 junction 为准，unix 侧以普通 symlink 覆盖语义。
- G1-15 真机取证：走查场景内以 SetFileAttributesW 预置带隐藏属性的源文件夹再走导入，断言列表与落盘树均无该条目（该场景整体 `#[cfg(windows)]`）。

## 4. 真机取证（G3）清单

| 项 | 取证方式 | 证据形态 |
|---|---|---|
| 公网 Git 导入（技能） | 真机手点：技能页导入 → URL 段输入公网仓库地址（可带子目录）→ 预览 → 确认 → toast + 列表新条目 | 全程截图序列（对话框、预览、toast、列表）+ 导入后 `capabilities/skills/<name>/` 目录清单，归档 |
| 公网压缩包导出（专家） | 同上，URL 段输入 zip/tar 下载链接，目标为 `.md` 专家 | 同上 |
| 公网直指 .md | 同上，URL 直指单个 `.md` | 同上（可与上两条合并结算，但三形态地址各留一张对话框截图） |
| 本地文件夹导技能 | 走查场景 G2-11 即真机（真实 GPUI 窗口 + 真实文件系统） | `FORGE_VISUAL_OUT` 截图 + `index.md` 场景条目 |
| 本地 .md 导专家 | 走查场景 G2-12 即真机 | 同上 |
| 系统对话框 | 真机手点一次经 `prompt_for_paths` 完成导入（无替身不可自动化） | 截图（对话框 + 导入后列表），归档 |
| Windows 隐藏属性 | 走查场景：预置带 `FILE_ATTRIBUTE_HIDDEN` 的源文件夹导入，断言落盘树与列表无该条目 | 截图 + 断言通过记录，归档 |

证据归档落点按 quality-gate#walkthrough：`FORGE_VISUAL_OUT`（绝对路径）产 PNG + `index.md`；人工取证截图随结算归档到 spec 目录，不进源码树。

## 5. 覆盖预算与假绿风险

最易假绿的五条 AC 及「能真红」的断言（断言必须能在反例下变红，不接受只断言返回值 OK）：

| 风险 AC | 假绿形态 | 真红断言建议 |
|---|---|---|
| G1-11 原目录不被修改 | 只断言导入成功，源目录被写也绿 | 导入前对源做递归清单（相对路径+内容哈希+mtime+`symlink_metadata` 属性），导入后重取逐项比对相等；清单含 manifest 会触碰的路径以外的全部条目 |
| G1-24 零落盘 | 只断言返回 Err | 失败前后对 capabilities 根做条目集合快照比对相等（含 manifest.json 字节哈希不变）；受控临时根下无 import token 目录残留（read_dir 为空） |
| G1-20 agent 侧零文件 | 只断言错误码 | 按 agent 安装布局逐级 `read_dir` 断言为空（skill_dir / 定义内全部目标目录），不只看返回值 |
| G1-05 解压中止清空 | 只断言错误码 | 中止后受控临时根内 token 目录不存在；且贴界值（刚好不超）一例必须成功——防止实现把阈值判反仍双侧同红同绿 |
| G1-14/15 隐藏跳过 | 只断言导入成功 | 落盘树递归清单中不含隐藏条目名 + sources / 列读面不含；夹具内隐藏条目与正常条目同层级，缺一不可 |

其余风险：G1-04 真实 git 夹具若走替身 runner 即退化为 fake 全绿（硬红线 5），必须真实 spawn 本地 `git`；G2-07 toast 断言若只断「有 toast 元素」不绑文案，须绑条目名；导航类入口须「N 入口 N 在场断言」（tests/AGENTS.md 防假绿表）。

## 6. 复合 AC 结算拆分

- **G1-05 解压限额** → 拆 4 条独立用例结算：压缩体积超限 / 解压后体积超限 / 文件数超限 / 贴界不超（各独立夹具、独立错误码断言）。三限共用同一累计器不构成互证。
- **G2-07 后台导入+toast+重扫+外观一致** → 拆 4 个断言点逐项结算：
  1. 后台执行：确认后对话框关闭、断言导入完成前列表状态无新条目（settle_when 读真实列表状态）；
  2. toast：完成断言 toast 锚点在场且文案含条目名；
  3. 自动重扫：不手动刷新，完成断言列表状态含新条目（settle_when 超时 2s 即红）；
  4. 外观一致：预置一个手建条目作对照，断言新条目与对照条目渲染同一 item 类型、操作锚点齐备（编辑/启停/删除）。
  四点任一不对应即标 unmet，不以相邻断言代偿。

## 未决事项

1. G2-04 要求实现侧把 `PathPromptOptions` 过滤构造抽为可测纯函数——属实现方案建议，需 code-master 确认；抽不出则该 AC 降为走查观察 + G3-04 真机取证覆盖（层间分配按此回退）。
2. G1-10 权限位断言在 Windows 上语义受限（无 unix mode），unix 侧断言 + Windows 侧「不触碰 mode 字段」结构断言的分摊是否足够，留评审裁决。
3. junction 夹具的 dev-dependency 选型（`junction` crate 或 windows-sys 直写 reparse 点）须经 cargo deny 白名单确认后定。
4. G3-01/02 公网地址选型（用哪个真实仓库 / 下载链接做取证样本）未定，由取证执行时裁决。
