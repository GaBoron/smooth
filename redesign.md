# Smooth 功能差异对照

当前基线为 [fursonek/smooth 0.7.1](https://github.com/fursonek/smooth/tree/0b93af7)（`0b93af7`）。仅记录当前相对上游的功能差异。

## 特色功能

### 1. AI 额度自动拉取与单色图标

- **改动内容**：
  - AI 额度展开面板显示倒计时和本地重置时间（如 `2小时 30分后 · 01-02 14:30`），跟随时钟的 12/24 小时制设置，始终显示到分钟。按服务分组时，两列额度各自在进度条下方显示重置信息。
  - 任务栏 AI 额度使用加粗的大圆环表示实际额度，内外圈之间留出间距。每圈用带描边的圆点标出按时间均匀消耗时的预估位置，随「已用」或「剩余」设置与展开面板同步。无法确定周期进度时不显示圆点。
  - 开启 Codex 主动查询后，额度在工具栏可见时约每分钟向本机 CLI 查询一次，打开额度面板或对应设置页时约每 30 秒查询一次。会话写入不会推迟查询。账户读数优先保留两分钟，之后若仍未查到新数据，则与本地记录比较并采用更新的读数。
  - 本地额度按修改时间从各日期目录选取最近 12 个会话，支持继续使用早期开建的会话。跳过写入时窗口已过期的记录，避免旧数据覆盖重置后的额度。
  - 复用上游 `crates/core/src/usage/saved.rs` 内置的 `agy usage --json` 解析器，通过 `crates/shell/src/jobs.rs` 新增的 `antigravity()` 与 `antigravity_available()` 后台静默执行 `%LOCALAPPDATA%\agy\bin\agy.exe usage --json`（`CREATE_NO_WINDOW`，成功缓存 290 秒；启动阶段网络/代理未就绪时短冷却 5 秒并防止并发堆积，存在上次有效值时保留旧值并在 60 秒后重试）；`crates/shell/src/app.rs` 在启动后若 CLI 可用但尚未拉取到额度，自动按 15 秒间隔短重试最多 8 次。
  - `crates/core/src/config.rs` 新增 `[ai] antigravity = true`，`crates/shell/src/views/settings.rs`「设置 → AI 额度」新增 **Antigravity** 开关，并补齐中文翻译。
  - `crates/shell/src/views/marks.rs` 新增 `antigravity` 单色矢量符号（基于官方图标轮廓提取），与 Codex/Claude 等服务保持一致，使用主题前景色绘制（深色模式下为白色，无彩色填充）。
  - `crates/shell/src/views/bar.rs` 在横向工具栏同时展示同一模型的双窗口额度（如 5 小时与周额度）时，将两个百分比数字改为上下右对齐堆叠排布（上为主窗口、下为次窗口），节省横向空间；并移除鼠标悬停在 AI 额度岛上时的提示气泡。
- **外部依赖**：
  - 需本机已安装并登录官方 Antigravity CLI（`%LOCALAPPDATA%\agy\bin\agy.exe`）。

---

### 2. 切换应用时自动隐藏同屏其他窗口

- **改动内容**：
  - `crates/core/src/config.rs` 新增 `[bar] hide_others = false`。
  - `crates/shell/src/views/settings.rs`「设置 → 应用和窗口」新增 **切换应用时隐藏其他窗口** 开关，并补齐中文翻译。
  - `crates/shell/src/state.rs` 新增 `State::others_to_hide(id, target, keep)`：仅返回同一显示器上、未最小化、且不属于目标应用/同进程的窗口；传入 `keep` 时同时保留该窗口所属应用/进程的窗口。
  - `crates/shell/src/acts.rs` 在 `turn_to()` 激活窗口至前台后，若 `cfg.bar.hide_others` 为真，自动最小化上述其他窗口（点击当前前台单窗口最小化自身时不触发；按住 `Alt` 点击工具栏图标时经 `win::held_now` 保留刚刚在前台的程序不隐藏）。

---

### 3. 0 延迟高优先级计划任务开机自启

- **改动内容**：
  - `crates/shell/src/install.rs` 将 `autostart()` / `set_autostart()` 升级为优先注册 Windows 计划任务 `Smooth`：
    - `LogonTrigger`（0 延迟，绕过 Explorer 的 `StartupDelayInMSec`）
    - [计划任务优先级](https://learn.microsoft.com/en-us/windows/win32/taskschd/tasksettings-priority) 调整为高于普通的 `2`，传入 `--logon`，完成首次接管后将进程和主线程调回普通级。
    - `DisallowStartIfOnBatteries = false`、`ExecutionTimeLimit = PT0S`、`RunLevel = LeastPrivilege`（免管理员权限）。
  - 开启时清理旧的 `HKCU\...\Run\Smooth` 避免重复启动；注册计划任务失败时回退到 `HKCU\Run`；关闭自启或卸载时同时清理计划任务与注册表项；与上游 `install()` 和 `mend_autostart()` 协同更新。
  - 登录启动并启用替换任务栏时，在图形初始化前提前隐藏系统任务栏，并将自启状态查询推迟到欢迎页或设置页。

---

### 4. CPU、GPU 和内存合并用量与排行动画

- **改动内容**：
  - 复用上游 `crates/platform/src/gpu.rs` 与 `stats::Process` 采样数据；`jobs::stats` 在展开面板时返回最多 64 个合并进程以支撑滚动列表，`state.rs` 补充 60 点内存历史 `mem` 与排序状态 `sort_programs_by`。
  - **横向任务栏**：`Island::Cpu` 在横向工具栏上以紧凑尺寸（缩小图标、字号与间距并按两位数预留宽度）合并显示 CPU、GPU、内存图标与使用率（GPU 使用手绘双风扇显卡图标；竖向工具栏保持上游样式）；`Island::Network` 在横向工具栏上始终将上行（`↑`）与下行（`↓`）网速上下竖排显示，节省横向空间。
  - **展开面板与排行动画**：`Widget(Island::Cpu)` 保留上游的任务管理器按钮与程序右键菜单（打开所在文件夹 / 结束任务），上方展示 CPU / GPU / RAM 三张波形卡片，下方为三列对齐的可排序程序列表，点击卡片或表头即时切换排序；`crates/shell/src/surface/ranking.rs` 按可执行文件路径追踪可见行，刷新名次变化时逐行平滑滑动、下降行短暂变淡。

---

### 5. 胶囊通知提示音

- **改动内容**：
  - `crates/core/src/toast.rs` 新增 `toast::silent(xml)` 识别应用主动请求的 `<audio silent="true"/>`。
  - `crates/platform/src/notify.rs` 新增 `Note.silent` 字段与 `notify::chime()`，通过 `PlaySoundW("Notification.Default", SND_NOSTOP)` 沿用 Windows 当前通知提示音且连续通知不互相打断。
  - `crates/shell/src/app.rs` 在胶囊展示新通知/验证码且非静音应用、非静默消息、非勿扰/专注/游戏/共享屏幕/试用模式时播放提示音。

---

### 6. 右键菜单刷新图标缓存

- **改动内容**：
  - `crates/shell/src/state.rs` 新增 `Act::RefreshIcons`，`crates/shell/src/acts.rs` 清理 `st.icons` 中非托盘图标（保留 `tray:`）与 `st.wanted` 并标记 `topic::ICONS` 触发重新加载；`crates/shell/src/views/mod.rs` 为 `What::Widget(Island::Ai)` 补齐 `topic::ICONS` 订阅。
  - `crates/shell/src/views/menu.rs` 在应用右键菜单（`Menu::App`）与工具栏右键菜单（`Menu::Bar`）中新增「刷新图标缓存」项，并补齐中文词条。

### 7. 窗口相互吸附

- 「设置 → 应用和窗口 → 窗口相互吸附」默认开启。拖动同一显示器内可调整大小的普通窗口，靠近另一个窗口的边缘时会出现半透明连接。松手后左右吸附的窗口等高，上下吸附的窗口等宽，动画遵循外观设置。
- 右侧窗口下方再接一个窗口时，左侧窗口会延伸到新的底边。拖动公共边缘可同时调整两侧窗口，拖走单个窗口即可解除它的联动。组合只在本次运行中保留。
