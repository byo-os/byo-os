# Masks

`byo-masks` knows what numbers and addresses look like, so that a field can put in the dots and dashes, and notice a wrong digit. The
[`text-field`](../../system/compositor/INPUT.md#masks) of the text daemon uses it, and so can everything else in Rust.

```rust
let shape = Shape::new("br.cpf br.cnpj", "", "BR")?;
shape.fit("3905334", 7)        // 390.533.4, with the caret at the end
shape.problem("390.533.447-06") // Some(Problem::Wrong)
shape.plain("390.533.447-05")   // 39053344705
```

## What a mask is

| | Stands for |
|---|---|
| `0` | a digit, in any script; the result has 0 to 9 |
| `A` | a letter, which becomes a capital one |
| `*` | a letter or digit |
| `H` | a hexadecimal digit |
| `[A-HJ-N0-9]` | one of these, or with `[^…]`, anything else. `\s` is white space. |
| `{4}`, `{1,3}` | the one before, so many times |
| `\` | the next one stands for itself |
| anything else | itself |

What stands for itself comes once something follows it. Signs that are somewhere else are left out, and letters that have no place aren't taken. If there are several masks, it is
the first one where the least has to be added. A caret stays after the character that it was after.

## Formats

They are in [`formats.toml`](formats.toml), and have names such as `br.cpf`, `de.plate` or `mac`. What each country has in a form of its own can also be named without the country:
`phone`, `plate`, `postal-code`, `vat`, `tax-id`, `person-id` and `company-id` are those of the country that is given, and the first one if it has several.

- Numbers and addresses: `ipv4`, `ipv4-mask`, `ipv4-cidr`, `ipv6`, `ipv6-cidr`, `mac`, `eui64`, `port`, `port-forward` (`2222:22` or `5353:53/udp`), `hostname`, `email`, `url`, `website` (also without `https://`), `uuid`, `semver`, `asn`, `hex-color`, `imei`, `iccid`
- Money: `iban`, `bic`, `card` (whose brand is found by its first digits), `card.expiry`, `card.cvc`, `sepa-creditor`, `br.boleto`
- Codes: `isbn-13`, `isbn-10`, `issn`, `ean-13`, `ean-8`, `upc-a`, `gtin-14`, `vin`, `lei`
- Others: `date`, `time`, `date-time` (ISO 8601), `coordinates`
- For 39 countries: numbers of people and companies, VAT, postal codes, plates and phones

`plain` gives the form for programs: only letters and digits if the signs say nothing, `+5511961234567` for phones (E.164), and the short form of RFC 5952 for `ipv6`.

## What is wrong, and what only may be

A problem is either `Incomplete` or `Wrong`, which is a digit that doesn't fit the others, or something that can't be, such as 256 in an address. Rules are only as strict as what
is published:

- Formats with `soft` are never `Wrong`, as their check digits aren't official, or known to have exceptions.
- Phone numbers in another form than usual are fine, as no list of them is complete. They can have an extension: `ext. 12`, `x12` or `,12`, which is `;ext=12` in `plain`.
- Where nobody publishes a check, such as for SSN, NINO, PAN and RFC, only the form counts.
- That a number is right doesn't mean that it belongs to anyone, or that an address exists.

## Changing them

[`sources.toml`](sources.toml) has, for each format, what it is, where that is from, since when it is like that, and examples of right and wrong ones, which the tests try. `read` says whether the
source itself was read (`ok`), only others that say so (`secondary`), or neither (`unread`). Such things change: in July 2026, Brazil began to have letters in its CNPJ. Older forms that are still
on documents go into `older`. They were all last read in January 2027.

The checks are in `numbers.rs` (digits) and `texts.rs` (everything else).
