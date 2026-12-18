# 贡献指南

## 提交信息规范

本仓库强制使用 [Conventional Commits](https://www.conventionalcommits.org/)。
`commit-msg` 钩子会拦截不合规的提交信息。

### 格式

```
<type>(<scope>): <subject>

<body>

<footer>
```

- **type**：必填，见下表
- **scope**：可选，用小写标识改动范围，如 `model`、`ui`、`gantt`、`nl-time`
- **subject**：必填，一句话说明改动，72 字符以内，不以句号结尾
- **body**：可选，说明「为什么改」而非「改了什么」，与标题空一行
- **footer**：可选，关联问题（如 `Refs: #12`）或标注破坏性变更（`BREAKING CHANGE:`）

### type 取值

| type | 用途 |
|------|------|
| `feat` | 新功能 |
| `fix` | 修复缺陷 |
| `docs` | 文档变更 |
| `style` | 代码格式调整（不影响逻辑） |
| `refactor` | 重构（既非新功能也非修复） |
| `perf` | 性能优化 |
| `test` | 测试相关 |
| `build` | 构建系统或依赖变更 |
| `ci` | CI 配置变更 |
| `chore` | 其他杂项 |
| `revert` | 回滚某次提交 |

### 示例

```
feat(gantt): 新增甘特图时间轴与今天红线

任务此前只有截止时间，无法表达跨度。新增 start_at 字段，
甘特图据此绘制条形图，子任务完成度作为进度百分比。
```

```
fix(model): 修复旧版数据迁移丢失优先级的问题

迁移时未读取 priority 字段，导致所有旧任务都变成高优先级。
```

### 破坏性变更

在 type 后加 `!` 或在 footer 写 `BREAKING CHANGE:`：

```
feat(model)!: 数据文件升级为 v2 结构
```

## 提交前检查

`pre-commit` 钩子会自动运行核心逻辑单元测试（仓库内的 `testkit/`）。
测试失败则提交被拒绝。紧急情况可用 `SKIP_TESTS=1 git commit` 跳过，
但需在提交说明中解释原因。

测试工程缺失时钩子会**直接拒绝提交**而不是静默跳过——门禁一旦可以悄悄失效，
它就等于不存在。

## 钩子启用

克隆后需执行一次：

```bash
git config core.hooksPath .githooks
```

## 分支策略

- `main`：始终可构建、测试全绿
- 功能开发在 `feat/<简述>` 分支进行，合并前需通过测试
