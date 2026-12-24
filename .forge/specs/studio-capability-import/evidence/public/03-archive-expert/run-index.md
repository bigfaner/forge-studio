# 视觉走查场景

## import-public-archive-expert（窗口 1180x820）
- 1. 点击 侧栏入口
- 2. 等待 侧栏切页收敛
- 3. 点击 页头「导入」按钮
- 4. 等待 导入对话框入场收敛
- 5. 状态注入 键入公网地址
- 6. 等待 预览锚点出现
- 7. 状态断言
- 8. 截图 public-archive-dialog
- 9. 状态断言
- 10. 截图 public-archive-preview
- 11. 点击 确认导入（真实公网 ImportRequest::system 生产路径）
- 12. 等待 导入终态收敛：busy 清
- 13. 状态断言
- 14. 滚动 左侧条目列表
- 15. 滚动 左侧条目列表
- 16. 等待 导入完成：读面含新条目、toast 出现
- 17. 状态断言
- 18. 状态断言
- 19. 截图 public-archive-toast
- 20. 截图 public-archive-list

