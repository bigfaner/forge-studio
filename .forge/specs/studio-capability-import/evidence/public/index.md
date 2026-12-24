# 公网导入真机取证索引（3.1）

被测版本：worktree 检出 `eea3da3`（主检出取证期间被并发任务改动，证据自独立 worktree 取得，起点/终点 HEAD 一致）。
档位：`cargo test -p forge-ui --profile walkthrough --test visual_walkthrough -- --run`，`FORGE_VISUAL_ONLY` 点名单场景，`FORGE_VISUAL_SETTLE_SECS=180` 容纳公网 clone，隔离 `FORGE_VISUAL_PRESEEDED_HOME`（用后保留，落盘树可查）。
导入路径：对话框 URL 段 → 预览 → 确认 → `ImportRequest::system` 生产装配（HttpFetcher / SystemRunner 真实公网）。

## 三例

| # | 场景 | 页面 | 公网地址 | 预览（名称/形态） | 导入结果 | 截图 | 落盘树 |
|---|---|---|---|---|---|---|---|
| 1 | import-public-git-subdir | 技能 | `https://github.com/oil-oil/oil-ui/tree/main/skills/oil-ux` | oil-ux / Git 仓库 · 子目录 | 成功，toast「已导入」 | `01-git-subdir/`（dialog / preview / toast / list） | `capabilities/skills/oil-ux/`（SKILL.md、README.md、LICENSE） |
| 2 | import-public-git-repo | 技能 | `https://github.com/blader/humanizer` | humanizer / Git 仓库 | 成功 | `02-git-repo/`（同上四帧） | `capabilities/skills/humanizer/`（SKILL.md 等 13 文件） |
| 3 | import-public-archive-expert | 专家 | `https://gitlab.com/gitlab-examples/ruby-function/-/archive/master/ruby-function-master.zip` | ruby-function-master / 压缩包链接 | 成功；专家派生名取包内唯一 `.md` 文件名 `README` | `03-archive-expert/`（dialog / preview / toast / list） | `capabilities/experts/README.md` |

目录清单明细：`imported-tree-listing.md`；各场景运行回执 `*/run-index.md`。

## 形态覆盖（AC：Git 与压缩包各至少一例；技能专家各至少一例）

- Git 子目录（技能）＝例 1；Git 仓库根（技能）＝例 2；公网压缩包 zip（专家）＝例 3。
- 专家派生名规则实录：预览名取 URL 段（`ruby-function-master`），落盘名取包内 `.md` 文件名（`README`）——两者不一致属既定实现语义，截图序列完整记录。

## 环境与变通（如实申报）

- git clone 定向：本机 DNS 对 github.com 返回不可达端点（默认 clone 恒 21s 超时，指纹见 003 轮失败回执）。走查隔离 HOME 内写入 `http.curloptResolve = github.com:443:140.82.112.3`——**非 insteadOf 重定向**，clone 仍走真实公网 TLS 至 github.com（场景源码 `git_network_fixture` 注释同步申报）。
- 专家压缩包样本因同因弃 github.com 下载，换 GitLab 公网直链（归档全树恰一个 `.md`，浅克隆+解包核实）。
- 复跑命令（FORGE_VISUAL_ONLY 换场景名）：
  `FORGE_VISUAL_ONLY=import-public-git-subdir cargo test -p forge-ui --profile walkthrough --test visual_walkthrough -- --run`

## 观察项（非本任务范围，未修）

- 专家页导入成功后，列表滚动至底部仍未见 `expert-toggle-README` 锚点（读面 `catalog::experts()` 与落盘树均含该条目，toast 在场）——技能页同路径锚点正常；疑与专家列表渲染/挂载相关，建议登台账复核。
- git 下载对 github.com 的 DNS 解析污染是本机环境问题，其他机器复跑无需 curloptResolve 定向。
