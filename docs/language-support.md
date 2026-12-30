# Language support

Run `deslop` in the project root. With no language flag, Deslop scans the four default frontends. Set `--lang` to choose exactly which languages to analyze. Repeat the flag or use a comma-separated list. To keep a default language in an explicit scan, name it too.

| Frontend | CLI names | Selection | Rules |
| --- | --- | --- | --- |
| Rust | `rust`, `rs` | Default | 19 |
| TypeScript and JavaScript | `typescript`, `ts`, `javascript`, `js` | Default | 19 |
| Go | `go`, `golang` | Default | 19 |
| Python | `python`, `py` | Default | 19 |
| Kotlin | `kotlin`, `kt` | Explicit, experimental | 4 |
| Dart and Flutter | `dart` | Explicit, experimental | 4 |
| C | `c` | Explicit, experimental | 4 |
| C++ | `cpp`, `c++` | Explicit, experimental | 4 |

The experimental frontends require a 0.3.0 build. The v0.2.1 binaries include the Rust shadowing fix and support only the default languages. Use `deslop --version` and `deslop --help` to check which binary you are running.

```sh
deslop --lang kotlin --list-files --json
deslop --lang dart --base origin/main --rule module-cycle
deslop --lang c,cpp --json
deslop --lang rust --lang kotlin,dart,c,cpp --base origin/main --sarif
```

## Interpreting the result

* Start with `--list-files`. It exits with 0 on a successful inventory. JSON includes `schema_version`, `count` and a sorted `files` array. Each entry gives the source path, language, module, test flag, physical lines, resolved references and lookup counts. `lookups` is null for default frontends. Lookup attempts can include external names and repeat the same reference. They do not measure recall.
* A scan exits with 0 for a clean result, 1 for findings and 2 for an error. Experimental coverage, skipped combinations and recoverable parse errors go to stderr. Keep stderr separate when saving JSON or SARIF. Inspect warnings even on a clean scan.
* A single experimental language rejects unsupported rule requests. Mixed-language scans skip unsupported combinations with a warning. A selection involving experimental languages fails if no selected rule has matching files. A successful mixed scan can have incomplete coverage.
* `--list-files` cannot be combined with `--base`, `--allow`, `--update-allow` or `--sarif`. For a comparison, remove the inventory flag and use the same language selection for both revisions. See [comparisons and exceptions](comparison.md).
* Inventory and full scans of the experimental languages need no project toolchain on PATH. `--base` needs Git and the base history. Deslop reads manifests and local sources without running Gradle, Maven, CMake, compiler commands or package scripts. It does not fetch dependencies.

## The four experimental checks

| Rule | What Deslop checks |
| --- | --- |
| [long-file](rules/README.md#long-file) | More than 2,000 physical lines in an included source file. |
| [wide-directory](rules/README.md#wide-directory) | More than 15 immediate files and subdirectories represented by the included paths. |
| [module-cycle](rules/module-cycle.md) | A closed path of resolved uses across modules. Imports or includes alone do not establish a use. Inspect the reported edges and call sites. |
| [boolean-trap](rules/README.md#boolean-trap) | At least three positional Boolean parameters or more than seven parameters in total on a recognized production signature. Named Dart parameters count only toward the total. |

All four frontends skip the other 15 checks. Keep these results advisory. The [replay results](../benchmarks/languages.md) include code that can be missed and examples of test helpers classified as production. Test files can contribute to the physical layout even when they do not contribute production signatures or dependencies.

## Project boundaries

The source walker respects ignore files, skips hidden entries and does not follow symlinks. Typical output directories such as `build`, `target`, `out`, `vendor`, `node_modules`, `Pods` and CMake build directories are excluded. A package named `build` under Dart's `lib/` or Kotlin's `src/…/kotlin/` or `src/…/java/` is still a source package. Source text accepts a UTF-8 BOM. Invalid UTF-8 is decoded with replacement characters. A syntax tree nested beyond 256 levels stops the scan with status 2 before recursive analysis or an allow-file update.

### Kotlin

Scan a Gradle or Maven checkout or a directory of `.kt` sources. Static Gradle settings, Kotlin DSL and Maven manifests help locate project boundaries. Build scripts are metadata. The declared package determines the namespace, even if the filesystem layout differs. A build module and package can appear as `@kotlin.app.com.example.data`. Tests include Android and multiplatform test source sets.

The resolver handles imports and aliases, file and module visibility, shadowing and unambiguous receiver types. Gradle code is never evaluated. Java sources, generated types, complex overloads, dynamic build configuration and platform-specific `expect`/`actual` selection can leave edges unresolved.

### Dart and Flutter

Use the root of a package or workspace. Deslop reads local `pubspec.yaml` files, resolves relative and in-workspace `package:` URIs, and accounts for aliases, filtered exports and library privacy. A library and its parts share a module such as `@dart/shop/lib/cart`. Diagnostics keep the physical path and line of the use. Directories such as `test/`, `integration_test/` and `test_driver/` are treated as tests.

Generated `.g.dart` and `.freezed.dart` files are excluded. Missing generated symbols, SDK or external libraries, conditional imports, dynamic dispatch and ambiguous extensions limit resolution. A helper for tests shipped under `lib/` can be treated as production. Select Kotlin, C or C++ separately or in the same command for platform code. Deslop does not infer FFI or platform-channel edges.

### C and C++

Use `--lang c` for `.c`, `--lang cpp` for `.cc`, `.cpp`, `.cxx`, `.hh`, `.hpp` and `.hxx`, and `--lang c,cpp` for a mixed checkout. Source directories form modules such as `@native/src`. Within a project with translation units, a plain `.h` must be reachable through a recognized local include. Other plain headers may be absent from the inventory. Check stderr for a count and an example path. A partial native scan preserves shared header exceptions when it omits the other language. Use `--lang c,cpp --update-allow` with an allow-file path to retire them after a fix. For a directory containing only `.h` files, choose one language explicitly. A shared physical header appears once in the mixed inventory.

The resolver uses local includes and static hints from CMake, Makefiles and `compile_commands.json` where available. It can match a declaration to a unique definition, including an out-of-line C++ method. It distinguishes file-local C functions and handles explicit C linkage conservatively. It does not run the preprocessor or compiler. Build conditions, macro-generated code, unresolved function pointers, overloads, template instantiation and virtual dispatch can hide dependencies.

## Default rule coverage

The [19 rules](rules/README.md) use the following evidence. Coverage varies with the available source and each language's syntax. Check the [accuracy measurements](../benchmarks/README.md) before using a rule to block a change.

| Checks | Required evidence and limitations |
| --- | --- |
| `long-file`, `wide-directory` | Discovered source files and directories. Generated or excluded files change the counts. |
| `module-cycle`, `tangle` | Resolved dependencies. Go rejects package import cycles at compile time. See [cycle limitations](rules/module-cycle.md). |
| `field-leak`, `shallow-module`, `junk-drawer`, `thin-wrapper` | Ownership, member visibility and observed uses. Unresolved receivers limit coverage. |
| `feature-envy`, `pass-through-chain`, `tramp-data` | Resolved owners and argument flow. See [formatted returns](rules/feature-envy.md). |
| `boolean-trap`, `speculative-abstraction` | Signatures and declared contracts. Untyped JavaScript lacks TypeScript interfaces. An untyped positional flag without a Boolean default may be missed. |
| `parrot-comment`, `structural-clone` | Comments and syntax patterns. Clones are compared within language groups. |
| `time-in-test`, `hollow-test` | Recognized tests, clocks and assertions. A custom framework may require new patterns. |
| `silent-fallback`, `swallowed-error` | Explicit error paths. Rust and Go have dedicated scanners. Python and TypeScript use handler patterns. |

The [grammar tests](../tests/grammar.rs) use production dependencies. The [four small projects](../tests/fixtures/languages/README.md) exercise full scans and a two-revision comparison on every supported release platform.
