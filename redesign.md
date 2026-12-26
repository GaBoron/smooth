# Smooth 本地自定义功能记录（上游同步对照）

本文件记录基于上游仓库 [`fursonek/smooth`](https://github.com/fursonek/smooth)（当前基线提交 `54532c4`，v0.5.0）所做的本地适配与新增功能。

**同步上游原则**：
- 上游**尚未实现**的功能：继续保留本地提交（如 `git rebase origin/main`），并按需补齐上游新增的翻译键或接口变动。
- 上游**已经实现**的功能：优先采用上游方案，丢弃对应的本地提交，并清理不再需要的配置项或兼容代码。

---

## 改动总览

| # | 功能 | 提交 | 状态 | 核心涉及文件 |
| --- | --- | --- | --- | --- |
| 1 | 简体中文 i18n 与快捷指令本地化 | `e407cae` | 保留中 | `crates/core/src/zh.txt`, `i18n.rs`, `config.rs`, `quickadd.rs`, `crates/platform/src/util.rs`, `crates/shell/src/*` |
| 2 | Antigravity CLI 额度显示适配 | `3e390a5` | 保留中 | `crates/core/src/usage.rs`, `config.rs`, `crates/shell/src/jobs.rs`, `views/settings.rs`, `zh.txt`, `pl.txt` |
| 3 | 切换应用时自动隐藏同屏其他窗口 | `7501a3d` | 保留中 | `crates/core/src/config.rs`, `crates/shell/src/acts.rs`, `state.rs`, `views/settings.rs`, `zh.txt`, `pl.txt` |
| 4 | AI 额度面板 Codex 图标匹配增强 | `60d6592` | 保留中 | `crates/shell/src/views/widgets.rs` |
| 5 | 登录时优先启动并尽早接管任务栏 | `4adfe6d` + 本地适配 | 保留中 | `crates/shell/src/install.rs`, `main.rs`, `app.rs`, `crates/platform/src/taskbar.rs` |
| 6 | 任务栏悬停预览恢复与最小化窗口缩略图 | 上游 `075b74c` + 本地适配 | 保留中 | `crates/compose/src/thumbs.rs`, `crates/shell/src/app.rs`, `overlay.rs`, `views/widgets.rs` |

---

## 逐项明细与上游对照点

### 1. 简体中文 i18n 与快捷指令本地化（`e407cae`）

- **改动内容**：
  - 新增简体中文翻译表 `crates/core/src/zh.txt`（覆盖全部界面 `tr("...")` 词条）。
  - 将 `crates/core/src/i18n.rs` 从 `POLISH: AtomicBool` 重构为 `Locale { En, Pl, Zh }`，支持 `set_locale()` / `lang_code()`、中文日期格式（`long_date`、`short_date`、`year_month`）及中文量词（`plural` 新增 `zh` 参数）；`known()` 同时校验 `pl.txt` 与 `zh.txt`。
  - `crates/core/src/config.rs` 新增 `Lang::Zh`（配置值 `"zh"`），`crates/shell/src/views/settings.rs` 语言选择器新增「简体中文」。
  - `crates/platform/src/util.rs` 将 `SystemLook.polish` 改为 `SystemLook.locale`，自动识别 Windows 中文系统语言（`0x04` / `zh`）。
  - `crates/core/src/quickadd.rs` 与 `crates/shell/src/search.rs` 增加中文时间/星期/计时器关键词（`今天`/`明天`/`后天`、`周一`~`周日`、`小时`/`分钟`/`秒`、`计时`/`计时器`/`倒计时`）。
  - `crates/shell/src/render.rs` 支持 `--render <view> out.png zh`。
- **上游对照点**：
  - 若上游新增了 `zh` / 多语言枚举支持：直接跟随上游实现，丢弃本提交。
  - 若上游仍只有英/波兰语且新增了 UI 文案：rebase 后运行 `cargo test -p smooth-shell everything_has_a_translation`，按失败提示把缺失词条补进 `crates/core/src/zh.txt`。

---

### 2. Antigravity CLI 额度显示适配（`3e390a5`）

- **改动内容**：
  - `crates/core/src/usage.rs` 新增 `usage::antigravity(json, seen)`，解析 `agy usage --json` 输出中的模型组（`Gemini Models` → `Gemini · 5h` / `Gemini · 7d`，`Claude and GPT models` → `Claude / GPT · 5h` / `Claude / GPT · 7d`）及重置时间，附带单测 `reads_antigravity`。
  - `crates/shell/src/jobs.rs` 新增 `antigravity()`，后台静默调用 `%LOCALAPPDATA%\agy\bin\agy.exe usage --json`（`CREATE_NO_WINDOW`，成功缓存 5 分钟；开机网络/代理未就绪导致的瞬时失败仅短冷却 5 秒并避免并发堆积，存在上次有效值时保留旧值并在 60 秒后重试），接入 `limits()`；`crates/shell/src/app.rs` 在启动后若 Antigravity CLI 可用但尚未拉取到额度，自动按 15 秒间隔短重试最多 8 次。
  - `crates/core/src/config.rs` 新增 `[ai] antigravity = true`，`crates/shell/src/views/settings.rs`「设置 → AI 额度」新增 **Antigravity** 开关，并补齐中/波兰语翻译。
- **外部依赖**：
  - 需本机已安装并登录官方 Antigravity CLI（`%LOCALAPPDATA%\agy\bin\agy.exe`）。
- **上游对照点**：
  - 若上游原生接入了 Antigravity 额度源：跟随上游并移除本提交（注意核对 `config.toml` 中 `[ai]` 字段名是否一致）。

---

### 3. 切换应用时自动隐藏同屏其他窗口（`7501a3d`）

- **改动内容**：
  - `crates/core/src/config.rs` 新增 `[bar] hide_others = false`（附带 round-trip 单测断言）。
  - `crates/shell/src/views/settings.rs`「设置 → 工具栏 → 应用」新增 **切换应用时隐藏其他窗口** 开关，并补齐中/波兰语翻译。
  - `crates/shell/src/state.rs` 新增 `State::others_to_hide(id, target)` 及单测 `others_to_hide_keeps_same_app_and_other_screens`：仅返回**同一显示器**上、未最小化、且不属于目标应用/同进程的窗口。
  - `crates/shell/src/acts.rs` 在 `app()` 点击工具栏图标将窗口激活至前台后，若 `cfg.bar.hide_others` 为真，自动最小化上述其他窗口（点击当前前台单窗口最小化自身时不触发）。
- **上游对照点**：
  - 若上游在 `Bar` 设置中提供了同类单应用模式/自动最小化其他窗口选项：跟随上游并清理本地字段。

---

### 4. AI 额度面板 Codex 图标匹配增强（`60d6592`）

- **改动内容**：
  - `crates/shell/src/views/widgets.rs` 新增 `service_app()`：在原有按应用显示名（`a.name`）匹配的基础上，增加按 `AppID`（`a.id` 包含服务名，可命中 `OpenAI.Codex_2p2nqsd0c76g0!App`）匹配，并对 `Codex` 增加 `ChatGPT` 桌面应用名称回退。
- **上游对照点**：
  - 若上游改进了 AI 额度卡片的应用图标匹配逻辑或内置了服务图标：验证 Codex 图标正常显示后即可跟随上游。

---

### 5. 0 延迟高优先级计划任务开机自启（`4adfe6d`）

- **改动内容**：
  - `crates/shell/src/install.rs` 将 `autostart()` / `set_autostart()` 从仅读写 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 升级为优先注册 Windows 计划任务 `Smooth`：
    - `LogonTrigger`（0 延迟，绕过 Explorer 的 `StartupDelayInMSec`）
    - [计划任务优先级](https://learn.microsoft.com/en-us/windows/win32/taskschd/tasksettings-priority) 从普通级 4 调整为高于普通的 2。任务传入 `--logon`，完成首次接管后将进程和主线程调回普通级。
    - `DisallowStartIfOnBatteries = false`、`ExecutionTimeLimit = PT0S`、`RunLevel = LeastPrivilege`（免管理员权限）
  - 开启时自动清理旧的 `HKCU\...\Run\Smooth` 避免重复启动；注册计划任务失败时自动回退到 `HKCU\Run`；关闭自启或卸载时同时清理计划任务与注册表项。
  - 登录时启动守护进程、读取配置后，如果启用了替换任务栏，就在图形初始化期间异步保存并隐藏系统任务栏。Explorer 尚未创建任务栏时，等待创建通知或稍后重试。自启状态查询推迟到欢迎页或设置页。
  - 登录任务与 Explorer 的执行顺序由 Windows 调度。核对任务目标路径仍有效，并在实际登录时检查系统任务栏是否短暂出现。
- **上游对照点**：
  - 若上游改为计划任务或其他更快自启机制：验证开机速度后跟随上游，并手动检查系统计划任务 `Smooth` 与 `HKCU\...\Run\Smooth` 不重复残留。

---

### 6. 任务栏悬停预览

- 移植上游 [#477](https://github.com/fursonek/smooth/pull/477)。同一组窗口刷新时保留首次显示时间，显示设备重置后重建预览，合成提交持续失败时改用普通 DWM 缩略图。
- 本地适配让最小化窗口也请求 DWM 保存的最后一帧，包括“隐藏其他窗口”收起的应用。没有可用画面时保留图标或媒体封面。
- 保留鼠标悬停的防误触时间。打开预览和切换应用时，在同一次刷新中提交预览框和缩略图。DirectComposition 缩略图层按外框的锚点、时长和缓动曲线一起缩放、淡入和淡出。普通 DWM 兼容模式下直接显示缩略图。
- 同步包含 `075b74c` 的上游版本时，沿用上游的恢复逻辑，单独核对最小化窗口与普通窗口混排的预览。桌面测试会短暂显示测试窗口并检查预览区域的像素。

---

## 同步上游操作清单

```powershell
# 1. 拉取上游并查看新增提交
git fetch origin
git log HEAD..origin/main --oneline

# 2. 对照本文件：上游已实现的功能在交互式 rebase 中 drop，未实现的保留
git rebase -i origin/main

# 3. 定向验证本地定制功能与翻译完整度
cargo test -p smooth-core i18n::tests::plurals_and_dates
cargo test -p smooth-core usage::tests::reads_antigravity
cargo test -p smooth-core middle_click_keeps_the_old_default_and_remembers_the_choice
cargo test -p smooth-shell others_to_hide_keeps_same_app_and_other_screens
cargo test -p smooth-shell logon_starts
cargo test -p smooth-shell everything_has_a_translation
cargo test -p smooth-shell hover_ -- --include-ignored
cargo test -p smooth-compose live_thumbnail_round_trip -- --ignored

# 4. 构建 release 并热更新本地运行程序
C:\Users\GaBoron\Downloads\smooth.exe --quit
cargo build -p smooth-shell --release
Copy-Item target\release\smooth.exe C:\Users\GaBoron\Downloads\smooth.exe -Force
Start-Process C:\Users\GaBoron\Downloads\smooth.exe
```
