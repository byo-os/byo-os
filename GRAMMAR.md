# BYO/OS Command Grammar

PEG grammar for the BYO/OS command language. The scanner extracts the
payload between `ESC _ B` and `ESC \`; this grammar defines the
structure within that payload.

```peg
# -- Top level --

batch      = whitespace? (command whitespace?)*
command    = upsert | destroy | patch | event | pragma | request | response

# -- Comments (stripped by lexer, not part of command stream) --

comment       = line-comment / block-comment
line-comment  = '//' [^\n]*
block-comment = '/*' (block-comment / [^*] / '*' [^/])* '*/'

# -- Object operations --

upsert     = '+' type id prop* children?
destroy    = '-' type id
patch      = '@' type id prop* children?
children   = '{' whitespace? (slot_block | command whitespace?)* '}'
slot_block = '::' slot_name whitespace? '{' whitespace? (slot_block | command whitespace?)* '}'
slot_name  = [a-zA-Z_][a-zA-Z0-9_:-]*

# -- Events --

event      = '!' (ack | other_event)
ack        = 'ack' type seqnum prop*
other_event = type seqnum id prop*

# -- Pragmas (fire-and-forget, no sequence numbers) --

pragma     = '#' (claim | unclaim | observe | unobserve | redirect | unredirect
             | handle | unhandle | tap | untap | other_pragma)
claim      = 'claim' types
unclaim    = 'unclaim' types
observe    = 'observe' types
unobserve  = 'unobserve' types
redirect   = 'redirect' id
unredirect = 'unredirect'
handle     = 'handle' handle_targets
unhandle   = 'unhandle' handle_targets
tap        = 'tap' tap_targets
untap      = 'untap' tap_targets
other_pragma = type (types | id)?
types      = type (',' type)*
handle_targets = handle_target (',' handle_target)*
handle_target  = type '?' type
tap_targets    = tap_target (',' tap_target)*
tap_target     = type '!' type

# -- Requests --

request    = '?' type seqnum id prop*

# -- Responses --

response   = '.' (expand_res | other_res)
expand_res = 'expand' seqnum children
other_res  = type seqnum prop* children?

# -- Properties --

prop       = '~' name | name '=' value | name
value      = dqstring | sqstring | negbare | bare
negbare    = '-' bare

# -- Strings --

dqstring   = '"' dqchar* '"'
dqchar     = [^"\\] | escape
sqstring   = "'" sqchar* "'"
sqchar     = [^'\\] | escape
escape     = '\\' ["'\\/nrt0e]
bare       = [^\s{}="'~\\,+\-@!?.#] [^\s{}="'~\\,!?]*

# -- Atoms --

type       = [a-zA-Z][a-zA-Z0-9._-]*
id         = [a-zA-Z_][a-zA-Z0-9_:-]*
name       = [a-zA-Z][a-zA-Z0-9_-]*
seqnum     = [0-9]+
whitespace = [ \t\n\r]+
```

## Escape sequences

Supported in quoted strings only. Bare values do not support escaping
— a backslash in a bare value is a parse error.

| Escape | Value                   |
|--------|-------------------------|
| `\"`   | literal `"`             |
| `\'`   | literal `'`             |
| `\\`   | literal `\`             |
| `\/`   | literal `/`             |
| `\n`   | newline (U+000A)        |
| `\r`   | carriage return (U+000D)|
| `\t`   | tab (U+0009)            |
| `\0`   | null (U+0000)           |
| `\e`   | escape (U+001B)         |

Unrecognized escape sequences (e.g. `\q`) are parse errors.

Always write ESC as `\e` inside values: a raw ESC followed by `\` ends the
APC sequence.

## Structural notes

- **Nesting limit.** Children, slot and response blocks can be nested at
  most 256 levels deep. Deeper input is a parse error.

- **Recursive children.** `children` is recursive in the grammar,
  enforcing balanced `{`/`}`. The parser emits flat `Push`/`Pop`
  commands in the output stream.

- **Slot blocks.** `::name { ... }` (CSS pseudo-element syntax) is a
  "slot block" — a tagged children section used for content projection
  in daemon expansions. The `::` must be immediately followed by the
  slot name (no whitespace). `::_` is the default slot (receives bare
  unslotted children). Slot blocks can appear inside any children
  block: `+dialog d { ::header { +text t } ::_ { +button ok } }`.
  Slot blocks are consumed by the orchestrator during expansion
  rewriting and never reach the compositor.

- **Children targets.** `upsert` (`+`), `patch` (`@`), and
  `response` (`.`) can have children blocks.

- **Greedy props.** `prop*` is delimited by whitespace. The parser
  greedily consumes props until it hits a character that starts a
  new command (`+`, `-`, `@`, `!`, `?`, `.`, `#`, `{`, `}`) or end-of-input.

- **Whitespace.** Mandatory between tokens, except immediately after
  operator characters (`+`, `-`, `@`, `!`, `?`, `.`, `#`) and around braces
  (`{`, `}`).

- **Anonymous ID.** The `id` rule includes `_` for anonymous objects
  (valid only in `upsert`).

- **Qualified IDs.** The `id` rule includes `client:id` form for
  cross-client references used by daemons and the orchestrator.

- **Bare values and operators.** Operator characters (`+`, `@`, `!`,
  `?`, `.`, `#`) cannot start a bare value — they are always parsed as
  command operators at a token boundary. Most are valid mid-value
  (e.g. `notes-app`, `w-64`, `a+b`, `com.example.foo`), except `!`
  and `?` which also terminate bare words (to support `type?request`
  and `type!event` syntax in `#handle` and `#tap` pragmas). To use a
  value that starts with an operator character, quote it: `value="+5"`.

- **References to texts.** A bare value that is exactly `$t(id)`, in a prop for
  text such as `label`, stands for the text of that `t`. In quotes it is an
  ordinary value: `label="$t(id)"`. So whoever writes a value that looks like
  one has to quote it.

- **Negative values.** `-` is special-cased in value position: after
  `=`, a `-` immediately followed by a bare word is parsed as a single
  negative value (e.g. `x=-91.4`, `translate-x=-100`). At the top
  level, `-` still starts a destroy command (`-view id`). Quoting
  also works: `x="-91.4"`.

- **Event dispatch.** The `event` rule tries `ack` as a keyword first,
  then falls back to `other_event` for all other event types (both
  built-in like `click` and third-party like `com.example.spell-check`).

- **Pragma commands.** `#` is the sigil for fire-and-forget stream
  pragmas — they have no sequence numbers and no responses. `#claim`,
  `#unclaim`, `#observe`, `#unobserve` manage subscriptions.
  `#redirect` and `#unredirect` control passthrough routing to TTY
  entities.

- **Request simplification.** The `request` rule now only handles
  generic/custom requests (`?kind seq target props`). Subscription
  commands have moved to `pragma`.

- **Response dispatch.** The `response` rule tries `expand` first
  (which requires a mandatory children body), then falls back to
  `other_res` (with optional children).

- **Dot-qualified types.** `.` is an operator at token start but is
  valid within bare words (mid-token). So `com.example.foo` tokenizes
  as a single word, while `.expand` tokenizes as `.` operator + `expand`.

- **Comments.** `//` (line) and `/* */` (block) comments are stripped
  during lexing and never reach the parser or wire format. Block
  comments are nestable (`/* ... /* ... */ ... */`), like Rust.
  `/` remains valid mid-word in bare values (e.g. `bg-zinc-700/50`);
  the lexer only checks for `//` and `/*` at token boundaries.
