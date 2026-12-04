# TrendChord

[简体中文](README.md) | **English**

TrendChord is a native desktop workspace for live crypto price action and order-flow analysis, built with Rust and GPUI. It uses Binance Spot and USDT perpetual public market data without an API key.

[Download](#download-and-install) · [Three live layouts](#three-live-layouts) · [Highlights](#highlights)

## Three live layouts

All three screenshots show the same BTC/USDT Spot workspace on live Binance data. Select an image to view it at full size.

**Order flow workspace** · Keep the price chart, volume profile, order book, and structure events together to see how trades and resting liquidity behave near key prices.

[![Order flow workspace with BTC/USDT candles, volume profile, order book, and structure events](docs/screenshots/trendchord-layout-order-flow.png)](docs/screenshots/trendchord-layout-order-flow.png)

| Multi-timeframe | Price chart focus |
| --- | --- |
| [![Five-minute candles alongside the one-hour trend chart and structure events](docs/screenshots/trendchord-layout-multi-timeframe.png)](docs/screenshots/trendchord-layout-multi-timeframe.png) | [![Full-window price chart with volume, key levels, and the market-state strip](docs/screenshots/trendchord-layout-focus.png)](docs/screenshots/trendchord-layout-focus.png) |
| Use the one-hour trend for context while tracking five-minute structure and events. | Give candles, volume, key levels, and market state the full window. |

## Highlights

- **Traceable price-action rules.** Distinguish intrabar boundary crosses from close confirmations, then track retests, failed breakouts, and reversals. Select an event to locate its candle and inspect the trigger price, boundary, and evidence. Swing confirmation, zone tolerance, and breakout buffers are adjustable.
- **Context across timeframes.** Project higher-timeframe key zones onto a shorter chart. Anchor VWAP to a swing, a close-confirmed breakout, or a candle you select. Charts for the same market and pair can share crosshair time.
- **Executed trades and resting liquidity.** Use footprint, Delta/CVD, bubbles, and volume profile to inspect trade direction, size, and price. Use the order book and heatmap to inspect resting orders and observed changes over time. Charts indicate the available data coverage.
- **Native multi-window workspace.** Start with a preset, then dock, resize, or detach panels. Each panel can follow the workspace pair or use its own. The app saves workspace and chart settings.
- **Visual and audio cues from live events.** Large aggressive trades, order-book changes, and structure events have distinct chart effects. Effects can be disabled. Windows and macOS offer configurable sound profiles, volume, and event toggles. Historical events restored after a reconnect remain silent.

See the [development plan (Chinese)](docs/开发规划.md) for rule definitions and implementation details.

## Download and install

Open the **Assets** section on the preview release page in [GitHub Releases](https://github.com/tiny-vc/TrendChord/releases) and choose the installer for your platform.

| Platform | Installer |
| --- | --- |
| Windows x64 | Download [Windows Setup](https://github.com/tiny-vc/TrendChord/releases/download/v0.1.0-preview.2/TrendChord-0.1.0-Windows-x64-Setup.exe) and follow the wizard. Launch TrendChord from the Start menu. This preview is unsigned. Installation and main-window launch were verified in Windows. |
| macOS (Apple silicon) | Download the [macOS DMG](https://github.com/tiny-vc/TrendChord/releases/download/v0.1.0-preview.2/TrendChord-0.1.0-macOS-arm64-Preview.dmg), open it, and drag TrendChord into Applications. This preview has not been notarized by Apple. |

If macOS says it cannot verify the developer or check the app, confirm the file came from this repository's Releases page and check its SHA-256. After trying to launch TrendChord from Applications, go to **System Settings → Privacy & Security → Open Anyway** and confirm the app-specific prompt. If macOS says the app is damaged or will damage your computer, stop and check the download and checksum. [Apple Support](https://support.apple.com/en-us/102445)

## Chart close-ups

These examples use the app's built-in demo data to show chart readouts and effects.

| Price action and trades | Order flow and perpetuals |
| --- | --- |
| [![Candles, range boundaries, and a failed breakout event](docs/screenshots/trendchord-structure-events.png)](docs/screenshots/trendchord-structure-events.png)<br>**Structure events** · Range, failed breakout, and event timeline | [![Liquidity bands, midpoint, and a pulse marking a change to the ask book](docs/screenshots/trendchord-liquidity-heatmap.png)](docs/screenshots/trendchord-liquidity-heatmap.png)<br>**Liquidity heatmap** · Resting liquidity and midpoint |
| [![Footprint columns splitting aggressive buy and sell volumes by price level](docs/screenshots/trendchord-footprint.png)](docs/screenshots/trendchord-footprint.png)<br>**Footprint** · Aggressor volumes and price-level imbalances | [![Volume delta bars and CVD line](docs/screenshots/trendchord-delta-cvd.png)](docs/screenshots/trendchord-delta-cvd.png)<br>**Delta/CVD** · Per-period delta and cumulative line |
| [![Trade bubbles with a red pulse marking a large aggressive sell](docs/screenshots/trendchord-trade-bubbles.png)](docs/screenshots/trendchord-trade-bubbles.png)<br>**Trade bubbles** · Trade direction, size, and large-trade pulse | [![Open interest, funding, mark price, and the liquidation timeline](docs/screenshots/trendchord-perpetual-monitor.png)](docs/screenshots/trendchord-perpetual-monitor.png)<br>**Perpetual monitor** · Open interest, funding, and liquidations |

[Watch the 11-second motion demo (MP4)](docs/screenshots/trendchord-motion-demo.mp4) · [Multi-chart effects scenario](docs/screenshots/trendchord-workspace.png)

## What you can monitor

| View | What it shows |
| --- | --- |
| Price chart and trend context | Multi-timeframe candles, volume, swing structure, trends and ranges, support and resistance, candle patterns, and anchored VWAP |
| Structure events | Intrabar boundary crosses, confirmed closes, retests, failed breakouts, and structure reversals. Select an event to inspect its candle, trigger price, and boundary |
| Order flow | Footprint splits aggressive buys and sells by time and price level. Delta/CVD tracks their difference, bubbles show trade time, price, and size, and volume profile shows where volume concentrates |
| Market depth and liquidity heatmap | Current bids, asks, spread, and book imbalance, plus changes in resting liquidity and the midpoint over time |
| Perpetual monitor | Open interest, funding, mark and index prices, and observed liquidation snapshots |

## Run from source

The desktop app has been verified on **macOS**. With current stable Rust and the Xcode developer tools installed, run:

```sh
git clone https://github.com/tiny-vc/TrendChord.git
cd TrendChord
cargo run --locked --features desktop --bin price-action-desktop
```

Windows x64 has a preview installer. The Linux desktop app still needs validation. Native audio is available on Windows and macOS.

## Getting started

1. Open the pair selector in the top toolbar, choose Spot or USDT perpetuals, and search for an asset or trading pair. A new workspace starts with BTC/USDT Spot.
2. Choose **Order flow workspace**, **Multi-timeframe**, or **Price chart focus** from **Layout**. Add views from **Panels**, drag panel headers to move them, and drag dividers to resize them. Use **⋯ → Detach to new window** to give a panel its own window.
3. Hover over the price chart for crosshair readouts, drag to pan, and scroll to zoom. Select **Go live** to return to the latest bar after browsing history. Panels for the same market and pair can share the crosshair time.
4. Use the order-flow selector to switch between footprint, volume delta, trade bubbles, and volume profile. The order-book selector switches between market depth and its historical heatmap.
5. Switch the app between English and Simplified Chinese in **Settings → General → Language**. The change applies to open windows immediately and is saved. Use **Settings → Motion → Open effects demo** to try the built-in scenarios. Choose an alert sound in **Settings → Sound** and select **Preview sound** to hear it.

## Market data coverage and local storage

- Live feeds require access to Binance's public endpoints. The workspace shows connection and backfill status when a feed is interrupted.
- Historical coverage for footprint, CVD, bubbles, and heatmaps depends on observed data and recoverable cache. Charts show coverage or gaps. Liquidation totals reflect snapshots received from Binance.
- On macOS, preferences, workspaces, drawings, and a bounded market cache are stored under `~/Library/Application Support/TrendChord/`.

## Development and feedback

```sh
cargo test --locked --features desktop
```

Use [GitHub Issues](https://github.com/tiny-vc/TrendChord/issues) for bugs and feature requests. For a chart issue, include your OS version, market, trading pair, timeframe, and steps to reproduce it.

[Development plan (Chinese)](docs/开发规划.md) · [MIT License](LICENSE)
