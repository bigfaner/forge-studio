# 视觉走查场景

## import-public-git-subdir（窗口 1180x820）
- 1. 状态注入 预置 git 公网直连定向配置（隔离 HOME 内 .gitconfig）
- 2. 点击 侧栏入口
- 3. 等待 侧栏切页收敛
- 4. 点击 页头「导入」按钮
- 5. 等待 导入对话框入场收敛
- 6. 状态注入 键入公网地址
- 7. 等待 预览锚点出现
- 8. 状态断言
- 9. 截图 public-git-subdir-dialog
- 10. 状态断言
- 11. 截图 public-git-subdir-preview
- 12. 点击 确认导入（真实公网 ImportRequest::system 生产路径）
- 13. 等待 导入终态收敛：busy 清
- 14. 状态断言
- 15. 等待 导入完成：读面含新条目、toast 出现
- 16. 状态断言
- 17. 状态断言
- 18. 截图 public-git-subdir-toast
- 19. 截图 public-git-subdir-list

