# TrendChord

[简体中文](README.md) | **English**

TrendChord is a native desktop workspace for live crypto price action and order-flow analysis, built with Rust and GPUI. It uses Binance Spot and USDT perpetual public market data without an API key.

## Screenshots

![Order-flow workspace showing candles, footprint, market depth, and structure events](docs/screenshots/trendchord-workspace.png)

![Trade bubble close-up with a red pulse marking a large aggressive sell](docs/screenshots/trendchord-trade-bubbles.png)

- [View the liquidity heatmap and trade bubbles in the same workspace](docs/screenshots/trendchord-liquidity-and-bubbles.png)
- [Watch the 11-second motion demo (MP4)](docs/screenshots/trendchord-motion-demo.mp4). The built-in demo shows trade pulses and synchronized updates across the candle chart, footprint, liquidity heatmap, and liquidation timeline.

## What you can monitor

| View | What it shows |
| --- | --- |
| Price chart and trend context | Multi-timeframe candles, volume, swing structure, trends and ranges, support and resistance, candle patterns, and anchored VWAP |
| Structure events | Intrabar boundary crosses, confirmed closes, retests, failed breakouts, and structure reversals. Select an event to inspect its candle, trigger price, and boundary |
| Order flow | Footprint splits aggressive buys and sells by time and price level. Delta/CVD tracks their difference, bubbles show trade time, price, and size, and volume profile shows where volume concentrates |
| Market depth and liquidity heatmap | Current bids, asks, spread, and book imbalance, plus changes in resting liquidity and the midpoint over time |
| Perpetual monitor | Open interest, funding, mark and index prices, and observed liquidation snapshots |

Price-action rules distinguish intrabar candidates from close-confirmed events. Swing confirmation, zone tolerance, and breakout buffers are configurable, as are chart overlays. See the [development plan (Chinese)](docs/开发规划.md) for rule definitions and implementation details.

## Run from source

The desktop app has been verified on **macOS**. With current stable Rust and the Xcode developer tools installed, run:

```sh
git clone https://github.com/tiny-vc/TrendChord.git
cd TrendChord
cargo run --locked --features desktop --bin price-action-desktop
```

Windows and Linux builds and UI still need validation. Native audio is currently available on macOS.

## Getting started

1. Open the pair selector in the top toolbar, choose Spot or USDT perpetuals, and search for an asset or trading pair. A new workspace starts with BTC/USDT Spot.
2. Choose **Order flow workspace**, **Multi-timeframe**, or **Price chart focus** from **Layout**. Add views from **Panels**, drag panel headers to move them, and drag dividers to resize them. Use **⋯ → Detach to new window** to give a panel its own window.
3. Hover over the price chart for crosshair readouts, drag to pan, and scroll to zoom. Select **Go live** to return to the latest bar after browsing history. Panels for the same market and pair can share the crosshair time.
4. Use the order-flow selector to switch between footprint, volume delta, trade bubbles, and volume profile. The order-book selector switches between market depth and its historical heatmap.
5. Switch the app between English and Simplified Chinese in **Settings → General → Language**. The change applies to open windows immediately and is saved. Use **Settings → Motion → Open effects demo** to try the built-in scenarios.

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
