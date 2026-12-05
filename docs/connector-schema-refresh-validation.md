# 连接器 Schema 刷新与真实 CodeBuddy 验收

本文记录 2026-12-05 发布前本机验收。原始 schema、连接器调用、随机预期及保全清单本机私有存档，不随源码公开。

## 定位与恢复

连接器 `agent_execute` 曾在请求到达安装版 Broker 前返回 `INVALID_ARGUMENT`，顶层 `oneOf` 同时匹配多个分支。

当时安装版正式 `/mcp` 已公布 `start / continue / cancel / resume_pending` 四个互斥对象分支，各有固定 `action`、各自必填字段及 `additionalProperties=false`，Start 还要求 `taskRole/providerId`。项目现有 Ajv 验证每个合法动作恰好匹配一个分支，缺少路由字段、未知动作、跨动作参数和未知 Start 字段均被拒绝。

旧活动上下文导入的签名却包含 `unknown` 与宽泛对象两个分支，业务描述也缺少角色路由字段及相关指导。不能据此修改当前已经正确的应用 schema，更没有证据支持删除 `not/pattern` 或放宽运行时校验。

关闭后恢复连接器启用没有更新旧活动上下文的目录。用户随后同步 Cloudflare MCP Portal 工具目录并刷新 ChatGPT 连接，新加载的独立上下文取得正确四分支。无副作用探测经真实连接器到达应用，返回预期的 `WORK_NOT_FOUND`、`requestAccepted=false`、`providerInvoked=false` 和 `not_dispatched`。

父活动上下文当时仍缓存旧定义，不能用它继续报错推断外部同步失败。恢复方式是同步目录与重新加载上下文，没有修改产品源码、工具契约、认证、地址、端口、角色路由或模型默认值，也没有为此重新编译或替换应用。旧活动上下文仍需重新加载工具定义；最终验收使用已加载新目录的上下文。

Cloudflare 对 Portal 目录同步、上游认证和客户端会话作了区分；OpenAI 建议元数据变更后刷新连接并重跑受影响的验收。参见 [Cloudflare MCP portals](https://developers.cloudflare.com/cloudflare-one/access-controls/ai-controls/mcp-portals/) 与 [OpenAI Refresh metadata](https://developers.openai.com/plugins/deploy/connect-chatgpt#refresh-metadata)。文档说明不替代以下实际调用证据。

## 真实连接器任务验收

所有任务派发、观察、结果读取和 Work 完成都通过 Serena MCP 连接器执行，没有用本机 HTTP 或 CLI 代替模型任务。先确认用户原有 `review→codebuddy` 路由和 `hy4std/high` 配置，验收期间不修改配置。

| 场景 | 结果 |
| --- | --- |
| Fresh | 调用读取工具返回专属文件中的随机文本，与主会话独立预期完全一致；completed、CodeBuddy、requested/effective 均为 `hy4std/high` |
| Continue | 不再调用工具，从前轮上下文取文本后缀并计算乘法，结果完全一致；completed、CodeBuddy、requested/effective 均为 `hy4std/high` |

使用实际登记的项目 Workspace，未切换工作区或修改已有项目文件。验收文本不含用户项目内容，模型执行者未读独立 expectedToken；主会话在执行后校验输出，再按原 SHA-256 确认并删除该专属文件。

两次均无错误且结果完整，Work 已完成并接受两个执行。活动 metadata 确认 Fresh 有 1 次 read、Continue 无工具活动。两条新 Runtime 均 terminated 且终止证据 complete，Workspace Claim 为 0。

## 保全

验收前使用 SQLite backup API 保存两个独立一致性快照、原配置和当前可执行文件，保留在本机 `%LOCALAPPDATA%\Serena Desktop\backups\<本次备份目录>`。

Agent schema 为 v15、14 张业务表。完整逐字段核对确认全部旧行保留；新增两条执行、一条 Work 及各自的私有状态、Runtime Attempt、活动和链接，均按身份核对归属。两个新 Runtime 仅属于这两次 CodeBuddy 验收，其他表不变。

应用配置的原始字节与 JSON 语义均完全一致，`hy4std/high` 及所有其他角色、Provider 配置保留。远程访问逻辑数据完全一致，两库 quick_check 为 ok、外键违规为 0、schema 版本与备份一致，均纳入成功断言。应用可执行文件和连接器启用状态保持原样。

## 独立核对与边界

本轮没有修改 MCP 产品源码。独立子 Agent 只读核对诊断辅助脚本、真实连接器回执、独立随机预期、记录归属、完整性断言、配置字节及最终报告，无阻塞发现。

结论仅覆盖已加载新目录的连接器上下文，不能宣称旧活动上下文已热更新，也不能将本次 CodeBuddy 两条任务的成功扩展为全部模型、客户端或未来发布产物均已验收。此处不公开本机工作区路径、任务身份、进程身份或私有原始记录。
