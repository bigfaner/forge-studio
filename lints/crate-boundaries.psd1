# crate 依赖边界规则
# 命名：crate 名 → 允许依赖的内部 crate。未列出的内部依赖即违规。
# 外部库：依赖名前缀 → 禁止出现它的 crate（前缀匹配，rmcp 同时命中 rmcp 与 rmcp-macros）。
# tokio 只属于 forge-mcp；clap 只属于 forge-cli。

@{
    internalAllowed = @{
        'forge-cli'    = @('forge-mcp', 'forge-spec', 'forge-infra', 'forge-db')
        'forge-mcp'    = @('forge-spec', 'forge-infra', 'forge-db')
        'forge-spec'   = @('forge-infra', 'forge-db')
        'forge-infra'  = @()
        'forge-db'     = @()
    }
    externalForbidden = @{
        'rmcp'     = @('forge-db', 'forge-infra', 'forge-spec', 'forge-cli')
        'rusqlite' = @('forge-infra', 'forge-mcp', 'forge-cli')
        'tokio'    = @('forge-db', 'forge-infra', 'forge-spec', 'forge-cli')
        'clap'     = @('forge-db', 'forge-infra', 'forge-spec', 'forge-mcp')
    }
}
