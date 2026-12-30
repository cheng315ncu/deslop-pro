# Rule guide

Run a single rule with `deslop --rule module-cycle`. Repeat `--rule` to combine rules. See [comparison and exceptions](../comparison.md) for how to handle existing findings.

## module-cycle

Modules that use each other in a circle cannot be read, tested or moved one at a time. [Trigger, limitations and exceptions](module-cycle.md)

![module-cycle: before, modules kinds and socket use each other, though listen, Stream::new and BACKLOG_MOST only form a chain; after, BACKLOG_MOST moves into kinds and only socket uses kinds](../figures/module-cycle.svg)


## tangle

![tangle: before, Tasks in kernel and Timers in its child module timers know each other, with no module cycle; after, tick in kernel calls both and Timers no longer knows Tasks](../figures/tangle.svg)

## field-leak

![field-leak: before, functions in sched push to, index and bump the items and head of RunQueue; after, they call push, pop and backlog, and only RunQueue works on its fields](../figures/field-leak.svg)

## shallow-module


![shallow-module: before, app calls 9 of the 15 functions of store; after, it calls new, load and summary, and the rest are hidden behind them](../figures/shallow-module.svg)

## time-in-test

A test that sleeps or reads the clock is guessing at a timing the interface doesn't tell it.

![time-in-test: before, the test drains starts its work and sleeps 100 ms, hoping the work is done; after, it joins the thread the work runs on and waits exactly as long as the work takes](../figures/time-in-test.svg)
## pass-through-chain

`quote → calculate → total` adds two forwarding calls before `total` does the work. The report names every step. A single forwarder, or a function that checks the input before it delegates, does not start a chain.

## boolean-trap

A signature with three or more positional booleans or eight or more parameters
is hard to read at the call site. Give related flags names in an options type,
for example `export(path, ExportOptions { overwrite: true, ..Default::default() })`.

## feature-envy

A function that adds together four distinct measurements from another module and uses none of its own module's items may belong with those measurements. The rule requires at least four distinct items from that target and two thirds of the function's distinct uses to point there. Repeated uses of one member count once. [Trigger, limitations and exceptions](feature-envy.md)

## hollow-test

A test should check behavior it actually exercises. For example, calling `total(3)` and asserting `true` passes even if `total` returns the wrong value. Assert the result instead, as in `assert_eq!(total(3), 4)`. Recognized test assertions may also check a production error or a mock that production code uses.

## parrot-comment

Adjacent comments such as `// Increment retry count.` above
`retry_count += increment;` repeat what readers can already see. Use a
comment to explain why the scheduler needs that retry.

## silent-fallback

A broad error path substitutes a default and hides the failure. For example, `text.parse::<u32>().ok().unwrap_or(0)` makes invalid input indistinguishable from a valid zero. Return the parse error or handle the specific failure that makes a default appropriate.

## structural-clone

Long functions in different files that repeat the same operators, control
flow, and external references tend to drift as their copies change. A pair
of 25-line ledger calculations with renamed locals and different limits can
usually share one calculation that takes the limit as an input.

## swallowed-error

A fallible operation loses its error when it is assigned to a discard pattern, or when its handler only logs or exits. For example, `let _ = text.parse::<u32>();` discards the parse error. Return the error with `?` or handle it where you have enough context to recover.

## tramp-data

`draft(options) → arrange(settings) → layout(config) → print(config)` carries one parameter through three calls before the last function uses it. Each call must resolve to a workspace function, and the intervening functions must pass the value unchanged. Other arguments can change on the way.

## junk-drawer

This rule reports modules with at least eight disconnected groups of entities that callers use from at least two other modules. A shared type or helper can connect the entities into one group.

## speculative-abstraction

This rule reports internal contracts such as a private trait backed by only one type. Concrete test doubles count as implementations, and public contracts are exempt.

## thin-wrapper

This rule reports types such as a facade with four public methods, three of which simply read fields or forward calls.

## wide-directory

A directory with more than 15 immediate source files and source-containing subdirectories is hard to scan. Group related files by responsibility.

## long-file

A source file exceeds 2,000 lines. Blank lines, comments and tests count. Look for responsibilities that can move together.
