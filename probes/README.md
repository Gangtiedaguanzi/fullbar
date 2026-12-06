# 数据探测脚本（只读）

开发用的一次性脚本：确认四个平台在本机留下了哪些用量数据、格式是什么、读一遍要多大开销。App 本身不依赖它们。

| 脚本 | 读什么 | 绝不读 |
|---|---|---|
| `probe_codex.py` | `$CODEX_HOME`（默认 `~/.codex`）下 `sessions/`、`archived_sessions/` 的 `rollout-*.jsonl`：只解析 `session_meta`（会话 id）、`turn_context`（模型）、`token_count`（token、额度快照） | `auth.json`、`state_5.sqlite`、`session_index.jsonl`、对话 / 工具 / 推理内容 |
| `probe_claude.py` | `~/.claude/projects/**/*.jsonl` 里 assistant 行的 `message.usage`、`message.model`、`message.id`、`requestId`、时间 | `.credentials.json`、`~/.claude.json`、对话内容 |
| `probe_antigravity.py` | `~/.gemini/antigravity{,-cli}/brain/*/.system_generated/logs/transcript.jsonl` 的 token 字段；`conversation_summaries.db` 只查列名和行数 | 登录文件、`%APPDATA%\Antigravity`、进程命令行、标题 / 预览 / 正文 |
| `probe_deepseek.py` | `~/.dsh/storages/session_projcache/sessions/*.json` 的 token 累计 | `.credentials.yaml`、zstd 会话正文、环境变量的值 |
| `probe_deepseek_sessions.py` | `~/.dsh/sessions/**/session.v4.jsonl.zstd` 流式解压后的键名、类型、计数、token 数、时间、模型名（需 `uv pip install zstandard`） | 字符串字段的值（正文）、`.credentials.yaml` |

共同规则（见 `_common.py`）：

- 不联网，不写被探测的目录；按文件名拦截凭据类文件（只看是否存在）。
- 进程进入 Windows 后台模式（CPU / 磁盘低优先级），读盘限速 20 MB/s，有总量和时长上限。
- 打开文件时允许原程序同时写、改名、删除（不挡 Codex 归档）。
- 报告写到 `probes/reports/`（已 gitignore，含本机真实数字，不入库）；路径里的用户目录写成 `~`，键名里的邮箱 / id / 日期会被折叠。

运行（在仓库根目录）：

```powershell
uv venv probes\.venv --python 3.12
probes\.venv\Scripts\python.exe -I probes\probe_codex.py
```
