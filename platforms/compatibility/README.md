# Portable app compatibility

Start with the [app inventory](apps.md) to find controls or services worth
porting. Then choose a [user operation](flows.md) to test on each host.
The inventory measures demand. Only an executed test can demonstrate that
an operation works. See [standalone browser coverage](../web/COVERAGE.md) for implemented subsets and evidence.

For property-level gaps, see the [web audit](web-audit.md) and [generated matrix](web-properties.md).

## Reproduce

From the repository root with Python 3.11 or newer, using only its standard library:

```sh
python3 platforms/compatibility/inventory.py --app editor
python3 platforms/compatibility/inventory.py > /tmp/byo-apps.json
python3 platforms/compatibility/inventory.py --write
python3 platforms/compatibility/inventory.py --check
python3 -B platforms/compatibility/test_inventory.py
```

The JSON contains a provider map and a record per crate, keyed by app directory.
Each record gives the Cargo package name and the first source location for
each finding in path and line order. Locations are relative to the repository
at the scanned revision. The Markdown table summarizes the same findings
without source locations. `--check` verifies the table and requires a
representative workflow for every app, including newly added crates.

## What is measured

The scanner reads each `apps/*/Cargo.toml` and Rust sources in its `src`
tree. It skips auxiliary binaries, conventional test files, common inline
test modules and full-line comments. It reads daemon registrations from
the services' `#claim`, `claim` and `claim_many` declarations.

- **Objects** cover registered types detected in page and emitter calls,
  selected kit helpers and additional objects such as clipboard and menus.
  The totals count distinct app crates, including feature-specific frontends.
- **Request** and **message** show method names. **Ask** is a separate
  category for likely request wrappers, which can also refer to local UI.
  Dynamic arguments are flagged where detected.
- **Observes** includes literal subscriptions and `OBSERVED` declarations.
  **Targets** lists selected named service constants.
- **Tools** includes literal process launches, component lookups and some
  app wrappers. **Host signals** flag file, process, thread, socket, GPU
  and image-upload references for platform review.

These are lexical matches. They can include inactive features, dependencies
of alternate frontends or unrelated methods with matching names. They
can miss generated commands, renamed helpers, dynamically computed values,
library internals and tools invoked behind a daemon. For example, Calculator's
file access is used by its desktop frontend while Web uses browser storage.
Inspect the source locations and trace actual command batches before deciding
a port is blocked. No entry claims that the app compiles on any given target.

## Browser fallback plan

The [WASIX host](../web/wasix/README.md) builds the apps as separate worker
processes. See [workflow evidence](flows.md) for tested operations.

1. Preserve the app's BYO protocol. For files, use user-selected data and
   origin-scoped storage. Never treat a browser filename as a trusted host path.
   For media, check supported formats and handle permission denial and cancellation.
2. For a local CPU task without a browser API, prefer an existing in-process
   library compiled for WebAssembly. For a command-line dependency, assess a
   WASI or WASIX guest in a worker. Verify the license, guest imports, memory
   limits, cancellation, input and output formats and offline packaging first.
   Mount only explicitly provided virtual data. This inventory adds no guest
   runtime, downloaded executables or network proxy.
3. If an operation needs a real host session, device or privileged service,
   require an authorized endpoint or native adapter. A guest cannot grant
   raw disk, host process, cross-origin or system clipboard access to a page.
   Make unavailable operations visible and return an error to the app.
4. Run the same workflow against desktop, browser and native adapters.
   Record the app revision, host, inputs, expected output and actual result.
   Include reload, cancellation and denied-access paths. Distinguish tests
   of a mocked service from tests of the real service. Extend the initial
   workflow list as features are verified. A single smoke test per app
   cannot establish complete functional parity.
