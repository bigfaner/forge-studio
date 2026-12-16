# studio-mcp-page 测试策略

被测面：forge-ui MCP 页纯逻辑与呈现。

> **归属修订（用户裁决，2026-12-17）**：两个读面（`mcp_registration` / `mcp_registered`）与其集成测试归 `capability-views`（G1 AC5–AC6）；本文的 internal-api 两行与相关用例随之移交，本 spec 只留 function（页面纯逻辑）与 ui（走查）两档。
依据：spec.md、已定裁决（同一渲染函数、已登记 = 服务键存在、注册表形态零外部命令、错误口径对齐 `validate`）、`crates/forge-agents/src/install/mcpjson.rs` 的 `RefuseRunner` 范式与 `crates/forge-agents/tests/install_run.rs` 的注入范式。

## 1. 分层选型

判据 = 装配位置；档位对照 spec tiers。

| 被测物 | 档位 | 层 | 装配位置与理由 |
|---|---|---|---|
| 读面（读盘：状态、条目文本、错误） | internal-api | 集成（`tests/mcp_read.rs`） | 灰盒，测试进程内调 `install::run` 写真实落点（tempdir）后经公开读面读回；读盘行为只有真实文件在环上才可证 |
| 注册表形态（手工命令文本、零外部命令） | internal-api | 集成 | 经 `InstallRequest.runner` 注入 `RefuseRunner`；注册表形态断言为纯文本比对，但与 `install::run` 同装配，归同一集成文件 |
| 页面纯逻辑（Agent 列表、`HintScope` 过滤、状态映射、状态迁移） | function | 单元（forge-ui 模块内 `#[cfg(test)]`） | 白盒，纯数据结构无 IO，进程内直测 |
| 页面交互与呈现（登记、徽标、预览块、走查取证） | ui | e2e（release 构建截图走查） | 黑盒，应用壳真实装配；G3 一张截图取证 |

```mermaid
flowchart TB
    subgraph e2e["e2e · ui 档位（1 张截图走查）"]
        UI["页面交互与呈现：左栏清单 · 右栏描述 · 预览/复制命令"]
    end
    subgraph integ["集成 · internal-api（tests/mcp_read.rs）"]
        RD["读面读盘：三形态 roundtrip · 注册表命令文本 · 状态 · 非法文件 · 卸载"]
    end
    subgraph unit["单元 · function（#[cfg(test)] 内联）"]
        PURE["页面纯逻辑：状态迁移 · HintScope 过滤 · 注册表登记守卫"]
    end
    PURE --> RD --> UI
```

**不写的层及理由**：

- **不为页面纯逻辑写集成/e2e 逻辑断言**：Agent 列表、HintScope 过滤、状态映射全部是纯函数，无装配缝，单元层即可全守卫；升层只增加成本不增加证据。
- **不为条目文本内容写单元级快照测试**：条目文本正确性由「与 `install::run` 写入文件解析相等」这一集成断言机械证明（见 §3），任何独立的文本快照都是第二正本，反而弱化「同一渲染」约束。
- **不写浏览器内 e2e 交互脚本**：ui 档位只收口截图走查；页面无异步流、无外部服务依赖，交互面靠结构守卫（页面注册表登记的单元断言）+ 走查覆盖。
- **不覆盖 scope=Project 的读面路径**：本页只看用户级（spec 方案节「本页只看用户级」）；Project 路径已有 `install` 侧测试覆盖，此处放弃并留痕。

## 2. 用例清单（逐 AC）

| AC | 用例 | 层 | 装配 | 断言 |
|---|---|---|---|---|
| G1-AC1（mcp_registration） | `json_entry_roundtrip_text_matches_install` | 集成 | tempdir → `install::run`（Claude 用户级）→ `mcp_registration` | 读面条目文本解析为 JSON 后 == 文件内 `mcpServers.forge` 条目；形态 = JsonEntry；路径指向用户级落点 |
| G1-AC1 | `json_eager_roundtrip_text_matches_install` | 集成 | 同上，Agent=Antigravity，`eager_tool_names` 注入与 `run` 同源 | 同上且 `tools` 逐工具 `eager:true`；形态 = JsonEntryWithEagerTools |
| G1-AC1 | `toml_roundtrip_forge_table_matches_install` | 集成 | tempdir → `install::run`（Codex）→ `mcp_registration` | 读面 TOML 表段解析后 == 文件内 forge 表段；形态 = Toml |
| G1-AC1 | `registry_manual_commands_match_registry_output` | 集成 | tempdir，`runner: &RefuseRunner` | 手工登记文本 == `registry::add_command(exe)` 输出、移除文本 == `registry::remove_command()` 输出；形态 = Registry；`RefuseRunner` 全程零调用（被调即 Err，计数 >0 即红） |
| G1-AC1 | `registration_reports_duplicate_policy` | 集成 | 同 roundtrip 三例 | 读面返回的重复策略 == Agent 定义中的 `DuplicatePolicy` 值（来源为定义，不硬编码期望串） |
| G1-AC2（mcp_registered） | `registered_after_install`（三种文件形态参数化） | 集成 | `install::run` 后读面 | 状态 = 已登记（服务键存在口径） |
| G1-AC2 | `registered_ignores_stale_command` | 集成 | 种入 forge 键但 command 指向过期路径 | 仍 = 已登记（反向证明不校验 command 一致性） |
| G1-AC2 | `registry_form_reports_registry_without_disk_read` | 集成 | 落点目录**不建文件**，`RefuseRunner` | 状态 = 注册表形态；断言目录内无任何文件被创建（不读盘不写盘的负证） |
| G1-AC2 | `unregistered_when_no_forge_key` | 集成 | 种入含 `other` 无 `forge` 的合法文件 | 状态 = 未登记 |
| G1-AC2 | `unregistered_when_file_absent` | 集成 | tempdir 空目录 | 状态 = 未登记；文件仍不存在 |
| G1-AC2 | `uninstall_then_absent` | 集成 | `install::run(uninstall=true)` 后读面 | 状态 = 未登记 |
| G1-AC2/G1-AC3 | `invalid_json_reports_invalid_data_with_filename` | 集成 | 种入 `{ not json` | `Err` kind == `InvalidData`，消息含落点文件名；文件逐字节未变（不写盘） |
| G1-AC3 | `non_object_root_reports_invalid_data_with_filename` | 集成 | 种入 `[1,2]` | 同上，消息含「顶层不是 JSON 对象」口径 |
| G1-AC3 | `wrong_key_type_reports_invalid_data_with_filename` | 集成 | 种入 `{"mcpServers": []}` | 同上，消息含「mcpServers 不是对象」口径 |
| G1-AC3 | `mcp_registration_error_aligns_validate` | 集成 | 同三非法文件 | 读面错误 kind/消息口径与 `validate` 对同一文件的错误一致（kind 相等或消息逐字相等，实现时定死其一） |
| G2-AC1 | `page_registered_via_registry_zero_shell_change` | 单元 | forge-ui `#[cfg(test)]` | 页面注册表含 MCP 登记项；壳的页面登记清单断言不因本 spec 变化（结构守卫） |
| G2-AC1 | `page_state_transitions` | 单元 | 纯状态机直测 | 每个（选中 Agent / 读面结果 / 解析失败）迁移：输入 → 期望状态，含琥珀态携带原因文本 |
| G2-AC5 | `hints_filtered_by_hint_scope` | 单元 | 构造含 Always + ProjectOnly 的 `install.hints` | Always 显示、ProjectOnly 不显示；顺序保持定义序 |
| G2-AC2/3/4 | 左栏清单 / 右栏描述 / 条目预览与复制命令 | ui | release 构建，应用壳真实装配 | 走查清单逐项核对 + 一张截图取证（G3-AC2）；预览与读面输出的一致性由「页面消费公开读面」的结构守卫 + 截图比对，不在 e2e 写文本断言 |
| G3-AC1 | `dependency_boundary_unchanged` | 门禁 | cargo gate | `cargo tree -p forge-ui` 依赖闭包仍只有 forge-agents 与 forge-mcp；无新增依赖（见 §5） |

## 3. 「同一渲染」的机械证明

- **正向证明**：同一 tempdir，先 `install::run`（真实写入路径）再调 `mcp_registration`，断言读面条目文本与文件内 forge 条目**解析后相等**（JSON 逐字段、TOML 表段解析后相等）。
- **可红性说明**（撤掉复用必红的反例链）：
  1. 读面改为自写序列化（哪怕只多/少一个尾随换行或字段差异）→ 两侧解析不再相等 → `*_roundtrip_*` 全红。
  2. 断言对称：install 侧改走旁路序列化同样红——任何一侧「复制一份」都触发。
  3. 取「解析后相等」而非「字节相等」：字节级断言会因键序等序列化噪声产生假红；解析相等已足以证明同一渲染——两份独立序列化在结构上逐字段对齐的概率为零。
- **负证**：`RefuseRunner` 是「注册表形态零外部命令」的可红断言——读面一旦发起任何命令调用，runner 返回 `Err` 且调用计数 > 0 即红。

## 4. 落位与 dev-dependency

| 产物 | 位置 |
|---|---|
| 读面集成测试 | `crates/forge-agents/tests/mcp_read.rs`（新增，外部集成，只走公开 API：`install::{run, InstallRequest, mcp_registration, mcp_registered}`） |
| `RefuseRunner` | 测试文件内定义（`install_run.rs` 范式；如需共享放 `tests/common/`，不进 src） |
| 页面纯逻辑单元测试 | `crates/forge-ui/src/mcp_page.rs` 内联 `#[cfg(test)]`；页面注册表结构守卫落在 `pages.rs` 内联测试 |
| dev-dependency | `crates/forge-agents`：`tempfile`（已有，确认即可）；serde_json 已在 dependencies，集成测试可直接用。**不新增任何依赖** |
| 替身注入缝 | 复用 `InstallRequest.runner` 构造参数，测试侧组合根在测试文件内完成装配；读面签名不引入任何测试开关 |

## 5. 质量门要点与 AC 可判定性核查

**质量门**：

- `cargo gate` 全绿：fmt / clippy（lint 子规则 g/d/e 生效）/ test / doc。
- 分层进 CI：单元与 forge-agents 集成（tempdir，秒级）进提交门禁；ui 截图走查只在收口/发布轮执行（慢层不进提交门禁）。
- 禁弱断言：状态、错误 kind、错误消息关键词、命令文本全部精确断言；`RefuseRunner` 调用计数为强断言（>0 即红）。
- G3-AC1「不新增依赖」可判定化：review checklist 加机械检查——`cargo tree -p forge-ui --edges normal` 输出与基线比对，`Cargo.toml` diff 无新 `[dependencies]` 条目；不做无声豁免。

**AC 可判定性核查**：

- G1-AC1「同一渲染函数，不复制」：可判定——§3 roundtrip 相等断言机械证明。PASS。
- G1-AC2「已登记 = 服务键存在」：可判定——含过期 command 的 forge 键仍判已登记（`registered_ignores_stale_command`），反向证明不校验一致性。PASS。
- G1-AC3「零外部命令」：可判定——RefuseRunner 注入即红机制。PASS。
- G2-AC1「应用壳代码零改动」：结构守卫断言壳登记清单。PASS。
- G2-AC5「仅项目级提示不在用户级视图显示」：HintScope 过滤纯函数单元断言。PASS。
- G2-AC2/3/4（ui 呈现）：走查清单逐项核对 + 截图留痕，符合 ui 档位口径。PASS。
- G3-AC2「release 构建截图一张」：产物级可判定。PASS。

**核心守卫断言清单**（评审波抽样母体）：

1. roundtrip 三形态条目文本解析相等（集成，可红：任一侧独立序列化即红）
2. 注册表手工命令 == `registry::add_command/remove_command` 输出（集成，可红）
3. RefuseRunner 调用计数 == 0（集成，可红：读面发起命令即红）
4. 三类非法文件 → InvalidData + 文件名前缀 + 文件未变（集成，可红）
5. 已登记忽略过期 command（集成，可红）
6. HintScope 过滤（单元，可红）
7. 页面注册表登记 + 壳登记清单不变（单元结构守卫，可红）
8. forge-ui 依赖边界不变（门禁机械检查，可红）
