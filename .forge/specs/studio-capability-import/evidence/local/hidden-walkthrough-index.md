# 视觉走查场景

## import-hidden-windows（窗口 1180x820）
- 1. 状态注入 预置含 FILE_ATTRIBUTE_HIDDEN 条目的技能文件夹夹具
- 2. 点击 侧栏入口
- 3. 等待 侧栏切页收敛
- 4. 状态断言
- 5. 状态注入 直调 run_import：含隐藏条目的本地技能文件夹
- 6. 等待 隐藏夹具导入完成：busy 清、列表含新条目
- 7. 状态断言
- 8. 截图 import-hidden-windows-skip

