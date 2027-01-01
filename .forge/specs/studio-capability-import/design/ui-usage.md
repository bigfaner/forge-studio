# ui-usage：Studio 导入对话框 · UI 档位使用方式

```yaml
spec: studio-capability-import
tier: ui
基准: crates/forge-ui/src/skills_page.rs（open_install_dialog / open_delete_dialog，L965–1221）、
  crates/forge-ui/src/common/widgets/dialog.rs（dialog_footer_buttons）、
  crates/forge-ui/src/skills_page.rs L2059–2077（页头按钮行）
组件库: gpui-kit（源码 Z:\project\github\gpui-kit\crates\component\src；站点 gpui-kit.com/zh-CN/component）
  ——各部位对位见 §0；forge-ui common/widgets 已有的薄包装优先于直调 gpui-kit
总规范: .forge/specs/forge-studio/design/ui-design.md（组件不出清单、状态词汇、反馈时长分级）
口径来源: spec.md 方案节与评审裁决（三段切换、专家页两段、派生名警告不阻断、零落盘、错误按类报）
```

本文是导入对话框的实现检验标准：实现者只凭本文 + 总规范即可完成并逐位走查。全部控件对位 gpui-kit 既有组件或 forge-ui 既有薄包装，不自造同语义控件。

---

## 0. 组件选型与对位表（先核销，后新增）

| 部位 | 组件 | 来源路径 | 用法要点 |
|---|---|---|---|
| 对话框骨架 | `Dialog`（经 `window.open_dialog` 包装层） | gpui-kit `component/src/dialog/mod.rs` + `title.rs` + `footer.rs`；forge-ui 包装 `crates/forge-ui/src/common/widgets/dialog.rs` | `.w(px(560.))`、`.title("导入技能"/"导入专家")`；forge-ui 的 `open_dialog` 即 gpui-kit Dialog 的窗口级入口，`dialog_footer_buttons` 是对 `DialogFooter` 的薄包装（dialog.rs L8–34），按钮行直接复用该包装 |
| 底部按钮行 | `widgets::dialog_footer_buttons`（薄包装 `DialogFooter`） | `crates/forge-ui/src/common/widgets/dialog.rs` | 取消走 Cancel 动作链、确认后 `close_dialog`，语义与安装/删除对话框逐位一致 |
| 来源三段切换 | `TabBar.segmented()` + `Tab`（经 `widgets::segmented` 薄包装） | gpui-kit `component/src/tab/tab.rs`（`TabVariant::Segmented`，`Tab::segmented()` L674）+ `tab/tab_bar.rs`；包装 `crates/forge-ui/src/common/widgets/section.rs` L96–112 | `segmented("import-source", &["URL", "文件", "文件夹"], selected, on_click)`；专家页传两段数组——**删段而非禁用段** |
| URL 输入 | `Input`（经 `InputGroup` 组装） | gpui-kit `component/src/input/mod.rs`、`input/group.rs`（`InputGroup::input` / `.invalid()`） | 单行、占满宽度；placeholder 见 §3.1；解析失败可置 `.invalid(true)` |
| 选择文件/文件夹按钮 | `Button`（small） | gpui-kit `component/src/button/mod.rs` | 点击内调 `App::prompt_for_paths(PathPromptOptions)`（gpui 0.3 自带，非 UI 组件） |
| 已选路径回显 | `Attachment`（text 形态） | gpui-kit `component/src/attachment.rs`（`AttachmentContent::title/description`、`on_remove`、`tooltip`） | title=截断路径，`tooltip`=完整路径，`on_remove`=清除；不用裸 label 自拼删除叉 |
| 解析预览 | `DescriptionList`（horizontal） | gpui-kit `component/src/description_list.rs`（`DescriptionList::new().horizontal().item(label, value)`） | 两项：名称 / 来源形态；值列 mono；forge-ui `widgets::kv_row`（section.rs L116）为同语义备选，若与 DescriptionList 样式二选一时取 DescriptionList（信息对是本组件的正式形态） |
| 名称警告 | `Alert` warning 变体（经 `widgets::warning_alert` 薄包装） | gpui-kit `component/src/alert.rs`（`Alert::warning`）；包装 `crates/forge-ui/src/common/widgets/alert.rs` L9–19 | 不阻断确认 |
| 失败错误行 | `Alert` error 变体（经 `widgets::danger_alert` 薄包装） | gpui-kit `component/src/alert.rs`（`Alert::error`）；包装 alert.rs L22–31 | 原位刷新，不叠条 |
| 成功/失败 toast | `Notification` | gpui-kit `component/src/notification.rs`；经 `window.push_notification(Notification::success/error)` | 与 skills_page.rs L1288–1299 同口径 |
| busy | `Spinner` + 按钮 `.disabled(true)` | gpui-kit `component/src/spinner.rs` | 预览骨架行内嵌 Spinner；确认按钮 busy 时 disabled（gpui-kit Button 无自带 loading 态依赖时用 disabled 即可） |

自建件核销：**无**。三个来源段、预览、警告、错误、toast、busy 全部有 gpui-kit 对位或 forge-ui 薄包装；唯一经手的新代码是组件装配与状态机，不是新控件。

---

## 1. 入口按钮

- 位置：技能页页头右区，**搜索框（170px）与「＋ 新建技能」之间新增一枚「导入」按钮**，顺序为：搜索框 → 「导入」→「＋ 新建技能」；专家团页同构（搜索框 → 「导入」→「＋ 新建专家」）。
- 形态：`Button::small()`（非 primary，中性次级动作，主动作让给「＋ 新建」）；label 固定「导入」，不带图标、不带括号计数。
- 禁用：`busy || editing` 时 disabled，与「＋ 新建技能」同一表达式（skills_page.rs L2071 同口径）。
- 点击：打开本对话框，默认落在 **URL 段**，URL 输入框自动聚焦。

---

## 2. 对话框结构

```text
Dialog（560px）
  title：导入技能（专家页：导入专家）
  body（p_4，gap_2，纵向）：
    ① TabBar.segmented：[ URL | 文件 | 文件夹 ]   ← 专家页 [ URL | 文件 ]
    ② 来源输入区（随段切换，见 §3）
    ③ DescriptionList 预览（见 §4）
    ④ Alert 警告/错误行（见 §4、§5）
  footer（dialog_footer_buttons）：[取消] [确认]   ← primary；busy 时 disabled
```

- 各段输入各自保留，切回原段时输入与预览原样恢复；只在当前段内修改来源时重置该段预览。三段状态各自独立持有（url: String、file: Option<PathBuf>、dir: Option<PathBuf>），专家页无 dir。
- 专家页隐藏「文件夹」段 = `segmented` 只传两枚 options，**不是渲染三枚再禁用第三枚**；技能页恒三段。
- 关闭路径：取消按钮 / Esc / ✕ 均关框不落盘；已输入内容随框销毁（失败保留语义只存在于不关框的失败态，见 §5）；busy 时 Esc / ✕ 与取消同样无效，框不关（见 §5 S5）。

---

## 3. 各段输入区

### 3.1 URL 段

- `InputGroup` 内嵌单行 `Input`，占满宽度；placeholder：`Git 仓库地址、压缩包下载链接，或仓库内子目录路径`。
- 输入非空即触发解析预览（§4），无需点「解析」按钮——预览随输入实时更新，解析失败时预览区改为错误行并给 Input `.invalid(true)`。
- 提示行（12px muted，输入框下方常驻）：`技能取子目录名 / 压缩包顶层目录名；专家取其中唯一的 .md 文件名`（专家页文案换成专家口径）。

### 3.2 文件段（两页同构）

- 一枚「选择文件…」`Button`（small，中性）+ 下方 `Attachment` 路径回显。
- 点击经 `prompt_for_paths`（单选，文件过滤器提示 zip / tar / tar.gz / tgz / md）。
- 回显：`AttachmentContent::title` = **中段截断**路径（超宽保留首尾，`~/…/last.tar.gz` 式：前段 + `…` + 文件名），`tooltip` = 完整路径，`on_remove` = 清空选择与预览。

### 3.3 文件夹段（仅技能页）

- 同文件段形态：「选择文件夹…」按钮 + `Attachment` 回显 + `on_remove` 清除；`prompt_for_paths` 目录模式。
- 回显只显示末段（如 `D:\work\my-skill` → title 显示 `…\my-skill`，tooltip 给全路径）；本地来源不记本机绝对路径（spec 裁决），预览与来源记录只用 `local:<名>`。

---

## 4. 解析预览区

来源非空时渲染 `DescriptionList`（horizontal），两项：

```text
名称    my-skill            ← 值列 mono；派生名（URL/压缩包/文件夹=目录名或 .md 去扩展名）
来源形态 Git 仓库 · 子目录     ← 取值：Git 仓库 | Git 仓库 · 子目录 | 压缩包链接 | 本地压缩包 | 本地 Markdown | 本地文件夹
```

- 名称暂不可派生（输入不完整/前缀不明）时不渲染预览，不渲染占位假名。
- **派生名不合法警告**（合法字符集 = 小写字母、数字、连字符）：预览区下方 `widgets::warning_alert("import-name-warning", 文案)`，文案：

  > 名称 `{name}` 不在合法字符集内（小写字母、数字、连字符）；仍可导入，但安装到 Agent 时会被拒绝。建议现在更换来源或指定名称合法的子目录；或导入后删除重建。

- **同名条目警告**：预览名在磁盘已有同名自定义条目时，预览区下方 warning_alert（id {id}-overwrite-warning），文案：已存在同名条目「{name}」，继续导入将覆盖它，现有编辑内容会丢失；如需保留请先取消并另存。；内置名不走此警告，确认后仍以重名拒绝
- **警告不阻断**：两种警告下「确认」按钮都保持可点（评审裁决：派生名不合法允许导入；用户裁决 2026-12-24：同名可覆盖）。除此之外的所有失败都是阻断。

---

## 5. 状态清单（实现与走查的主表）

| # | 状态 | 进入条件 | 可见元素 | 可操作项 |
|---|---|---|---|---|
| S1 | 空（URL 段默认） | 打开对话框 | 标题、segmented TabBar（三/两段）、Input（聚焦）、提示行、[取消][导入 disabled] | 输入 URL、切段、取消 |
| S2 | 已输入未解析完 | URL 非空，预览未返回 | 同 S1 + 预览区骨架行（`Spinner`） | 同 S1 |
| S3 | 预览 | 来源解析成功 | DescriptionList 预览（名称/来源形态）、无警告时 [确认] 可点 | 导入、改输入、切段、取消 |
| S4 | 名称警告 | 预览名不合法 | S3 + `warning_alert`（§4 文案）；[确认] 仍可点 | 同 S3 |
| S5 | busy | 点击「确认」后 | 全部输入控件 disabled、TabBar 不可切、[确认] disabled、[取消] disabled（导入不可中断，不撒谎给出口）；Spinner 旁加一行状态文字「正在导入…」（同步管道不暴露阶段，不写下载/解压/校验分段）；对话框不关闭，Esc / ✕ 与取消同样无效 | 无（等待结果）。等待有界：上限 10 MiB / 512 文件，超出即中止；不设超时机制 |
| S6 | 成功 | 导入完成 | 对话框关闭；页面 `Notification::success` toast（§6 文案）；列表自动重扫并含新条目 | — |
| S7 | 失败 | 导入报错 | 对话框**不关闭**；正文底部 `danger_alert` 错误行（§6 文案表）；已输入内容**原样保留**供修正；[确认] 恢复可点 | 修正输入后再次导入、取消 |

- S2 骨架仅在远端 URL 需要 5s+ 时可见（反馈时长分级，<2s 直接出结果）；本地文件/文件夹解析为同步快路径，无骨架态。
- S7 失败不额外弹 toast（错误在框内就地呈现）；重复失败错误行原位刷新，不叠多条。
- busy 判定与页面 `state.busy` 同源：对话框打开时页面 busy 则入口按钮已禁用（§1），框内再兜底一道。

---

## 6. 文案表

### 成功

| 页面 | toast |
|---|---|
| 技能页 | `已导入技能 {name}` |
| 专家页 | `已导入专家 {name}` |

### 错误（danger_alert，错误类 → 文案）

| 错误类 | 文案 |
|---|---|
| 地址不合法 | `地址不合法：请输入 Git 仓库地址或 zip / tar / tar.gz / tgz 下载链接` |
| 不可达 | `来源不可达：无法连接 {host}，请检查网络或地址` |
| 不是 Git 仓库 | `该地址不是 Git 仓库，或不是有效的压缩包链接` |
| 子目录不存在 | `仓库内不存在子目录 {path}` |
| 子目录 .md 不唯一（专家页） | `子目录 {path} 内有多个 .md，无法确定专家档案；请指定只含一个 .md 的子目录，或直指该 .md 的地址` |
| 本地路径不存在或不可读 | `本地路径不存在或不可读取：{显示名}` |
| 不是技能/专家结构 | `来源不是有效的技能结构（缺 SKILL.md）` / `来源不是有效的专家档案（未找到 .md）`（按页面取一） |
| 来源含多个条目 | `来源包含多个条目，一次只能导入一个` |
| 重名 | `已存在同名条目「{name}」（内置或自定义），请更换来源或先删除旧条目` |
| 超出上限 | `来源超出大小或文件数上限，已中止导入` |
| 压缩包不安全 | `压缩包包含不安全的路径或链接，已拒绝导入` |
| 名称不合法（拦截级） | `名称不合法：{name}；合法字符为小写字母、数字、连字符`（仅模块层 fail-closed 拦截时出现，正常派生名走 §4 警告） |

- 文案统一 12px，danger_alert 单条；错误中的 `{name}` / `{path}` / `{host}` 用 mono 内联。
- 全部失败零落盘，错误行下方不追加「已清理临时文件」类噪音文案。

---

## 7. 走查核对表

| 核对点 | 判据 |
|---|---|
| 入口按钮 | 两页页头「导入」位于搜索框与「＋ 新建」之间，small 中性；busy/editing 时 disabled |
| 对话框骨架 | Dialog 560px、标题「导入技能/导入专家」、footer 用 `dialog_footer_buttons` [取消][确认]，逐位对齐安装对话框 |
| 段切换 | `widgets::segmented`（TabBar.segmented）：技能页三段、专家页两段（非禁用第三段）；切段再切回，输入与预览恢复 |
| URL 段 | InputGroup + Input，placeholder 与提示行按 §3.1；输入即出预览 |
| 文件/文件夹段 | Button + prompt_for_paths；Attachment 回显中段截断 + tooltip 全路径 + on_remove 清除 |
| 预览区 | DescriptionList 名称（mono）+ 来源形态；派生名不合法出 warning_alert 且「确认」仍可点 |
| busy | 点导入后全控件 disabled、Spinner 旁状态文字「正在导入…」、Esc/✕/取消均无效、框不关；成功 Notification::success + 列表重扫含新条目 |
| 失败 | 框不关、danger_alert 按 §6 表文案、已输入内容保留、可直接改后重导 |
| 零落盘 | 任何失败后重扫列表无新条目、manifest 无 sources 新增 |
| 专家页来源记录 | 本地来源预览与落盘均为 `local:<名>`，界面任何位置不显示本机绝对路径（Attachment tooltip 除外） |
| 组件零自造 | 全部控件对位 §0 表；若实现期发现对位不成立，先回报裁决再动，不悄悄换自建件 |
