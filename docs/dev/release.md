# 发版流程

App 里的"检查更新"只认 **GitHub Releases 里已发布的版本**。只推代码、只打标签、Release 还是草稿，用户都检测不到更新。

## App 怎么查更新

- 用 Tauri 官方的更新插件（`tauri-plugin-updater`），读发版仓库 Release 里的 `latest.json`，地址写在 `src-tauri/tauri.conf.json` 的 `plugins.updater.endpoints`。
- `latest.json` 里的版本号比 App 自己的版本号新，才提示更新。
- 什么时候查：启动后 1 分钟查一次，之后每 12 小时一次（要在设置里开着"检查更新"）；设置页"版本"一行的"检查"按钮随时能查一次。开发版不自动查。
- 一次检查最多等 10 秒。连不上、超时、还没有 Release：自动检查不出声；手动检查显示"暂时无法检查"。
- 下载的安装包用 App 里内置的公钥验签名（`plugins.updater.pubkey`），签名不对就不装。所以不需要另外附 SHA256。

## 发一个新版本

1. **改版本号**，三处保持一致：
   - `package.json` 的 `version`
   - `src-tauri/Cargo.toml` 的 `version`
   - `src-tauri/tauri.conf.json` 的 `version`

   改完运行一次 `cargo check --manifest-path src-tauri/Cargo.toml`，让 `Cargo.lock` 跟上（CI 用 `--locked`，不跟上会失败），再 `npm install --package-lock-only` 更新 `package-lock.json`。
2. **跑检查**：`npm test`、`cargo test --lib --manifest-path src-tauri/Cargo.toml`、`npm run audit:public`。
3. **提交并推送**到发版仓库的 `main`。
4. **打标签并推送**，标签是 `v` 加版本号，要和第 1 步的版本号一致：

   ```sh
   git tag v0.2.1
   git push origin v0.2.1
   ```
5. **等 Actions 的 Release 跑完**（`.github/workflows/release.yml`，两个平台各一项）。它会建一个**草稿** Release，里面有：
   - `FullBar_<版本>_x64-setup.exe`（Windows 安装程序）
   - `FullBar_<版本>_universal.dmg`（macOS）
   - `latest.json` 和各平台的更新包、签名文件（`.sig`）
6. 工作流还会在临时 Windows 环境静默安装并核对版本，在 Mac 挂载 DMG、复制应用、核对版本和双架构并检查应用签名。确认两端任务都成功。手动核对两份更新签名、清单、目标地址及安装文件的摘要。
7. **检查草稿**：三类文件都在；`latest.json` 里的版本号对；把安装包下载下来装一遍。
8. **点"Publish release"**。发布之后老版本才能查到更新。不要勾"pre-release"：`releases/latest` 不包含预发布版本。

## 注意

- **签名私钥**在发版仓库的 Actions Secrets 里，名字是 `TAURI_SIGNING_PRIVATE_KEY`（有密码的话再加 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`），必须和 `tauri.conf.json` 里的公钥是一对。没设时工作流照常打包，但不生成 `latest.json`，这一版就没法被自动更新发现。
- **私钥要另外备份**。丢了的话，已经装出去的版本再也验不过新包的签名，只能让用户手动重装。
- **发布后不要替换 Release 里的文件**。签名是按文件算的，换了文件，自动更新会验签失败。要改就发下一个版本。
- 只想要安装包、不发版：在 Actions 里手动运行 Release（`workflow_dispatch`），安装包在这次运行的 Artifacts 里，不建 Release。
- 本地打包见 README 的"开发"一节（要带 `--config src-tauri/tauri.no-updater.conf.json`）。
