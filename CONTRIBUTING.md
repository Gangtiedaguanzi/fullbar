# Contributing / 参与贡献

[Gangtiedaguanzi](https://github.com/Gangtiedaguanzi) 创建并维护满格 FullBar。欢迎提 issue 和 PR。较大的改动请先开 issue 说明场景，确认方向再动手。安全问题请按 [安全说明](SECURITY.md) 私下报告。

## 开发

```sh
npm ci
npm run dev          # 浏览器里看界面（示例数据，?state= 切换状态）
npx tauri dev        # 桌面版（需要 Rust 工具链）
npm test             # 前端测试
cargo test --locked --lib --manifest-path src-tauri/Cargo.toml
npm run audit:public # 隐私扫描
```

## 规则

1. **隐私**：只读各工具日志里的元数据，不读对话正文；测试、示例数据、截图里不能出现真实的项目名、路径、账号。
2. **授权边界**。只读其他工具的用量数据。区分界面显示、读取记录和额度授权。自动查询需单独征得同意并提供关闭入口，手动查询订阅需在提交前标明服务和密钥用途。
3. **轻量**：读取放后台低优先级线程，限速、增量，不做硬件探测。
4. **界面**：界面上只留标题、数字和必要状态词，解释放进悬停提示；动效只动 transform / opacity。
5. 新逻辑配测试。界面改动附使用示例数据的深浅色截图或录屏，检查 [布局与换页](docs/dev/full-test.md)，并确认隐藏的提示不会留在辅助功能树里。一个 PR 只做一件事。

## 提交

提交信息用英文祈使句（如 `Fix capsule drag on secondary display`），说明为什么改。
