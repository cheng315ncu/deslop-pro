# feature-envy

A function that works mostly with another module's or type's items and with none of its own. It may belong with them.

**Languages** — Rust, TypeScript, JavaScript, Go and Python.

**Trigger** — At least four distinct items of one owner, which are at least two thirds of the distinct items the function uses, and nothing from its own module or type. Repeated uses of one item count once. Trait implementations and tests are left out.

**Not reported** — A function that returns a formatted string made of several owners' values. Putting them together is the caller's work. Locals that only hold the parts and comments around the string change nothing. A local that the function also computes or decides with does.

## When an exception is reasonable

An adapter whose purpose is to translate one other module, kept apart so that the module does not know the outside format.

## Limitations

- **Rust: an imported macro named `format`** (`use crate::text::format;`) is taken for the standard one, so a function that does real work through it can be missed. The syntax does not say whether such an import is a macro or a function. A `macro_rules! format` in the same file is recognized.
- Formatting is recognized in the returned expression only: `format!`, `fmt.Sprintf`, template strings and f-strings.
