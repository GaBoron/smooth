# Smooth 功能差异对照

当前基线为 [fursonek/smooth 0.7.1](https://github.com/fursonek/smooth/tree/0b93af7)（`0b93af7`）。同步时以功能为单位，上游已覆盖的部分采用上游实现，其他部分保留特色行为。

## 特色功能

### 1. Antigravity CLI 额度自动拉取

- **改动内容**：
  - 复用上游 `crates/core/src/usage/saved.rs` 已内置的 `agy usage --json` 解析器（经 `usage::own(..., "antigravity", ...)` 按模型组拆分账号，兼容上游的 `both` 双环与 `grouped` 分组视图）。
  - `crates/shell/src/jobs.rs` 新增 `antigravity()` 与 `antigravity_available()`，后台静默调用 `%LOCALAPPDATA%\agy\bin\agy.exe usage --json`（`CREATE_NO_WINDOW`，成功缓存 290 秒；开机网络/代理未就绪导致的瞬时失败短冷却 5 秒并避免并发堆积，存在上次有效值时保留旧值并在 60 秒后重试），接入 `read_limits()`；`crates/shell/src/app.rs` 在启动后若 Antigravity CLI 可用但尚未拉取到额度，自动按 15 秒间隔短重试最多 8 次。
  - `crates/core/src/config.rs` 新增 `[ai] antigravity = true`，`crates/shell/src/views/settings.rs`「设置 → AI 额度」新增 **Antigravity** 开关，并补齐中文翻译。
- **外部依赖**：
  - 需本机已安装并登录官方 Antigravity CLI（`%LOCALAPPDATA%\agy\bin\agy.exe`）。
- **上游对照点**：
  - 上游 0.7.0（`793a8e8`）仅支持解析用户手动导出的 JSON 文件，未自动执行 `agy usage --json`；因此复用上游解析逻辑并保留自动拉取与开关。

---

### 2. 切换应用时自动隐藏同屏其他窗口

- **改动内容**：
  - `crates/core/src/config.rs` 新增 `[bar] hide_others = false`。
  - `crates/shell/src/views/settings.rs`「设置 → 应用和窗口」新增 **切换应用时隐藏其他窗口** 开关，并补齐中文翻译。
  - `crates/shell/src/state.rs` 新增 `State::others_to_hide(id, target, keep)`：仅返回**同一显示器**上、未最小化、且不属于目标应用/同进程的窗口；传入 `keep` 时同时保留该窗口所属应用/进程的窗口。
  - `crates/shell/src/acts.rs` 在 `turn_to()` 激活窗口至前台后，若 `cfg.bar.hide_others` 为真，自动最小化上述其他窗口（点击当前前台单窗口最小化自身时不触发；按住 `Alt` 点击工具栏图标时经 `win::held_now` 保留刚刚在前台的程序不隐藏）。
- **上游对照点**：
  - 上游暂无同类单应用模式/自动最小化其他窗口选项。

---

### 3. 0 延迟高优先级计划任务开机自启

- **改动内容**：
  - `crates/shell/src/install.rs` 将 `autostart()` / `set_autostart()` 升级为优先注册 Windows 计划任务 `Smooth`：
    - `LogonTrigger`（0 延迟，绕过 Explorer 的 `StartupDelayInMSec`）
    - [计划任务优先级](https://learn.microsoft.com/en-us/windows/win32/taskschd/tasksettings-priority) 调整为高于普通的 `2`，传入 `--logon`，完成首次接管后将进程和主线程调回普通级。
    - `DisallowStartIfOnBatteries = false`、`ExecutionTimeLimit = PT0S`、`RunLevel = LeastPrivilege`（免管理员权限）。
  - 开启时自动清理旧的 `HKCU\...\Run\Smooth` 避免重复启动；注册计划任务失败时回退到 `HKCU\Run`；关闭自启或卸载时同时清理计划任务与注册表项；与上游 `install()` 和 `mend_autostart()` 协同更新。
  - 登录启动并启用替换任务栏时，在图形初始化前即提前隐藏系统任务栏，并将自启状态查询推迟到欢迎页或设置页。
- **上游对照点**：
  - 上游 0.7.0（`e490207`）仍使用 `HKCU\Run`（仅增加移动程序路径后的 `mend_autostart()` 修复）；本分支保留计划任务自启并兼容 `mend_autostart()`。

---

### 4. CPU、GPU 和内存合并用量与排行动画

- **改动内容**：
  - **采样复用上游**：删除原本地 `crates/platform/src/stats/gpu.rs`，直接复用上游 0.7.0 内置的 `crates/platform/src/gpu.rs` 与 `stats::Process`（已包含每进程 CPU、GPU 与内存统计）；`jobs::stats` 在展开面板时返回最多 64 个合并进程以支撑滚动列表，`state.rs` 补充 60 点内存历史 `mem` 与排序状态 `sort_programs_by`。
  - **横向任务栏**：`Island::Cpu` 在横向工具栏上合并显示 CPU、GPU、内存图标与使用率（GPU 使用手绘双风扇显卡图标；竖向工具栏保持上游样式）。
  - **展开面板与排行动画**：`Widget(Island::Cpu)` 保留上游的「任务管理器」入口按钮与程序右键菜单（打开所在文件夹 / 结束任务），上方展示 CPU / GPU / RAM 三张波形卡片，下方为三列对齐的可排序程序列表，点击卡片或表头即时切换排序；`crates/shell/src/surface/ranking.rs` 按可执行文件路径追踪可见行，刷新名次变化时逐行平滑滑动、下降行短暂变淡。
- **上游对照点**：
  - 上游 0.7.0 新增了独立的 GPU 岛（`7fd426e`）及紧凑仪表模式，但 CPU / GPU / 内存仍为三个独立岛，无三合一合并岛、三列联合排序及逐行名次滑动动画。

---

### 5. 胶囊通知提示音

- **改动内容**：
  - `crates/core/src/toast.rs` 新增 `toast::silent(xml)` 识别应用主动请求的 `<audio silent="true"/>`。
  - `crates/platform/src/notify.rs` 新增 `Note.silent` 字段与 `notify::chime()`，通过 `PlaySoundW("Notification.Default", SND_NOSTOP)` 沿用 Windows 当前通知提示音且连续通知不互相打断。
  - `crates/shell/src/app.rs` 在胶囊展示新通知/验证码且非静音应用、非静默消息、非勿扰/专注/游戏/共享屏幕/试用模式时播放提示音。
- **上游对照点**：
  - 原先本地的「隐藏 Windows 系统横幅」与「低延迟通知读取」已由上游 0.7.0/0.7.1（`1fcc7d5`、`f9b4318`、`e5fe98a`）原生覆盖并替换为上游实现；上游尚未为胶囊通知播放系统提示音，仅保留此部分。

---

### 6. Salt Player 逐字歌词联动（SPW Lyrics Local Lyrics API v1）

- **改动内容**：
  - `crates/core/src/spw_lyrics.rs`（原 `lyrics.rs`，重命名以避开上游 0.7.0 新增的 LRCLIB `lyrics.rs`）实现 `SpwLyricsState`、`parse_spl` 与 `parse_ttml`，按 SPW Lyrics Local Lyrics API v1 协议处理去重、偏移、SPL 逐字时间轴、TTML 回退及下次换行定时。
  - `crates/platform/src/spw.rs` 提供零额外依赖的本机 HTTP/1.1 + SSE 客户端，自动读取 `%LOCALAPPDATA%\SPW Lyrics\本地歌词API.properties` 并订阅 `http://127.0.0.1:<port>/v1/events`。
  - `crates/compose/src/parts.rs` 新增基于 Windows.UI.Composition 的 `Karaoke` 视觉组件，实现逐字羽化线性渐变扫过、逐字上浮与长音呼吸强调、65% 视口锚点平滑横向跟随，以及欠阻尼弹簧换行入场/退场。
  - `crates/shell/src/views/bar.rs`、`surface.rs`、`ui.rs`、`state.rs`、`app.rs`、`views/settings.rs` 接入逐字歌词显示：`[look] spw_lyrics = true`（设置 → 外观），Salt Player 播放且有可用歌词时按内容自适应宽度（上限 280px）并以主题主文字色展示逐字扫过、副行歌名/歌手保持静止；其他播放器无缝回退上游原生媒体胶囊与 LRCLIB 歌词。
- **外部依赖**：
  - 需在 Salt Player 的 **SPW Lyrics** 插件设置中开启「允许外部应用读取歌词」。
- **上游对照点**：
  - 上游 0.7.0（`c7fbf99`）新增了基于 `lrclib.net` 的联网逐行歌词，不支持 Salt Player 本地 SPW Lyrics API 及逐字卡拉 OK 扫过/弹簧动效；两者共存，Salt Player 优先使用 SPW 逐字歌词。

---

### 7. 右键菜单刷新图标缓存

- **改动内容**：
  - `crates/shell/src/state.rs` 新增 `Act::RefreshIcons`，`crates/shell/src/acts.rs` 清理 `st.icons` 中非托盘图标（保留 `tray:`）与 `st.wanted` 并标记 `topic::ICONS` 触发重新加载；`crates/shell/src/views/mod.rs` 为 `What::Widget(Island::Ai)` 补齐 `topic::ICONS` 订阅。
  - `crates/shell/src/views/menu.rs` 在应用右键菜单（`Menu::App`）与工具栏右键菜单（`Menu::Bar`）中新增「刷新图标缓存」项，并补齐中文词条。
- **上游对照点**：
  - 上游暂无手动刷新图标缓存的右键菜单入口。

## 已由上游覆盖并移除的本地实现

自 0.6.0 同步至 0.7.1（`0b93af7`）后，以下原本地改动已由上游原生实现替代并删除：

1. **AI 额度面板 Codex 图标匹配增强** → 上游 `b040d6c` 内置 Simple Icons 服务矢量符号（`marks.rs`），原生覆盖 Codex / OpenAI / ChatGPT 等图标。
2. **任务栏悬停预览（含最小化窗口与缩略图清晰度）** → 上游 `e9bc231`、`6848f91`、`e184e94`、`988824b`、`3264b51` 原生支持最小化窗口预览、更快触发、清晰 DWM 缩略图与窗口预览 Peek。
3. **胶囊通知隐藏系统横幅与低延迟数据库轮询** → 上游 `1fcc7d5` 原生支持隐藏 Windows 横幅，`f9b4318` + `e5fe98a` 原生直接读取通知数据库（仅保留本地通知提示音）。
4. **Codex 额度实时拉取与会话 mtime 读取修复** → 上游 `bc127c9` 修复了会话文件 mtime 过旧导致提前截断的问题，`f9efcad` 原生支持直接询问 Codex（`codex app-server`）与 Claude Code 实时额度。
5. **蓝牙已配对设备重连** → 上游 `aac3835`、`9a24c33`、`b666608` 原生支持快捷设置重连已配对蓝牙设备、同型号区分与电量显示。
6. **全屏游戏 Win 键快捷键修复** → 上游 `1f53e0c`、`fbe9591`、`2ff0799`、`10d3af4` 原生覆盖全屏游戏下的开始菜单与窗口快捷键处理。
7. **本地 GPU 性能计数器采样模块（`crates/platform/src/stats/gpu.rs`）** → 直接复用上游 `crates/platform/src/gpu.rs`。
