# 领域内核的公开 API 必须自洽

```yaml
date: 2026-12-16
status: 已裁决
scope: forge-agents、forge-spec、forge-task、forge-dispatch 的公开面
```

## 背景

界面（forge-ui）要进程内调用安装内核 `forge_agents::install::run`，但 `InstallRequest.runner` 的类型是 forge-infra 的 `CommandRunner`。调用方为了填这个字段，要么自己实现执行器，要么依赖 forge-infra——两条都违背「界面只依赖业务域公开 API」。进一步看，这是领域内核公开面的通病风险：内核依赖机制层是对的，但公开签名把机制层类型一并露给了调用方。

## 决策

领域内核的公开 API 自洽：调用方只依赖该内核 crate 就能完成调用。

- 公开函数与公开结构的签名不出现机制层类型（不直接引用 `forge_infra::` 路径类型）；确需暴露的能力经本 crate 门面再导出，以本 crate 的名字出现。
- 生产路径提供自洽的构造函数（如 `InstallRequest::system(...)`），调用方不自行装配执行器、时钟、环境探针。
- 测试注入缝可以暴露机制类型（替身只经构造参数注入），但它是注入路径，不是生产路径。

## 理由

- 调用方不该为了调一个业务函数去认识机制层；否则依赖方向虽然单向，调用面却穿透了两层。
- 机制层类型换实现（执行器、探针）时，自洽的 API 只改内核内部；泄漏的 API 要改所有调用方。
- 与既有纪律一致：lint 已要求 forge-agents 公开函数首参为 `Agent`/`&AgentDefinition`，本决策是同一精神在签名其余部分上的延伸。

## 影响

- 由 lint 机械守住：领域内核的 `pub fn` 与 `pub struct` 字段签名禁直接引用 `forge_infra::` 类型（规则与正反用例另行提交，改动受保护文件须经用户批准）。
- 存量泄漏以 lint 结果为准，按结果另立清偿 spec；`InstallRequest` 的修复随 Studio 骨架 spec 落地（`InstallRequest::system` + 门面再导出）。
- `architecture.md` 的分层表补一句：依赖向下允许，公开签名向下泄漏不允许。
