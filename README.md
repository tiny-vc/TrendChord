# 趋弦 · TrendChord

**简体中文** | [English](README.en.md)

趋弦是用 Rust 和 GPUI 编写的原生桌面看盘软件，用于实时观察数字货币价格行为和订单流。支持币安现货和 USDT 永续公开行情，无需 API Key。

[下载安装](#下载安装) · [三种实时布局](#三种实时布局) · [产品特点](#产品特点)

## 三种实时布局

三张主图取自同一个 BTC/USDT 现货工作区，数据来自币安实时行情。点击任意截图可查看大图。

**订单流工作台** · 把价格图、成交量分布、盘口深度和结构事件摆在一起，观察关键价位附近的成交与挂单。

[![订单流工作台，包含 BTC/USDT K 线、成交量分布、盘口深度和结构事件](docs/screenshots/trendchord-layout-order-flow.png)](docs/screenshots/trendchord-layout-order-flow.png)

| 多周期对照 | 专注主图 |
| --- | --- |
| [![左侧 5 分钟 K 线、右侧 1 小时趋势背景和结构事件](docs/screenshots/trendchord-layout-multi-timeframe.png)](docs/screenshots/trendchord-layout-multi-timeframe.png) | [![铺满窗口的价格图，显示成交量、关键价位和市场状态带](docs/screenshots/trendchord-layout-focus.png)](docs/screenshots/trendchord-layout-focus.png) |
| 用 1 小时图判断趋势背景，同时查看 5 分钟价格结构与事件。 | 给价格图留足空间，集中看 K 线、成交量、关键价位和市场状态。 |

## 产品特点

- **价格行为规则可追溯**。区分盘中越界和收盘确认，跟踪回测、突破失败与结构反转。点选事件可定位到对应 K 线，查看触发价、边界和判定依据。摆动确认、关键区容差和突破缓冲可调。
- **多周期分析有上下文**。低周期图可叠加高周期关键区，并按摆动点、收盘突破或手选 K 线设置锚定 VWAP。相同市场和品种的图表可联动十字光标时间。
- **成交和挂单分开观察**。足迹、Delta/CVD、气泡和成交量分布呈现实际成交的方向、规模和价位。盘口深度与热力图呈现当前挂单和观测到的历史变化，图上标明数据覆盖。
- **原生多窗口工作台**。布局预设可作为起点，面板可拖拽分屏、调整大小或分离到新窗口。每个面板可跟随工作区品种或独立选对，应用会保存工作区和图表设置。
- **实时事件驱动的声光提醒**。大额主动成交、盘口变化和结构事件有各自的图表动效。可以关闭动效，也可以在 Windows 或 macOS 里配置音色、音量和事件开关。重连补回的历史事件保持静默。

规则依据和实现细节见[开发规划](docs/开发规划.md)。

## 下载安装

在 [GitHub Releases](https://github.com/tiny-vc/TrendChord/releases) 的预览发布页展开 **Assets**，选择对应的文件。

| 平台 | 安装包 |
| --- | --- |
| Windows x64 | 下载 [Windows 安装程序](https://github.com/tiny-vc/TrendChord/releases/download/v0.1.0-preview.2/TrendChord-0.1.0-Windows-x64-Setup.exe)，双击按向导安装。安装后可从开始菜单启动。预览包未签名。已在 Windows 环境验证可安装并打开主窗口。 |
| macOS（Apple 芯片） | 下载 [macOS DMG](https://github.com/tiny-vc/TrendChord/releases/download/v0.1.0-preview.2/TrendChord-0.1.0-macOS-arm64-Preview.dmg)，打开后将 TrendChord 拖入「应用程序」。预览包尚未通过 Apple 公证。 |

macOS 首次启动如果提示「无法验证开发者」或 Apple 无法检查应用，请确认文件来自本仓库的 Releases，并核对发布页的 SHA-256。确认后，先从「应用程序」尝试打开一次，再前往「系统设置 → 隐私与安全性 → 仍要打开」，按提示确认。这个入口只针对刚才尝试打开的应用。如果提示「App 已损坏」或「将损坏你的电脑」，请停止打开并检查下载和校验值。[Apple 官方说明](https://support.apple.com/zh-cn/102445)

## 图表细节

以下为应用内置演示截图，便于查看各图表的读数和动效。

| 价格行为与成交 | 订单流与永续 |
| --- | --- |
| [![K 线、区间边界和突破失败事件](docs/screenshots/trendchord-structure-events.png)](docs/screenshots/trendchord-structure-events.png)<br>**结构事件** · 区间、突破失败与事件时间轴 | [![挂单热力色带、中间价和卖盘变化动效](docs/screenshots/trendchord-liquidity-heatmap.png)](docs/screenshots/trendchord-liquidity-heatmap.png)<br>**盘口热力图** · 流动性色带与中间价 |
| [![多根足迹柱按价档拆分主动买卖](docs/screenshots/trendchord-footprint.png)](docs/screenshots/trendchord-footprint.png)<br>**成交足迹** · 分价档的主动买卖与失衡 | [![成交量差柱与 CVD 曲线](docs/screenshots/trendchord-delta-cvd.png)](docs/screenshots/trendchord-delta-cvd.png)<br>**Delta/CVD** · 分期量差与累计曲线 |
| [![成交气泡和大额主动卖出的红色扩散环](docs/screenshots/trendchord-trade-bubbles.png)](docs/screenshots/trendchord-trade-bubbles.png)<br>**成交气泡** · 成交方向、大小与大单动效 | [![持仓量、资金费率、标记价与强平时间轴](docs/screenshots/trendchord-perpetual-monitor.png)](docs/screenshots/trendchord-perpetual-monitor.png)<br>**永续监测** · 持仓量、资金费率与强平 |

[观看 11 秒动效演示（MP4）](docs/screenshots/trendchord-motion-demo.mp4) · [多图动效场景](docs/screenshots/trendchord-workspace.png)

## 能看什么

| 视图 | 适合观察 |
| --- | --- |
| 价格图和趋势背景 | 多周期 K 线、成交量、摆动结构、趋势和区间、支撑阻力、K 线形态、锚定 VWAP |
| 结构事件 | 盘中越界、收盘确认、回测、突破失败和结构反转。点选事件可回到对应 K 线查看触发价格与边界 |
| 订单流 | 成交足迹按时间与价档拆分主动买卖，Delta/CVD 显示主动买卖量差，气泡图标出成交时间、价格和大小，成交量分布显示各价位的成交集中程度 |
| 盘口深度与热力图 | 当前买卖盘、价差和挂单失衡，以及挂单随时间的变化和中间价轨迹 |
| 永续监测 | 持仓量、资金费率、标记价、指数价和已观测强平快照 |

## 从源码运行

桌面版已在 **macOS** 验证。准备当前稳定版 Rust 和 Xcode 工具链，然后运行：

```sh
git clone https://github.com/tiny-vc/TrendChord.git
cd TrendChord
cargo run --locked --features desktop --bin price-action-desktop
```

Windows x64 提供预览安装包。Linux 桌面版仍待验证。Windows 和 macOS 提供原生音效。

## 首次使用

1. 点击顶部交易对，选择现货或 USDT 永续，搜索币种或交易对。新工作台默认打开 BTC/USDT 现货。
2. 从「布局」选择订单流工作台、多周期对照或专注主图。「面板」可添加视图，拖动标题栏重排，拖动分隔条调整大小。面板的「⋯ → 分离到新窗口」可以单独打开该面板。
3. 在价格图上悬停读取十字光标，拖动平移，滚动缩放。浏览历史后可点「回到最新」。同一市场和品种的面板可联动十字光标时间，也可在面板设置中关闭。
4. 在订单流下拉菜单切换成交足迹、成交量差、成交气泡或成交量分布。在盘口下拉菜单切换买卖深度或历史热力图。
5. 在「全局设置 → 常规 → 界面语言」选择简体中文或英文。语言即时应用到已打开的窗口并保存。在「全局设置 → 动效 → 打开声光演示」可以用内置数据体验不同场景。在「全局设置 → 声音」选择音色后可点击「试听」。

## 行情覆盖与本地数据

- 实时行情需要能访问币安公开接口。连接中断或正在补齐数据时，界面会显示相应状态。
- 足迹、CVD、气泡和热力图的历史取决于已观测数据及可恢复的缓存。图表会显示覆盖范围或空档。强平视图依据币安推送的快照统计已观测规模。
- macOS 将偏好、工作区、画线和有上限的行情缓存保存在 `~/Library/Application Support/TrendChord/`。

## 开发与反馈

```sh
cargo test --locked --features desktop
```

欢迎在 [GitHub Issues](https://github.com/tiny-vc/TrendChord/issues) 提交问题或功能建议。反馈图表问题时，附上系统版本、市场、交易对、周期和复现步骤。

[开发规划](docs/开发规划.md) · [MIT 许可证](LICENSE)
