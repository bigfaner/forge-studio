# 设计：Bug 台账内核：登记、修订、终态、复发链与读面

```yaml
spec: bug-ledger
status: 已成文（architect / test-master 产出汇总）
tiers: internal-api / function / chore
```

> 本文是汇总入口，不含新设计：架构细节看 architecture.md，测试细节看 test-strategy.md；实现者按「architecture 定怎么接 → test-strategy 定怎么验」顺序读。

## 1. 范围

来自 spec.md 的 Goals；消费方为 studio-project-ledger（Bug 台账页），页面 AC 不因本 spec 改变。

## 2. 设计文档地图

| 文档 | 作者 | 回答 |
|---|---|---|
| design/architecture.md | architect | 模块落位、迁移、签名、纯函数、事务与索引、风险、Goal↔AC 落点 |
| design/test-strategy.md | test-master | 逐 AC 档位 → 验证层 → 断言；集成组装；夹具；前置顺序

## 3. 架构要点

新 crate forge-project（11 文件：service / revision / recurrence / filter / suggestions / git / errors / migrations / repos / lib / tests support），依赖 forge-db / forge-infra；迁移逐字承袭 dsh project 域 v1–v2（钉住 91a4736d，migrations-ddl.ts:16-143），域锚 project、ceiling=2，指纹常量落 tests/support + 真机只读锚；BugService 六动词全 Input/Output 结构体，dsh 语义边界落 SessionContext，超集落 error_types / recurrence_only / total / error_type_suggestions；git 反查经 ports::CommandRunner 注入、事务外解析、fail-soft 经 on_git_soft_fail 回调留痕；纯函数 8 项（环检测 visited + 256 深度上限、变体归并、page_window / total 单源）零 gpui 零 rusqlite；lints：forge-project→(forge-infra, forge-db)、forge-mcp / forge-ui→forge-project，external_exclusive 追加 rusqlite。细节与建议签名见 architecture.md。

## 4. 测试策略要点

- 17 条 AC 逐条到验证层与可数断言；function 档 3 组纯函数用例；internal-api 错误路径 9 反例 ×（typed 码 + 零落库）；迁移指纹沿 migration_guards.rs（含拒开反测）、真库只读沿 real_db_readonly.rs（#[ignore]）；双连接 busy、EXPLAIN 含 idx_bugs_status；夹具 fx_bug_types_20 / fx_recurrence_chain / fx_bug_states / fx_bug_revisions 全走写径；无 e2e
- 各节：1. 按 AC 档位的验证方式表；2. function 档：纯函数用例清单；3. internal-api 档；4. ui / chore 档；5. 夹具；6. 缺口与前置；7. 不测什么。

## 5. Goal ↔ AC 落点（按 AC 组归并；逐 AC 见 test-strategy §1）


| Goal | AC 组 | 落点 | 测试 |
|---|---|---|---|
| G1 登记与修订 | 登记成功 / 修订语义 | `service.rs::record_bug / update_bug`、`revision.rs`、`suggestions.rs` | internal-api，逐 AC 见 test-strategy §1 |
| G1 | fail-closed 零落库 | `errors.rs` typed 码 + 各守卫拒收路径 | 集成（计数前后相等） |
| G1 | commit_hash 形态 | `git.rs` `COMMIT_HASH_RE`（40 位小写十六进制，short 拒收） | 单元 |
| G2 终态与复发链 | 终态回填 | `service.rs::resolve_bug` 三径合一 | 集成 |
| G2 | git fail-soft | `git.rs` + `ports::CommandRunner` 注入 | 集成（StubRunner） |
| G2 | 环检测 / 链上下文 / 词表 | `recurrence.rs` / `suggestions.rs` 纯函数 | function（单元） |
| G3 筛选与读面 | list_bugs / bug_stats / get_bug | `filter.rs` + `service.rs` 读面 | internal-api + function |
| G3 | 热路径索引 | `idx_bugs_status` EQP 断言 | 集成 |
| G4 存储与迁移 | 指纹 / 共库一致 / 同事务 / busy | `migrations.rs` / `tests/*` | internal-api |


## 6. 裁决与未决

- 评审矛盾的裁决结果已附在 architecture.md 末尾（登记按 dsh 不写 revisions；CommandRunner 名称），spec 文本已同步。
- 未决与风险：登记留痕口径按 dsh（已裁决）；CommandRunner 名称（已勘误）；bug-ledger 迁移是 studio-read-faces 的硬前置。
