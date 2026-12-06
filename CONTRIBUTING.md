# Contributing / 参与贡献

欢迎提 issue 和 PR。较大的改动请先开 issue 说明场景，确认方向再动手。

## 开发

```sh
npm ci
npm run dev          # 浏览器里看界面（示例数据，?state= 切换状态）
npx tauri dev        # 桌面版（需要 Rust 工具链）
npm test             # 前端测试
cargo test --lib --manifest-path src-tauri/Cargo.toml
npm run audit:public # 隐私扫描
```

## 规则

1. **隐私**：只读各工具日志里的元数据，不读对话正文；测试、示例数据、截图里不能出现真实的项目名、路径、账号。
2. **只读**：不修改任何 AI 工具的文件和配置；新的联网项必须在欢迎页单独列出，并且可以关掉。
3. **轻量**：读取放后台低优先级线程，限速、增量，不做硬件探测。
4. **界面**：界面上只留标题、数字和必要状态词，解释放进悬停提示；动效只动 transform / opacity。
5. 新逻辑配测试；界面改动附截图或录屏；一个 PR 只做一件事。

## 提交

提交信息用英文祈使句（如 `Fix capsule drag on secondary display`），说明为什么改。
