# Studio Roadmap 透视与里程碑视图

档位：ui / internal-api / function（任务档位须为其子集；function 档的纯函数正本在 studio-shell-common，本 spec 不单独建 function AC）

落地手册：[design/ui-usage.md](design/ui-usage.md)；公共层见 [studio-shell-common/design/ui-usage.md](../studio-shell-common/design/ui-usage.md) §0（翻译层）、§4（左树）、§5（连线画布与悬浮高亮）、§3.3–3.4（修订记录卡、节点弹窗）与 [components.md](../studio-shell-common/design/components.md)；契约：[../forge-studio/design/project-management.md](../forge-studio/design/project-management.md)。

## Goals

1. G1 Roadmap 透视页
   - AC: 按下方「区块清单」逐行验收：每行有一张 1600 宽走查截图且与原型一致（ui）
   - AC: 两栏 224 / 1fr（左树复用 shell-common）；页头 `.seg` 切换 Roadmap + 标题 + 状态 pill + 「N 产品 AC · N 里程碑 · N Spec · N 任务」（ui）
   - AC: 四列（Roadmap / Milestone / Spec / Task）网格 `minmax(190px,1fr)` 列距 28，列头带计数；节点卡用 shell-common `NodeCard`（头 + caret + AC 行，caret 折叠下属区）（ui）
   - AC: 连线用 shell-common `WireCanvas`：产品 AC 行 → 模块 AC 行 → Spec 卡、Spec AC 行 → 任务卡；模块 AC 字段读面落地前走「产品 AC 行 → 里程碑卡 → Spec 卡」降级路径，两条路径各有截图（ui）
   - AC: 悬浮高亮由 shell-common `highlight` 纯函数驱动（上游染色 / 下游蓝 / 兄弟仅悬浮子节点 / 亲缘只向上 / dim .22），本页只接 state 与重绘（ui）
   - AC: 数据经读模型 roadmap_xray / milestone_view（read-faces api-usage §4）一次调用；落地前过渡为 forge-spec 内核读面 get_roadmap + query_roadmap_achievement、里程碑与模块 AC（query_milestone 的 ac_json）、list_specs、list_tasks；模块 AC 字段开工前真机核销（internal-api）
   - AC: 模块 AC 字段落地后的增强 AC（后置）：「模块 AC 行 → Spec 卡」连线与模块 AC 行文案按原型渲染（ui）
   - AC: 节点列窗口：四列节点默认渲染前 20 个，超出「展开更多」逐批放量；首帧渲染节点数与项目规模无关（ui）
2. G2 里程碑视图
   - AC: 四张卡：页头卡（标题、备注、迷你进度条、n/m AC、状态 pill）、「承接的 Roadmap AC」行列表、「AC ↔ Spec」两列连线（`1.15fr / 0.95fr`，列距 56）、「相关 Bug」（有则显示），再接「修订记录」卡（shell-common §3.3）（ui）
   - AC: 数据经读模型 milestone_view（api-usage §4.2）一次调用；落地前过渡为 query_milestone、list_specs 按里程碑筛选、list_bugs 按 Spec 过滤（internal-api）
3. G3 节点摘要弹窗
   - AC: shell-common `DetailDialog(stacked)` 690 单列，五类节点字段见手册 §3；里程碑 / Spec / Spec AC 带「进入…」动作，点击发 `NavTarget`（ui）
4. G4 走查
   - AC: release 构建 1600 宽截图覆盖区块清单全部行；夹具经生产写径构造（shell-common G8），页面经真实读面装配；偏差项记录并修复后复验（ui）

## 区块清单（验收逐行打勾，每行一张截图）

| 区块 | 手册节 | 截图场景 |
|---|---|---|
| 透视四列全展开 | §1 | xray-grid |
| 透视连线悬浮态（产品 AC / 模块 AC / 任务 三种锚点） | §1 | xray-hover-* |
| 透视降级连线（无模块 AC 的里程碑） | §1 | xray-degraded |
| 节点摘要弹窗（产品 AC / 模块 AC / 里程碑 / Spec / Spec AC） | §3 | xray-dialog-* |
| 里程碑页头卡 / 承接 Roadmap AC / AC ↔ Spec / 相关 Bug | §2 | milestone-* |
| 修订记录卡 | §4 | xray-history |
