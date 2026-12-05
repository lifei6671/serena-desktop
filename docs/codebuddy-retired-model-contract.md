# CodeBuddy 不可用当前模型导致目录契约错误的修复

本文记录 2026-12-05 发布前 Windows 本机快照。后续真实连接器 Fresh/Continue 验收见 [连接器刷新验收](connector-schema-refresh-validation.md)。原始协议、安装清单及任务回执本机私有存档。

## 根因与改动

CodeBuddy CLI 2.164.0 的 ACP `initialize` 和 `session/new` 均成功，但 `models.currentModelId` 与模型 select 的 `currentValue` 同为 `hy4-preview-f`，18 个可选模型及模型选项中却没有该模型。原实现要求当前模型仍在可选列表内，因此将整份有效目录映射为 `AGENT_PROVIDER_CONTRACT_ERROR`。

修复仅调整 CodeBuddy 私有 `SessionCatalog` 校验：两处当前值一致但已不可用的模型允许用于目录展示；模型身份冲突、空值、重复 ID、模式及推理选项仍严格校验。旧模型只显示为不可用，不能作为实际执行模型。显式选择仍必须属于 Provider 公布的列表，实际配置也会在发送 Prompt 前确认，不做静默替换。

修改集中在 `fresh.rs`、`fresh/tests.rs`、`provider/tests.rs`，没有改变数据库结构、角色路由、此前静默 I/O 或失败重试循环优化。

## 配置与数据保全

验收经用户授权使用 Hy4（`hy4std`）和 `high`；这是本次本机验收配置，不是发布版写入所有用户配置的默认值。旧模型选择只在用户同意后通过正常界面修改，其他角色和 Provider 配置保持原样。

安装前使用 SQLite backup API 保存两个数据库的独立一致性快照、原配置、旧程序及业务表校验摘要。备份仅保留在本机 `%LOCALAPPDATA%\Serena Desktop\backups\<本次备份目录>`。

基线为 v15、14 张业务表。验收后全部旧行逐字段保留，新增的两次模型任务及其 Work、私有状态、Runtime、活动和链接按身份单独核验。两个数据库 quick_check 均为 ok、外键违规为 0、版本与备份一致。远程访问逻辑数据完全相同，配置 JSON 仅变化获授权的模型字段，推理强度和其他设置保留。

## 安装前验证

- 两项新增回归通过，覆盖不可用当前模型的目录展示、禁止执行、显式有效模型切换和畸形目录。
- CodeBuddy 全模块：177 passed、0 failed、1 ignored，4 线程，33.44 秒。
- 显式运行真实受管生产目录 smoke：1 passed，1.72 秒；读取全部 18 个模型及对应真实推理档位，临时数据库没有新增 Execution、Claim 或 Runtime。
- fmt 与 Clippy `--all-targets --all-features -- -D warnings` 通过。

## 正式构建与真实界面

`npm run tauri -- build --no-bundle` 成功，包含前端嵌入。旧应用正常退出，临时关闭行为设置恢复为原配置字节后，原位替换并启动修复版；MCP 和 Serena 服务正常监听。

真实 Agent 管理页成功读取目录，旧模型显示为当前不可用，模型与推理下拉框可操作。随后通过正常界面保存授权的有效模型，页面、配置文件及正式 MCP Provider 查询均确认 `hy4std/high`。

任务结束后补拍截图时 Computer Use 连接返回 `Transport closed`，未将该错误当作界面证据。此前目录读取、下拉选择及保存结果已有真实截图与 accessibility 验证；任务和持久化结果通过正式 API 与只读数据核验确认。

## 实际任务链路

该阶段连接器因旧 schema 在请求到达应用前拒绝派发。确认 Work 尚无 Execution 后，保留同一请求键和 Work，改用安装版正式 loopback MCP `/mcp` 派发。该阶段的任务成功不能当作连接器入口已恢复，后者另行完成验收。

| 执行 | 任务结果 | 实际配置 |
| --- | --- | --- |
| Fresh | 使用读取工具返回专属验收文件中的随机文本，完全匹配；completed | `hy4std/high` |
| Continue | 不再读取文件，从前轮上下文取文本后缀并完成计算，结果完全匹配；completed | `hy4std/high` |

两次 requested profile 与 effective profile 完全一致，Provider 为 CodeBuddy，无错误，Work 接受两次执行。Fresh 有 1 次 read，Continue 没有工具调用。两个 CodeBuddy Runtime 均完整终止、Claim 为 0，没有残留 ACP 子进程。唯一新建的验收文本经创建记录与 SHA-256 核对后清理，已有项目文件未改动。

## 审阅与边界

三文件代码审查及后续安装、任务、保全脚本和文档证据的独立核对通过，无阻塞发现。该结论对应发布前本机快照，不等于所有 CodeBuddy 模型、所有 CLI 版本或各平台发布产物都已实测。发布版的 CI 构建结果应单独检查。
