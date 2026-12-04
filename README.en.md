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

### Windows x64

Run the installer for your user account, then open TrendChord from the Start menu. This preview is unsigned. Installation and main-window launch were verified on a hosted Windows runner. [Download Windows Setup](https://github.com/tiny-vc/TrendChord/releases/download/v0.1.0-preview.3/TrendChord-0.1.0-Windows-x64-Setup.exe) · [Launch verification](https://github.com/tiny-vc/TrendChord/actions/runs/47314124639)

### macOS (Apple silicon)

Open the DMG and drag TrendChord into Applications. This preview has not been notarized by Apple. [Download the macOS DMG](https://github.com/tiny-vc/TrendChord/releases/download/v0.1.0-preview.3/TrendChord-0.1.0-macOS-arm64-Preview.dmg)

If macOS cannot verify the developer or check the app, verify the source and SHA-256 of your download. Try opening TrendChord from Applications, then go to **System Settings → Privacy & Security → Open Anyway** and confirm. If macOS reports that the app is damaged or will damage your computer, stop and check the downloaded file. [Apple Support](https://support.apple.com/en-us/102445)

[Release notes and SHA-256 checksums](https://github.com/tiny-vc/TrendChord/releases/tag/v0.1.0-preview.3)

## Chart close-ups

Select any built-in demo screenshot to open it at full size. In the app, use the selector in **Order flow** to switch between footprint, volume delta, bubbles, and volume profile. Open **Panels → Order flow signals** to inspect the evidence behind events such as divergence.

| Price action and trades | Order flow and perpetuals |
| --- | --- |
| [![Candles, range boundaries, and a failed breakout event](docs/screenshots/trendchord-structure-events.png)](docs/screenshots/trendchord-structure-events.png)<br>**Structure events** · Compare the close with the original boundary. Select the failed breakout in the event list to locate its candle. | [![Two swing lows and the bullish CVD divergence confirmation bar](docs/screenshots/trendchord-cvd-divergence.png)](docs/screenshots/trendchord-cvd-divergence.png)<br>**Bullish CVD divergence** · Price forms a lower swing low while CVD is higher. Select the signal to inspect both swings and the confirmation bar. |
| [![Footprint columns splitting aggressive buy and sell volumes by price level](docs/screenshots/trendchord-footprint.png)](docs/screenshots/trendchord-footprint.png)<br>**Footprint** · Read aggressive sell volume on the left and aggressive buy volume on the right at each price level. Outlines mark diagonal imbalances that meet the threshold. | [![Volume delta bars and CVD line](docs/screenshots/trendchord-delta-cvd.png)](docs/screenshots/trendchord-delta-cvd.png)<br>**Delta/CVD** · The upper bars show buy-minus-sell volume per period. The lower line accumulates that difference from the start of observation. |
| [![Trade bubbles with a red pulse marking a large aggressive sell](docs/screenshots/trendchord-trade-bubbles.png)](docs/screenshots/trendchord-trade-bubbles.png)<br>**Trade bubbles** · Position shows time and price, color shows aggressor side, and bubble size shows trade size. A pulse highlights a large trade. | [![Liquidity bands, midpoint, and a pulse marking a change to the ask book](docs/screenshots/trendchord-liquidity-heatmap.png)](docs/screenshots/trendchord-liquidity-heatmap.png)<br>**Liquidity heatmap** · Brighter bands show more observed resting volume. The cyan line tracks the midpoint. Gaps indicate missing observations. |
| [![Volume profile with POC, value area boundaries, and trade VWAP](docs/screenshots/trendchord-volume-profile.png)](docs/screenshots/trendchord-volume-profile.png)<br>**Volume profile** · The longest bar marks the busiest price bin, or point of control (POC). VAH and VAL mark the top and bottom of the value area. | [![Open interest, funding, mark price, and the liquidation timeline](docs/screenshots/trendchord-perpetual-monitor.png)](docs/screenshots/trendchord-perpetual-monitor.png)<br>**Perpetual monitor** · Read open interest, funding, and mark-price deviation from the index above. The timeline below shows observed liquidation snapshots. |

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

The build prerequisites depend on your platform.

- **Windows x64** uses stable Rust for `x86_64-pc-windows-msvc`, Visual Studio Build Tools with the **Desktop development with C++** workload, and the Windows SDK. Release builds compile GPUI shaders with the SDK's `fxc.exe`. [Rust MSVC setup](https://rust-lang.github.io/rustup/installation/windows-msvc.html) · [Windows packaging workflow](.github/workflows/windows-package.yml)
- **macOS** uses current stable Rust and the Xcode developer tools.

Once your toolchain is ready, launch the desktop app from source.

```sh
git clone https://github.com/tiny-vc/TrendChord.git
cd TrendChord
cargo run --locked --features desktop --bin price-action-desktop
```

The Linux desktop app still needs validation.

## Getting started

1. Open the pair selector in the top toolbar, choose Spot or USDT perpetuals, and search for an asset or trading pair. A new workspace starts with BTC/USDT Spot.
2. Choose **Order flow workspace**, **Multi-timeframe**, or **Price chart focus** from **Layout**. Add views from **Panels**, drag panel headers to move them, and drag dividers to resize them. Use **⋯ → Detach to new window** to give a panel its own window.
3. Hover over the price chart for crosshair readouts, drag to pan, and scroll to zoom. Select **Go live** to return to the latest bar after browsing history. Panels for the same market and pair can share the crosshair time.
4. Use the order-flow selector to switch between footprint, volume delta, trade bubbles, and volume profile. The order-book selector switches between market depth and its historical heatmap.
5. Switch the app between English and Simplified Chinese in **Settings → General → Language**. The change applies to open windows immediately and is saved. Use **Settings → Motion → Open effects demo** to try the built-in scenarios.

**Alert sounds on Windows and macOS** start muted. In **Settings → Sound**, choose **Glass** or **Pulse**, set the volume, and select **Preview sound**. The same panel has separate toggles for structure events, large trades, order-flow signals, and liquidations. If the preview is silent, check the app volume and your system audio output.

Select **About** at the bottom of **Settings** to see the app version and license and open the GitHub project.

## Market data coverage and local storage

- Live feeds require access to Binance's public endpoints. The workspace shows connection and backfill status when a feed is interrupted.
- Historical coverage for footprint, CVD, bubbles, and heatmaps depends on observed data and recoverable cache. Charts show coverage or gaps. Liquidation totals reflect snapshots received from Binance.
- Preferences, workspaces, drawings, and a bounded market cache are stored locally. Windows defaults to `%APPDATA%\TrendChord`. macOS uses `~/Library/Application Support/TrendChord/`.

## Development and feedback

```sh
cargo test --locked --features desktop
```

Use [GitHub Issues](https://github.com/tiny-vc/TrendChord/issues) for bugs and feature requests. For a chart issue, include your OS version, market, trading pair, timeframe, and steps to reproduce it.

For project inquiries, email [1467503496@qq.com](mailto:1467503496@qq.com).

[Development plan (Chinese)](docs/开发规划.md) · [MIT License](LICENSE)
