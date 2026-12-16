# 缺陷清偿（一）使用方式与 CLI 行为契约增量（api-usage）

> 使用方视角：终端用户与脚本/外部调用方只凭本文档即可接入；不对内核实现做承诺。本文是 `defect-backlog-1` 交付后的对外契约增量；`forge worktree` / `completions` 的完整契约正本仍是 `.forge/specs/forge-cli-absorption/design/api-usage.md`，本文只写变更点与新增口径。

## 1. `forge completions <shell>`（`4f082a1d` 增量）

```text
forge completions <shell>    # shell ∈ powershell | bash | zsh | fish
```

| 场景 | 退出码 | stdout | stderr |
|---|---|---|---|
| 成功 | `0` | 完整补全注册脚本，**只有脚本** | 空 |
| 脚本生成或写入失败 | `2` | **恒为空** | 单行 `forge completions: 注册脚本生成/写入失败：<原因>` |
| 非法 shell / 缺参数（clap 拒绝） | `2` | usage 提示（非 JSON） | clap 错误输出 |

- 契约要点：失败路径 **stdout 恒空**，脚本接入方可以安全地 `source <(forge completions bash)`——失败不会把半截脚本灌进 shell。
- 注册方式不变（动态协议，一次注册实时生效）：

```powershell
forge completions powershell | Out-String | Invoke-Expression   # 加入 $PROFILE
```

```bash
source <(forge completions bash)   # 加入 ~/.bashrc；zsh 同款
forge completions fish > ~/.config/fish/completions/forge.fish
```

## 2. `forge install` / `forge uninstall`（`403683c6` 增量：轻量安装清单）

### 2.1 清单落点与路径基准

每次安装写入一份 manifest JSON，记录**本次安装前盘上不存在、由本应用新建**的文件与目录（含 JSON 配置文件：`.mcp.json` / `mcp_config.json` / `settings.json`）。

- 清单内路径一律**相对 `scope_root`** 存储（用户级 = `home_root`，项目级 = `project_root`），`/` 分隔，无 `../` 段——即使清单文件本身挂在 `~/.claude/` 等子目录下，登记的 `.mcp.json`、`.gemini/antigravity-cli/settings.json` 等也按 scope_root 相对口径解释。
- 落点（宿主 × 范围）：

| 宿主 × 范围 | 清单落点 |
|---|---|
| `--agent claude` × 用户级 | `~/.claude/.forge-studio-manifest.json` |
| `--agent claude` × 项目级 | `<project>/.claude/.forge-studio-manifest.json` |
| `--agent agy` × 用户级 | `~/.gemini/config/.forge-studio-manifest.json` |
| `--agent agy` × 项目级 | `<project>/.agents/.forge-studio-manifest.json` |

### 2.2 卸载口径

- **有清单（常规路径）**：只删除清单登记的新建文件与目录，按「先文件 → 清单自身 → 子目录（仅已空）→ 父目录」逆序回收；安装前已存在的文件与目录**原样保留**——
  - 预置空指令文件：卸载后仍是空文件（仅摘除托管块）；
  - 预置非空指令文件：仅摘除 `<!-- forge-studio:tenets -->` 托管块，其余内容不动；
  - 预置同名 `SKILL.md`：不在新建清单内，卸载后保留；
  - 预置空目录（含每专家子目录）：保留。
- **损坏或未知版本清单**：清单文件存在但 JSON 损坏、schema 非法或版本不符时，卸载 fail-closed 报错并零删除（不静默降级、不动盘上文件）。
- **JSON 配置文件**：
  - **安装前不存在（登记为新建）**：卸载移除本条目后，若文件内已无任何其它用户数据（`mcpServers` 为空且无其它顶层键；permissions 同理：`permissions.allow` 为空、`permissions` 无其它键、顶层无其它键）→ **删除该文件**，并剪枝已空的新建父目录（如 `.gemini/antigravity-cli`）；若仍有其它用户键/条目 → 仅写回移除条目后的 JSON。
  - **安装前已存在**：无论卸后是否为空，**永不删除文件**，仅写回移除条目后的 JSON。
- **历史无清单用户（首次 `--uninstall` 且盘上无清单）**：保守策略——托管块摘除后剩余为空的指令文件**保留空文件**；既有空目录一律保留；JSON 配置文件仅移除本应用条目、文件保留；带 `<!-- forge-studio:expert -->` 标记的专家文件与已知 `SKILL.md` 正常卸载，不因缺清单报错。
- **覆盖策略保护（Antigravity `DuplicatePolicy::Overwrite`）**：安装前已存在的文件不记入清单，卸载时保留文件本体（托管块文件仅摘托管块）；每专家子目录仅在清单登记为新建且已空时回收。

### 2.3 幂等行为

- `install → install`：清单做并集，既有新建登记不丢失、不被改判为「预存」。
- `install → uninstall → install → uninstall`：两次装卸终态一致（全新安装场景全删净，含清单文件本身）。
- Claude 与 Antigravity 双宿主各自持有独立清单，互不回收对方的落点。
- 部分安装失败：已成功新建的路径已在清单内，后续卸载可正确回收；未写入部分不登记。

## 3. `forge worktree <target>` 定位与消歧（`fe2b3952`、`0ae93f14` 增量）

`remove <target>`、`status [<target>]`、`push [<target>]`、`checkout --worktree <target>` 统一按以下次序定位：

```mermaid
flowchart LR
  In["target 与进程 cwd"] --> N{"满足名称形态？\n（非空、非绝对、无 . / .. 段，允许多段 feature/x）"}
  N -->|"是"| R1["按 worktrees_root/target 查注册表"]
  R1 -->|"命中"| Hit["返回该 worktree"]
  R1 -->|"未命中"| R2["按进程 cwd 归一为绝对路径后精确匹配"]
  N -->|"否"| R2
  R2 -->|"命中"| Hit
  R2 -->|"未命中"| Err["ERR_TARGET_NOT_REGISTERED，退出码 2"]
```

- **名称形态判定**：非空（去首尾空白）、非绝对路径（Unix 根 / Windows 盘符 / UNC / 反斜杠根）、**任一段等于 `.` 或 `..` 即非名称形态**——`./sub/dir`、`sub/./dir` 直接按相对路径走 `cwd` 归一分支。
- **盘符相对路径显式拒绝（`C:foo`，盘符冒号后非 `/` 非 `\`）**：绝不进入 `cwd.join`；定位类子命令（remove/status/push/checkout）返回 `ERR_TARGET_NOT_REGISTERED`，`create` 返回 `ERR_WORKTREE_NAME_INVALID`，均退出码 `2`。
- **关键行为变化**：相对多段路径（如 `sub/dir`）不再被误当作 worktree 名称；当它不命中注册表时按当前进程 `cwd` 归一为绝对路径精确匹配。示例：

```bash
cd /repo/docs                      # cwd 归一后 /repo/docs/sub/dir 指向已登记 worktree
forge worktree status sub/dir      # 命中 → 输出该 worktree 状态
forge worktree status ./sub/dir    # 含 . 段 → 按相对路径 cwd 归一，同上命中
forge worktree remove feature/x    # 名称形态：先按 .forge/worktrees/feature/x 查注册表
forge worktree remove nope         # 未命中 → ERR_TARGET_NOT_REGISTERED，退出码 2
forge worktree status C:foo        # 盘符相对路径 → ERR_TARGET_NOT_REGISTERED，退出码 2
forge worktree create C:foo        # 盘符相对路径 → ERR_WORKTREE_NAME_INVALID，退出码 2
```

- Windows 路径断言口径（测试与脚本对照用）：路径相等性一律按 `Path` 分量比较，不做字符串拼接比较——脚本侧同理避免对 `forge` 输出路径做平台相关字符串断言。
- `<target>` 缺省（status/push/checkout）仍按当前工作目录对所属 worktree 做最长前缀匹配；`--worktrees-root`、`--path` 归一口径不变。

### 对 `.forge/specs/forge-cli-absorption/design/api-usage.md` 的修订对照块

**现状（L32–33，两行次序矛盾）**：

> L32：`<target>` 先按**名称**匹配……未命中再按**精确路径**匹配已登记条目（绝对路径直接匹配；相对路径型 `<target>` 由 CLI 层归一为绝对路径后精确匹配……）
> L33：……`<target>` 由 CLI 层先按名称形态（非空、非绝对、无 `..` 段，允许 `feature/x` 多段）**原样传内核做名称优先匹配，仅路径形态（绝对路径或含 `..` 段的相对路径）才归一为绝对路径精确匹配**

**修订后（两行统一为一条口径）**：

- **统一 `<target>` 定位**：`remove <target>`、`status [<target>]`、`push [<target>]`、`checkout --worktree <target>` 共用——先按**名称形态谓词**（非空、非绝对路径、**任一段等于 `.` 或 `..` 均不满足**，允许 `feature/x` 多段）判定：满足名称形态的 `<target>` 先按 `worktrees_root/<target>` 在注册表精确匹配；**未命中则继续**按进程 `cwd` 归一为绝对路径后精确匹配；不满足名称形态的（绝对路径、含 `.`/`..` 段）直接按 `cwd` 归一为绝对路径精确匹配；**盘符相对路径（`C:foo`，盘符冒号后非 `/` 非 `\`）一律显式拒绝**——定位类子命令返回 `ERR_TARGET_NOT_REGISTERED`，不进入 `cwd.join`；两轮均未命中 → `ERR_TARGET_NOT_REGISTERED`。缺省 `<target>` 时（status/push/checkout）按当前工作目录对其所属 worktree 做「最长前缀匹配」定位。主检出锚恒取 `git worktree list --porcelain` 首条目，在已有 worktree 或仓内子目录执行不发生嵌套。
- **相对路径归一**：相对的 `--path`、`--worktrees-root` 由 CLI 层按进程当前工作目录归一为绝对路径后再传内核；相对多段 `<target>`（如 `sub/dir`）**由内核先查注册表、未命中再按显式传入的 `cwd` 归一**（CLI 层不做单串形态预转换）；含 `.`/`..` 段的相对路径同样由内核按 `cwd` 归一精确匹配；内核入口显式接收 `cwd`，不读环境变量、不自行取进程 cwd。
- **配套**：`create` 的 `<name>` 名称拒绝集合同步扩充——含 `.`/`..` 段与盘符相对路径（`C:foo`）均报 `ERR_WORKTREE_NAME_INVALID`。

## 4. 退出码速查（本 spec 涉及面）

| 场景 | 退出码 | stdout | stderr |
|---|---|---|---|
| `completions <shell>` 成功 | 0 | 注册脚本 | 空 |
| `completions <shell>` 生成/写入失败 | 2 | 空 | 原因单行 |
| `install` / `uninstall` 成功（含历史无清单保守卸载） | 0 | 安装/卸载报告行 | 跳过与提示行 |
| `worktree` 定位失败（含 `C:foo` 盘符相对路径） | 2 | 空（文本模式） | `ERR_TARGET_NOT_REGISTERED` 诊断 |
| `worktree create` 名称非法（含 `.`/`..` 段、`C:foo`） | 2 | 空（文本模式） | `ERR_WORKTREE_NAME_INVALID` 诊断 |
