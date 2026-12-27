# Stocks

`byo-stocks` shows what shares, funds, currencies and crypto cost: lists of them with small charts, and a page for each with a larger one.
It is only an app, as nobody else needs prices, and nothing goes on without its window.

## What is sent to whom

| What | To whom | When |
|---|---|---|
| Which coins are in the list that is shown, the one that is looked at, what someone searches for, and the currency | `api.coingecko.com` | when someone opens the window, comes back to it or chooses something, and what is there is older than 5 minutes (charts: 10 minutes to 12 hours). Never by the clock |
| Nothing but that someone wants the rates. The file has all currencies | `www.ecb.europa.eu` | once each working day after 16:15 in Frankfurt, while there are currencies in the list and the window is open. The long file only for charts of a year and more, once a month |
| The symbols in the list, what someone searches for, and their key | `www.alphavantage.co` | once each working day for a symbol, after the exchanges in New York have closed, and once every 6 days for charts of a year and more |

All see the address of the computer on the network, as every server does, and `byo-stocks/<version> github.com/byo-os/byo-os`.

- **Nothing is sent before someone has agreed**, to each of the three by itself. The answer is only for the server that was named in the
  question. Settings can undo it.
- Nothing is sent while someone types, only with Enter. Currencies are found here.
- Everything goes over HTTPS, and only to these computers: nobody can send us on to another one.
- Requests are made with the program `curl`, which gets the address over stdin, so others don't see it, or the key in it, in the list
  of processes. Addresses and what Alpha Vantage says is wrong are never in the log, as the key can be in both.

## Sources

Each is one file in `src/sources`, with one `Source`: what it can be asked, how old the answers may be, how many questions it takes,
and how to read them. `sources::of` says which one a kind has. The rest doesn't know who they are, except for the words in `sheets.rs`,
`settings.rs` and `known.rs`. **Whoever adds or exchanges one has to read its terms and say here how they are met.** Whoever ships BYO/OS
has to read them as well. This is how they were in December 2026.

### Crypto: CoinGecko

[Terms](https://www.coingecko.com/en/api_terms), [the public API without a key](https://docs.coingecko.com/docs/keyless-public-api).

| They want | Here |
|---|---|
| about 5 requests a minute at most, and none by the clock | at most 4, and only if someone does something. All coins are in one request, with the line of the last week |
| slower after `429` | a minute, twice as long each time, up to 6 hours, or what `Retry-After` says |
| “Powered by CoinGecko”, close to the prices and with a link | below each page, and at the end of the list. Their logo isn't used |
| what is kept is refreshed at least every 24 hours | whenever someone looks. Something older is shown with its time |
| access isn't passed on or sold | Stocks has no way to export or share prices |

They call it a way to try things out, for prototypes and open source, and *don't recommend it for production*: it can be slow or
refuse at any time. There are only charts of up to a year.

### Currencies: European Central Bank

[Reference rates](https://www.ecb.europa.eu/stats/policy_and_exchange_rates/euro_reference_exchange_rates/html/index.en.html), once
each working day. They are free, with the bank as the source, for information only, and not meant for transactions. The page says all of
that. All rates are for a euro: those between others are computed here.

### Shares and funds: Alpha Vantage

[Terms](https://www.alphavantage.co/terms_of_service/), [limits](https://www.alphavantage.co/support/).

- Everybody needs a key of their own, which is free and has 25 requests a day. We must not ship one.
- It is for *personal, non-commercial use*. Their terms count as commercial, among others, whoever uses it for a company or works for a bank
  or broker. The question for the key says so in short.
- Prices are those at the end of a trading day. So each symbol takes one request a day, for its price and charts of up to 3 months. Refresh
  doesn't ask again before there can be something new. With more than 25 symbols, the last ones come on another day.
- The prices of single days aren't adjusted, so there is a jump in the charts of up to 3 months if shares were split in that time. The longer
  ones are adjusted for splits and dividends. The free key has no better ones.

**Finnhub** was considered, too: its [terms](https://finnhub.io/terms-of-service) also allow personal use only, forbid passing on data, and want all
of it deleted at the end. It has newer prices for free, but no charts.

## Files

- `~/.local/share/byo-os/stocks/lists.json`: the lists
- `~/.local/share/byo-os/stocks/alpha-vantage.key`: the key. It isn't with the passwords, as only programs that may read *all* of those get any
- `~/.cache/byo-os/stocks/`: the last answers. What nobody has looked at for 60 days goes

Only the user can read any of them.

## Settings

In the domain `stocks`:

| Key | Default | Meaning |
|---|---|---|
| `currency` | `usd` | what crypto and other currencies are compared with |
| `gains` | `green` | the color of what went up. `red` is usual in East Asia |
| `range` | `month` | the last one that was chosen for a chart |
| `alpha-vantage-allowed`, `ecb-allowed`, `coingecko-allowed` | `ask` | the name of the server that may be asked |
