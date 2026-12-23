# module-cycle

Sibling modules that use each other in a circle. None of them can be understood, tested or moved without the others.

**Languages** — TypeScript, JavaScript, Python and Rust. The Go compiler already rejects import cycles between packages.

**Trigger** — Code in one module names something written in a sibling, directly or through others, and the sibling names something of the first. Modules are compared with their siblings: a file or directory in TypeScript and Python, a `mod` in Rust. What modules inside them use counts too. Test code does not.

```text
error[module-cycle]: 3 modules in `shop/src` use each other in a circle
  --> src/checkout/submit.ts:9:1
  = note: this change adds 1 of the 3 edges: `checkout` → `pricing`
```

## What to do

Look at what the edge carries, not only at its direction.

- **One value.** Pass it in. If `checkout` only needs a quoted total, its caller can ask `pricing` for it.
- **A shared type or constant.** Move it to the module that both already use.
- **Two halves of one idea.** Merge them.

## When an exception is reasonable

- Generated code whose layout you do not control.
- A cycle you are taking apart, when this change needs one more edge for a while. Name the owner and the end in the reason.

[Allow the edge](../comparison.md#exceptions), not the cycle.

## Limitations

- **Type-only imports count.** `import type` and `if TYPE_CHECKING:` make no cycle at run time, but a reader still needs both modules.
- **TypeScript constants are missed.** An edge whose only use is an exported constant that is not a function is not seen.
- **Packages are not compared.** Two workspace packages that import each other are not reported by this rule.
- **Names are resolved from syntax.** A dependency through reflection, dependency injection or a string is not seen.

Measured on public repositories, every reported cycle was real: see the [scorecard](../../benchmarks/README.md).
