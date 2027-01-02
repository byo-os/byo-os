# Fields for numbers, codes, choices and tokens

Besides [`text-field`](../../system/compositor/INPUT.md#text-fields), the text daemon draws two more kinds of fields, `combo-box` and `token-field`. They take the
same props and messages. All of them can have a *form*: what can be in them, such as a number or the number of a passport.

```
+text-field price format=currency currency=EUR value=1234.5 events="change"
+text-field id format="br.cpf br.cnpj" events="change"
+combo-box font options="sans=Inter\nserif=Literata" value=sans events="change"
+token-field to format=email values="ana@example.com=Ana Silva" events="change"
```

## Numbers

`format` says which kind it is:

| `format` | |
|---|---|
| `number` | Any number |
| `integer` | Nothing after the point |
| `percent` | With `%` after it. The value is the number that one sees: 12 is 12 % |
| `currency` | An amount of money, with the sign of the currency before or after it, as in the language of whoever reads it |
| `accounting` | The sign is at the start of the field and the number at its end, so that numbers below each other are in line. What is negative is in parentheses |

| Prop | |
|---|---|
| `value`, `default-value` | As programs write numbers: `1234.5`, never `1.234,50` |
| `currency` | Such as `BRL`. Without one, it is that of the region |
| `currency-sign` | `code` shows `BRL` instead of `R$`, and `none` nothing |
| `digits` | How many digits there are after the point: `2`, or `0-3` if there can be fewer. A currency has as many as it has cents |
| `separators` | With `none`, there are none between thousands, such as for years |
| `min`, `max` | Less or more than that can be typed, but is a [problem](#what-is-wrong). With a `min` of 0 or more, there is no minus |
| `step` | How much ↑ and ↓ change it, 1 if it doesn't say. With Shift, it is ten times that |
| `unit` | What is after a number, such as `km` |
| `entry` | With `cents`, digits fill it from the end, as at a till: 1, 2, 3 is 1.23 |
| `align` | `start` or `end` |

Separators come while someone types, and are those of the [region](../settings/SETTINGS.md). The point of a number pad is the decimal one, whichever that is here. What is
pasted can be written in another way, such as `1.234,50 €`.

Events have the number as the `value`, and what one sees as `text`: `!change 3 price value=1234.5 text="1,234.50"`.

## Masks

Any other `format` is one or several of the names in [`formats.toml`](../../libs/masks/formats.toml), such as `br.cpf`, `de.plate`, `iban`, `ipv4`, `mac` or `email`.
With several, what is typed says which one it is. `postal-code`, `phone`, `plate` and so on are those of a `country`, or else of the region. See
[`MASKS.md`](../../libs/masks/MASKS.md) for all of them, and for the characters of a `mask` of one's own:

```
+text-field serial mask="AAA-0000"
```

Spaces, points and so on come by themselves, and what can't be there isn't taken. The placeholder shows what is missing, unless the app has one.

Events have what one sees as the `value`, and next to it `plain`, without what the mask has added, and the `format` that it is. For cards, there is also the
`brand`: `!change 0 id value="390.533.447-05" plain=39053344705 format=br.cpf`. The app can give either of them back as `value`.

That a number has the right check digits doesn't mean that there is one like it. Only those who gave it out know that.

## What is wrong

Events have a `problem` if there is one:

| `problem` | |
|---|---|
| `incomplete` | Something is missing |
| `wrong` | The check digits are others, or there can't be one like that, such as `300.1.1.1` |
| `too-small`, `too-large` | It is beyond `min` or `max` |
| `missing` | There is nothing in it, but it has the flag `required` |

Nothing is red while someone types. Once they have left the field, it has the look `field-wrong`, and a sign as well if `appearance` has
`differentiate-without-color`. The flag `invalid` does that for what only the app knows, such as a name that exists already. The app should say below the
field what is wrong.

## Combo boxes

A `combo-box` is a field with a list of values. One can choose one of them, or type something else.

| Prop | |
|---|---|
| `options` | Lines with a value and what people read, as for a `select`: `de=Germany`, or only one text for both |
| `icons` | A line with the name of an icon for each |
| `details` | A line with a second text for each, such as the address of someone. It is only shown in the list |
| `strict` | Only these. What isn't one of them goes back to what was there |
| `filter` | With `none`, the app finds what fits: it gets `!input`, and says new `options` |

The list opens with the button, with ↓, or when something is typed that fits the start of a word in it. ↑ and ↓ go through it, Enter takes what is marked, and Escape
closes it. `value` is that of an option, or the text if there is none like it. Then `text` isn't there, either.

Use a `select` if there are only a few values, and nothing else can be there.

## Token fields

What is typed into a `token-field` becomes a token with a comma, a semicolon, Enter, or when someone leaves the field.

| Prop | |
|---|---|
| `values`, `default-values` | A line for each: a value and what people read, such as `ana@example.com=Ana Silva`. With `=` in front, all that follows is the value |
| `options`, `icons`, `details`, `filter`, `strict` | What is suggested while someone types, as for a combo box |
| `separators` | What ends a token, `,;` if it doesn't say |
| `format`, `mask` | What each has to be. Others are red, and aren't refused |
| `max` | How many there can be |

`!change 0 to values="ana@example.com=Ana Silva\nben@example.com"` says all of them, with `wrong=1` if one doesn't have the right form. `!input` has as its `value` what
is being typed, such as to look for people. `Ana Silva <ana@example.com>` becomes a token with that name, and several that are pasted become several tokens.

Backspace at the start selects the last one, and another one removes it. The arrows go through them, with Shift to select several, which can be copied and cut. A double
click makes one text again. The same value is never there twice.

The right button, or a finger that is held on one, opens the menu to cut, copy or deselect those that are selected.

## How it works

- [`amount.rs`](src/amount.rs) is for numbers, [`form.rs`](src/form.rs) for these and masks, and [`choices.rs`](src/choices.rs) for lists and tokens.
- An edit goes through the form before it happens, and only what is different is one in the history. So undoing it goes back to what one has seen.
- The list is a [passive popup](../popups/POPUPS.md#while-someone-types), as the focus stays in the field.
- In a browser, the text is in an `<input>`, which has changed already when the daemon gets to know about it. It answers with the text as it should be, and with where the caret is.
