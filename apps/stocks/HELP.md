<!-- org.byo.Stocks | org.byo.Stocks | stocks, shares, funds, etf, currency, exchange rate, crypto, bitcoin, market, prices, finance -->
# Stocks

Follow the prices of shares, funds, currencies and crypto. Prices are for information only, not for trading.

## Add a symbol

1. Press ⌘N.
2. Choose *Shares and funds*, *Currencies* or *Crypto*.
3. Enter a name or symbol, such as IBM, USD/EUR or Bitcoin, and press ↩.
4. Choose *Add* next to a result.

Before Stocks gets prices online for the first time, it asks you. It asks for shares, currencies and crypto separately.

## Get prices of shares and funds

Shares and funds require a key from Alpha Vantage, which is free for personal, non-commercial use.

1. Choose *File › Alpha Vantage Key…*.
2. Choose *Get Free Key* to open the website of Alpha Vantage.
3. Paste the key, and choose *Save*.

The key allows 25 requests a day, so prices are updated once each trading day after the market closes. If you follow more than 25 symbols, some are updated on a later day.

## Read the chart

Select a symbol, and choose a time range above the chart. Hold the pointer over the chart to see the price at that time.

Press ⌘R to refresh, or pull the page down with a touchscreen or touchpad. Prices that can’t be newer yet aren’t requested again.

## Keep symbols in lists

| Keys | Action |
|---|---|
| ⇧⌘N | New list |
| ⌥⌘↑ and ⌥⌘↓ | Move a symbol up or down |
| ⌘⌫ | Remove a symbol |
| ⌘Z | Undo |

You can also drag symbols to change their order. If you have several lists, choose one at the top of the sidebar or in the menu List.

## Change the currency and colors

Press ⌘, to choose the currency for crypto and exchange rates, and whether gains are green or red.

## See prices in Control Center

Add the [widget](help:widgets) Stocks to see one of your lists. It only asks sources that you have allowed.

## What is sent to servers

| Prices | Server | What it gets |
|---|---|---|
| Shares and funds | Alpha Vantage | The symbols you follow or search for, and your key |
| Currencies | European Central Bank | Nothing about which currencies you follow |
| Crypto | CoinGecko | The coins you follow or search for, and your currency |

Each server also gets your IP address and the name of the app. Nothing is sent before you agree, or while Stocks is closed. To stop getting prices, press ⌘, and choose *Ask first* under Privacy.
