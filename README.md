# 趋弦 · TrendChord

趋弦是用 Rust 和 GPUI 编写的原生桌面看盘软件，面向数字货币实时价格行为和订单流分析。行情来自币安现货和 USDT 永续公开接口，无需 API Key。软件内可切换简体中文和英文。

TrendChord is a native desktop workspace for live crypto price action and order-flow analysis, built with Rust and GPUI. It uses public Binance Spot and USDT perpetual market data without API keys. The interface is available in Simplified Chinese and English.

## 界面预览 · Screenshots

![订单流工作台，含 K 线、成交足迹、盘口深度和结构事件。 Order-flow workspace with candles, footprint, market depth, and structure events.](docs/screenshots/trendchord-workspace.png)

成交气泡近景。红色扩散环标出一笔较大的主动卖出。 Close-up of trade bubbles. The red pulse highlights a large aggressive sell.

![成交气泡图中的大额卖出动效。 Large sell pulse on the trade bubble chart.](docs/screenshots/trendchord-trade-bubbles.png)

[查看带盘口热力图和气泡图的完整工作台 · Full workspace with liquidity heatmap and trade bubbles](docs/screenshots/trendchord-liquidity-and-bubbles.png)

[观看 11 秒动效演示 · Watch the 11-second motion demo (MP4)](docs/screenshots/trendchord-motion-demo.mp4)。内置演示数据展示大单气泡扩散，以及 K 线、成交足迹、盘口热力图和强平时间轴同步更新。 The built-in demo shows large-trade pulses and synchronized updates across candles, footprint, liquidity heatmap, and liquidation timeline.

## 功能 · Features

- 多周期价格图、摆动结构、关键价位、突破与回测事件、锚定 VWAP。 Multi-timeframe price charts, swings, key levels, breakout and retest events, and anchored VWAP.
- 成交足迹、气泡图、Delta/CVD、成交量分布和盘口流动性热力图。 Footprint, trade bubbles, Delta/CVD, volume profile, and order-book liquidity heatmap.
- 永续行情监测，包括持仓量、资金费率、标记价与指数价，以及交易所推送的强平快照。 Perpetual monitoring with open interest, funding, mark and index prices, and exchange-reported liquidation snapshots.
- 可拖拽分屏、独立窗口、联动十字光标和可配置的声光反馈。 Dockable panels, separate windows, linked crosshairs, and configurable visual and audio cues.

## 平台 · Platform status

| 平台 · Platform | 状态 · Status |
| --- | --- |
| macOS | 已验证桌面构建与运行，支持原生音效。 Desktop build and runtime verified, with native audio. |
| Windows / Linux | 待验证应用构建和界面，当前无音效后端。 App builds and UI still need validation. Audio backend pending. |

## 从源码运行 · Run from source

在 macOS 上准备当前稳定版 Rust 和 Xcode 工具链。 On macOS, use the current stable Rust toolchain and Xcode developer tools.

```sh
git clone https://github.com/tiny-vc/TrendChord.git
cd TrendChord
cargo run --locked --features desktop --bin price-action-desktop
```

```sh
cargo test --locked --features desktop
```

实时行情依赖所在地能访问币安公开接口。 Live market data requires access to Binance's public endpoints from your location.

## 开发与许可 · Development and license

欢迎通过 Issues 反馈问题或提议功能。提交问题时请注明系统版本和复现步骤。 Issues and feature proposals are welcome. Include your OS version and steps to reproduce a bug.

- [开发规划](docs/开发规划.md)
- [MIT License](LICENSE)
