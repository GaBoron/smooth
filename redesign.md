# Smooth 功能差异对照

当前基线为 [fursonek/smooth 0.6.0](https://github.com/fursonek/smooth/tree/f8599a8)（`f8599a8`）。同步时以功能为单位，上游已覆盖的部分采用上游实现，其他部分保留特色行为。

## 特色功能

### 1. Antigravity CLI 额度显示适配（`3e390a5`）

- **改动内容**：
  - `crates/core/src/usage.rs` 新增 `usage::antigravity(json, seen)`，解析 `agy usage --json` 输出中的模型组（`Gemini Models` → `Gemini · 5h` / `Gemini · 7d`，`Claude and GPT models` → `Claude / GPT · 5h` / `Claude / GPT · 7d`）及重置时间，附带单测 `reads_antigravity`。
  - `crates/shell/src/jobs.rs` 新增 `antigravity()`，后台静默调用 `%LOCALAPPDATA%\agy\bin\agy.exe usage --json`（`CREATE_NO_WINDOW`，成功缓存 5 分钟；开机网络/代理未就绪导致的瞬时失败仅短冷却 5 秒并避免并发堆积，存在上次有效值时保留旧值并在 60 秒后重试），接入 `limits()`；`crates/shell/src/app.rs` 在启动后若 Antigravity CLI 可用但尚未拉取到额度，自动按 15 秒间隔短重试最多 8 次。
  - `crates/core/src/config.rs` 新增 `[ai] antigravity = true`，`crates/shell/src/views/settings.rs`「设置 → AI 额度」新增 **Antigravity** 开关，并补齐各语言翻译。
- **外部依赖**：
  - 需本机已安装并登录官方 Antigravity CLI（`%LOCALAPPDATA%\agy\bin\agy.exe`）。
- **上游对照点**：
  - 若上游原生接入了 Antigravity 额度源：跟随上游并移除本提交（注意核对 `config.toml` 中 `[ai]` 字段名是否一致）。

---

### 2. 切换应用时自动隐藏同屏其他窗口（`7501a3d`）

- **改动内容**：
  - `crates/core/src/config.rs` 新增 `[bar] hide_others = false`（附带 round-trip 单测断言）。
  - `crates/shell/src/views/settings.rs`「设置 → 工具栏 → 应用」新增 **切换应用时隐藏其他窗口** 开关，并补齐各语言翻译。
  - `crates/shell/src/state.rs` 新增 `State::others_to_hide(id, target, keep)` 及单测 `others_to_hide_keeps_same_app_and_other_screens`：仅返回**同一显示器**上、未最小化、且不属于目标应用/同进程的窗口；传入 `keep` 时同时保留该窗口所属应用/进程的窗口。
  - `crates/shell/src/acts.rs` 在 `app()` 点击工具栏图标将窗口激活至前台后，若 `cfg.bar.hide_others` 为真，自动最小化上述其他窗口（点击当前前台单窗口最小化自身时不触发；按住 `Alt` 点击工具栏图标时保留刚刚在前台的程序不隐藏）。
- **上游对照点**：
  - 若上游在 `Bar` 设置中提供了同类单应用模式/自动最小化其他窗口选项：跟随上游并清理本地字段。

---

### 3. AI 额度面板 Codex 图标匹配增强（`60d6592`）

- **改动内容**：
  - `crates/shell/src/views/widgets.rs` 新增 `service_app()`：在原有按应用显示名（`a.name`）匹配的基础上，增加按 `AppID`（`a.id` 包含服务名，可命中 `OpenAI.Codex_2p2nqsd0c76g0!App`）匹配，并对 `Codex` 增加 `ChatGPT` 桌面应用名称回退。
- **上游对照点**：
  - 若上游改进了 AI 额度卡片的应用图标匹配逻辑或内置了服务图标：验证 Codex 图标正常显示后即可跟随上游。

---

### 4. 0 延迟高优先级计划任务开机自启（`4adfe6d`）

- **改动内容**：
  - `crates/shell/src/install.rs` 将 `autostart()` / `set_autostart()` 从仅读写 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 升级为优先注册 Windows 计划任务 `Smooth`：
    - `LogonTrigger`（0 延迟，绕过 Explorer 的 `StartupDelayInMSec`）
    - [计划任务优先级](https://learn.microsoft.com/en-us/windows/win32/taskschd/tasksettings-priority) 从普通级 4 调整为高于普通的 2。任务传入 `--logon`，完成首次接管后将进程和主线程调回普通级。
    - `DisallowStartIfOnBatteries = false`、`ExecutionTimeLimit = PT0S`、`RunLevel = LeastPrivilege`（免管理员权限）
  - 开启时自动清理旧的 `HKCU\...\Run\Smooth` 避免重复启动；注册计划任务失败时自动回退到 `HKCU\Run`；关闭自启或卸载时同时清理计划任务与注册表项。
  - 登录时启动守护进程、读取配置后，如果启用了替换任务栏，就在图形初始化期间异步保存并隐藏系统任务栏。Explorer 尚未创建任务栏时，由上游逻辑在任务栏创建后再次隐藏。自启状态查询推迟到欢迎页或设置页。
  - 登录任务与 Explorer 的执行顺序由 Windows 调度。核对任务目标路径仍有效，并在实际登录时检查系统任务栏是否短暂出现。
- **上游对照点**：
  - 若上游改为计划任务或其他更快自启机制：验证开机速度后跟随上游，并手动检查系统计划任务 `Smooth` 与 `HKCU\...\Run\Smooth` 不重复残留。

---

### 5. 任务栏悬停预览

- 使用上游 [#477](https://github.com/fursonek/smooth/pull/477)。同一组窗口刷新时保留首次显示时间，显示设备重置后重建预览，合成提交持续失败时改用普通 DWM 缩略图。
- 本地适配让最小化窗口也请求 DWM 保存的最后一帧，包括“隐藏其他窗口”收起的应用。没有可用画面时保留图标或媒体封面。
- 保留鼠标悬停的防误触时间。打开预览和切换应用时，在同一次刷新中提交预览框和缩略图。DirectComposition 缩略图层按外框的锚点、时长和缓动曲线一起缩放、淡入和淡出。普通 DWM 兼容模式下直接显示缩略图。
- 单独核对最小化窗口与普通窗口混排的预览。桌面测试会短暂显示测试窗口并检查预览区域的像素。

---

### 6. CPU、GPU 和内存用量（`2b1dd61`、`ab017ea`、`fee0f15`）

- **任务栏**只显示 CPU、GPU、内存图标和使用率。GPU 使用手绘双风扇显卡图标。设置中保留一个开关。旧配置中的 `memory` 和 `cpu` 合并到两者首次出现的位置，两项都关闭时保持关闭。离线渲染和演示影片布局也使用合并后的组件。
- **展开面板**保留三项用量波形。程序列表按可执行文件路径合并进程，每行显示 CPU、GPU 使用率和进程私有内存。点击波形卡片或表头按对应列降序排列。表头文字、悬停框与各列数值共用中心线。
- **切换与刷新**按 CPU、GPU、RAM 的顺序左右滑动选中框和列表，切换后从榜首开始。自动刷新时保留滚动位置，按可执行文件路径跟踪每一行。名次变化时，图标、名称和数值一起从原位置滑到新位置，按新排名依次启动。下降的行在交叉时短暂变淡，名次不变的行原地更新。关闭 Windows 动画效果后直接切换。
- **采样**由 `crates/platform/src/stats/gpu.rs` 读取 Windows GPU Engine 性能计数器。整机和单个程序分别按显卡和引擎汇总进程负载，取各自最忙引擎的使用率。首次采样或计数器不可用时显示“—”。仅展开面板时枚举进程，无法读取路径的进程不列入程序表。
- **上游对照**同步时核对 `crates/core/src/config.rs` 的旧配置兼容、`crates/shell/src/views/` 的组件布局和 `surface/ranking.rs` 的逐行动画。实机检查快速切换排序、滚动后刷新及关闭动画时的表现。

---

### 7. 胶囊通知

- 新通知和验证码沿用 Windows 当前通知提示音。启动时的历史消息、重复通知、已静音应用、明确要求静音的消息以及 Smooth 勿扰、专注计时和游戏模式均不播放。连续到达的通知不会打断正在播放的提示音。
- 启用「在胶囊中显示」且首次读取 Windows 通知成功后，Smooth 监听系统横幅的显示和定位事件，把已识别的横幅窗口移到虚拟桌面外。保留通知中心记录，不修改 Windows 通知设置。试用模式、关闭胶囊通知或监听不可用时保留系统横幅。
- `crates/platform/src/wins/banners.rs` 仅处理匹配系统宿主路径、窗口类和已知本地化标题的窗口。未知标题、其他宿主和应用自绘弹窗不受影响。系统升级后需检查横幅是否闪现以及通知中心能否正常打开。
- Windows 可能在横幅结束后才把消息交给监听器。`crates/platform/src/notify.rs` 在确认访问权限后通过单次数据库打开合并本次启动以来最近一分钟内的新通知 ID，沿用已有的去重和清除逻辑；并通过监听 `%LOCALAPPDATA%\Microsoft\Windows\Notifications` 目录变更、横幅定位事件（`banners.rs`）及短间隔重试（40ms 突发跟进、100ms 轻量元数据兜底）实现低延迟捕获。

---

### 8. Salt Player 逐字歌词联动（SPW Lyrics Local Lyrics API v1）

- **改动内容**：
  - `crates/core/src/lyrics.rs` 新增 `SpwLyricsState`、`parse_spl` 与 `parse_ttml`，按 SPW Lyrics Local Lyrics API v1 协议实现 `sessionId` / `revision` / `trackRevision` / `playbackRevision` 去重、偏移单次应用（`effective_time_ms`）、SPL 逐字时间轴与间隙/翻译行解析、TTML 回退解析及下次换行定时计算，附带单元测试。
  - `crates/platform/src/spw.rs` 新增零额外依赖的本机 HTTP/1.1 + SSE 客户端（支持 `Transfer-Encoding: chunked`），自动从 `%LOCALAPPDATA%\SPW Lyrics\本地歌词API.properties` 读取端口与 Bearer 令牌并订阅 `http://127.0.0.1:<port>/v1/events`；断线或令牌更新时自动清空状态并按退避重读配置重连，关闭开关时立即断开连接。
  - `crates/compose/src/parts.rs` 新增基于 Windows.UI.Composition 的 `Karaoke` 视觉组件，借鉴 SPW Island 的 AMLL 逐字动效与换行弹簧：逐字羽化线性渐变扫过（羽化宽度 `0.5 * fontSize`）、逐字上浮（`bezier(0, 0, 0.58, 1)`）与长音呼吸放大/浮动强调、65% 视口锚点平滑横向跟随，以及主行与翻译副行整体联动的欠阻尼弹簧换行入场/退场（`stiffness = 76 / 90` 对应的欠阻尼位移与 `0.97 ↔ 1.0` 缩放、200ms 淡入淡出）。
  - `crates/shell/src/views/bar.rs`、`surface.rs`、`ui.rs`、`state.rs`、`app.rs` 与 `views/settings.rs` 接入逐字歌词显示：胶囊媒体态在 Salt Player 播放且有可用歌词时按当前歌词与歌名内容自适应宽度（上限 280px），不显示翻译，已播放歌词使用主题主文字色（深色模式下为白色）以保证辨识度，仅主行逐字歌词执行弹簧翻页而副行歌名/歌手保持静止；前奏/长间奏/尾奏自动回退歌名与歌手，仅在换行边界触发单次定时刷新；`[look] spw_lyrics = true`（设置 → 外观）支持随时开关并补齐全部语言包词条。
- **外部依赖**：
  - 需在 Salt Player 的 **SPW Lyrics** 插件设置中开启「允许外部应用读取歌词」。
- **上游对照点**：
  - 若上游新增原生桌面歌词或外部歌词接口：核对配置项 `[look] spw_lyrics` 与胶囊媒体布局后决定保留或合并。

---

### 9. 右键菜单刷新图标缓存

- **改动内容**：
  - `crates/shell/src/state.rs` 新增 `Act::RefreshIcons`，`crates/shell/src/acts.rs` 清理 `st.icons` 中非托盘图标（保留 `tray:`）与 `st.wanted` 并标记 `topic::ICONS` 触发重新加载；`crates/shell/src/views/mod.rs` 为 `What::Widget(Island::Ai)` 补齐 `topic::ICONS` 订阅。
  - `crates/shell/src/views/menu.rs` 在应用右键菜单（`Menu::App`）与工具栏右键菜单（`Menu::Bar`）中新增「刷新图标缓存」项，并补齐全部语言包词条（`Refresh icon cache`）。
- **上游对照点**：
  - 若上游增加了图标加载失败重试或右键刷新图标缓存入口：验证失败图标可恢复后跟随上游。

---

### 10. Codex 额度实时拉取与会话读取优化

- **改动内容**：
  - `crates/platform/src/web.rs` 新增 `get_with_headers` / `fetch_with_headers`（支持校验并附带自定义请求头）与 `http_status` 状态码解析，并补充单测 `headers_are_formatted_and_validated`。
  - `crates/core/src/usage.rs` 新增 `usage::codex_usage(json, seen)`，解析 `https://chatgpt.com/backend-api/wham/usage` 返回的实时 `rate_limit`（`primary_window` / `secondary_window`）与 `rate_limit_reset_credits.available_count`，并补充单测 `reads_codex_live_usage`；同时保留并优化本地会话读取（移除 `newest_codex` 中基于文件 `mtime` 的提前 `break`，避免 Windows NTFS 对持续打开写入的会话文件延迟刷新 `LastWriteTime` 时跳过包含更新 `timestamp` 的会话，附单测 `stale_mtime_does_not_hide_newer_reading`）。
  - `crates/shell/src/jobs.rs` 新增 `codex_live()` 与 `CodexUsageCache`：读取 `%CODEX_HOME%\auth.json`（默认 `%USERPROFILE%\.codex\auth.json`）中的 `tokens.access_token` 与 `tokens.account_id` 后台静默拉取实时额度，与本地会话读数经 `usage::merge` 取最新 `seen` 合并；成功缓存 175 秒，任一额度窗口越过 `resets_at` 后（冷却 15 秒）或 `auth.json` 变更时立即失效重拉，网络异常/429/401 分级退避且离线或无 OAuth 令牌时无感回退本地会话（会话扫描最近 14 个日期目录、前 24 个文件，通过 `SeekFrom::End(0)` 读取实时文件尾长度），附单测 `codex_usage_cache_refreshes_on_reset_and_auth_change`。
- **上游对照点**：
  - 若上游原生接入 Codex 实时额度接口或不再仅依赖本地会话文件：验证空闲跨窗口重置后实时刷新与多端同步后跟随上游。

---

### 11. 蓝牙已配对设备重连

- 在快捷设置的蓝牙列表点击未连接设备即可尝试连接。连接中禁止重复点击，按 Windows 回报刷新状态，15 秒后仍未连接则提示失败，允许重试。
- 按设备 ID 定位，按容器 ID 合并双模式设备。蓝牙音频优先请求驱动重连，其他设备尝试无缓存服务发现，能否保持连接取决于设备和驱动。

## 验证

```powershell
cargo test --workspace
cargo test -p smooth-platform --lib live_gpu_usage -- --ignored --nocapture
cargo test -p smooth-shell programs_keep_their_visual -- --ignored
cargo test -p smooth-shell hover_ -- --include-ignored
cargo test -p smooth-compose live_thumbnail_round_trip -- --ignored
cargo build -p smooth-shell --release
```

