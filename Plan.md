# Deslop Pro 工程計畫｜Rust 遮蔽修復與 Kotlin、C++、C、Dart 支援

2026-12-30 · 提案，尚未實作 · 基準為 Deslop Pro [v0.2.0](https://github.com/cheng315ncu/deslop-pro/releases/tag/v0.2.0)（`6722da8`）

**先獨立修復 Rust 崩潰，發布修補版。** 接著沿用 Pro 的分析管線，逐一加入四種語言。Kotlin 和 C++ 可借用上游的探索邏輯與測試。C 共享 C++ 的檔案探索，但有自己的語法、符號與連結規則。Dart 以 library 為單位獨立實作，可在共用介面穩定後並行。

本文件安排工程交付。[既有 roadmap](docs/plan.md) 繼續管理採用、準確度與團隊試點。新語言先由使用者明確選用，通過驗收後才加入預設掃描。任何語言若只有部分規則可用，都要在 CLI 與文件中清楚列出。

| 順序 | 可交付成果 | 放行條件 |
| --- | --- | --- |
| P0 | Rust 修補版，建議版本 `0.2.1` | 兩條崩潰路徑有回歸測試，正反例與真實專案驗收通過 |
| P1 | 語言註冊、能力表、共用測試與四個 grammar 探針 | 既有四個前端輸出不變，候選 grammar 可在發布平台載入 |
| P2 | Kotlin 專案掃描 | Gradle 多模組、跨檔引用、測試來源集與同名宣告有實例 |
| P3 | C++ 專案掃描 | CMake、標頭與定義合併、跨檔呼叫、歧義降級有實例 |
| P4 | C 與 C/C++ 混合專案掃描 | 共用標頭不重報，檔案內符號不串錯，語言篩選一致 |
| P5 | Dart 與 Flutter 專案掃描 | 多 package、URI、`part` 與產生碼策略有實例 |
| P6 | 逐語言穩定化 | 差異比對、準確度、效能、安裝與回退演練通過 |

## 1. P0｜Rust 崩潰已定位

### 1.1 證據與重現方式

使用者在 ZeroClaw 的 `apps/zerocode/src/diff.rs:261`、`diff_lines_limited` 找到觸發點。以下重現只需一個沒有依賴的 Cargo 專案。本次在 Linux ARM64 以 Rust 2024 驗證，未重新掃描完整 ZeroClaw。

```sh
work=$(mktemp -d)
mkdir "$work/src"
cat > "$work/Cargo.toml" <<'TOML'
[package]
name = "shadow_repro"
version = "0.1.0"
edition = "2024"
TOML
cat > "$work/src/lib.rs" <<'RS'
pub fn f(x: Option<usize>) {
    let x = x.map(|n| n);
    let _ = x;
}
RS
cd "$work"
ulimit -c 0
"$HOME/.local/bin/deslop" --lang rust
```

對照組把參數改成 `initial_x`，右側改用 `initial_x.map(...)`，左側保留 `let x`。兩種寫法都符合 [Rust 的 let 可見範圍](https://doc.rust-lang.org/reference/names/scopes.html#pattern-binding-scopes)。下表列的是最小案例結果。訊號以行程終止原因記錄，避免與 CLI 的退出碼混淆。

| 執行檔 | 版本 | SHA-256 前 12 碼 | 遮蔽組 | 改名組 |
| --- | --- | --- | --- | --- |
| `~/.local/bin/deslop` | Pro 0.2.0 | `0334425021f3` | SIGSEGV | 0 |
| `target/release/deslop` | Pro 0.2.0 | `3f231212af3f` | stack overflow，SIGABRT | 0 |
| `~/.cargo/bin/deslop-please` | 上游 0.2.0 | `3ea6a4adad0c` | 0 | 0 |
| 上游官方 Linux ARM64 musl 封裝 | 上游 0.3.0 | `566bfd7b111e`（封裝） | 0 | 未測 |

本機也用 `let start_line = start_line.map(|line| line.max(1));` 加上丟棄結果重現。另一個獨立入口是 `pub fn f(x: Option<usize>) -> usize { let x = x.map(|n| n); x.unwrap_or(0) }`。後者改名後也回傳 0。

### 1.2 呼叫路徑與修復邊界

GDB 在兩份 Pro 執行檔上都看到第一個案例重複進入 `swallowed_error::rust::known_result`。第二個案例在安裝版反覆進入 `silent_fallback::rust::known_result`。可在上述目錄用 `gdb -q -nx -batch -ex run -ex 'bt 24' --args "$HOME/.local/bin/deslop" --lang rust` 重查。

1. [丟棄錯誤](src/treesitter/lang/error_handling/swallowed_error/rust.rs#L85) 與 [靜默回退](src/treesitter/lang/error_handling/silent_fallback/rust.rs#L65) 各自沿著 `map` 等方法回查接收者的型別來源。
2. 兩者查同一個 block 的 `let` 時只比較宣告與使用點的起始位元組。初始化式內的舊 `x` 因此能選到尚未生效的新 `let x`。循環是 `x → x.map(...) → 接收者 x → 同一宣告`。
3. [Rust 抽取階段](src/treesitter/lang/rust/extract.rs#L311) 已執行兩個掃描器。[主程式](src/main.rs#L314) 在建模後才選規則。實測加上 `--rule module-cycle` 仍然崩潰，不能作為臨時解法。短期可用 `~/.cargo/bin/deslop-please --lang rust` 做一般掃描，保留 Pro 的基準檔另行驗證。

**修復分兩個提交。** 先把兩個案例加入 [CLI 整合測試](tests/end_to_end/candidate_rules.rs)，由子行程執行編譯出的 Pro，設逾時並檢查正常退出、JSON 與規則 ID。確認修前失敗後再改實作，避免堆疊溢位中斷整個測試程序。

- 抽出共用的 Rust 區域宣告查找。在同一 block 由近到遠只考慮 `decl.end_byte() <= use.start_byte()` 的完整宣告。跳過目前宣告後繼續找舊綁定。最近的同名綁定若型別未知，停止推論，不能穿透它錯用更早的 `Result`。
- 以迴圈追蹤接收者和先前初始化式。要求每一步都移到嚴格較小的子表達式或更早的宣告。遇到重複節點或無法證實的來源就回傳未知。保留兩條規則對 `parse`、自訂方法和已知 API 的既有差異。
- 修補版限於這兩個查找器。遇到閉包參數、解構、`let ... else`、巢狀區塊等遮蔽邊界，先保守處理並加測。完整跨作用域推論另開工作，避免擴大修補版的診斷變動。

| 測試組 | 驗收 |
| --- | --- |
| `Option` 遮蔽、改名、`start_line`、`unwrap_or(0)` | 退出 0，兩條規則均無誤報。預設、`--lang rust`、單獨指定無關規則都要測 |
| 先 `let x = s.parse::<usize>();` 再 `let x = x.map(...);` | 丟棄 `x` 時只報 `swallowed-error`，改成預設值回退時只報 `silent-fallback`，退出 1。與改名控制組比對位置 |
| 連續遮蔽、內層同名參數、未知值蓋過舊 Result、長鏈、同一行數個宣告 | 不崩潰、不逾時、不串錯來源。長鏈記錄時間，檢查重掃整個 block 的成本 |
| Git 比對與輸出 | base 含舊案例或 head 新增遮蔽都可掃完。JSON、SARIF 可解析，真正新增的錯誤仍使檢查失敗 |
| ZeroClaw | 記錄 checkout SHA、執行檔路徑與雜湊，先掃原函式再掃整個 workspace。接受正常 0 或 1，人工核對診斷與掃描範圍。退出 2、訊號或逾時不放行 |

## 2. 上游更新與採用決策

透過 Context7 的 `/deterministic-machines/deslop-please` 查詢指定版本，再用 GitHub Release、tag、原始碼及鎖檔交叉核對。查核日上游 [最新版 v0.3.0](https://github.com/deterministic-machines/deslop-please/releases/tag/v0.3.0) 發布於 2026-12-17，`main` 與 tag 同為 [a2945f2](https://github.com/deterministic-machines/deslop-please/commit/a2945f2f1b6414fd4e32accdaa9fa232b7be67a4)。Context7 未指定版本的 README 摘要漏列 C++，以下以標籤版本為準。

| 上游變動 | Pro 採用方式 |
| --- | --- |
| [新增 Swift、Java、Kotlin、C++](https://github.com/deterministic-machines/deslop-please/blob/v0.3.0/README.md) | 取 Kotlin、C++ 的探索規則、語法案例與測試。Java 僅處理混合專案邊界，Swift 不在本期。C 與 Dart 需自行實作 |
| [共用 IR、符號綁定與 IR 匯入匯出](https://github.com/deterministic-machines/deslop-please/blob/v0.3.0/docs/ir.md) | 參考宣告身分、作用域與歧義處理。保留 Pro 的 `FileSummary → Model`。本期不承諾上游 IR 檔案相容 |
| Rust 重新匯出、Cargo features、JVM 匯入、擴充函式與 lambda 等解析改善 | 挑選可重現案例做差異測試。上游原始碼未找到 Pro 這兩條錯誤處理規則，掃描成功不能證明上游有可直接套用的修補 |
| `--ignore`、`time-in-test`、免 Cargo 安裝 | 保留 Pro 既有 `--rule`、安裝器、`--base`、例外與輸出契約。全規則排除另案評估 |

**移植前先做一條完整路徑。** 上游 [前端介面](https://github.com/deterministic-machines/deslop-please/blob/v0.3.0/src/treesitter/lang/mod.rs) 以 `lower_file`、`bind_import` 產生並綁定 IR。[Pro 介面](src/treesitter/lang/mod.rs#L89) 以 `extract_file`、`resolve_import` 提供摘要。先讓兩個檔案、一個已知引用與一個同名歧義案例走完 Pro 的 CLI。若必須引入上游整套 IR 才能沿用某段程式，就只移植行為測試並重寫轉接部分。

每個移植 PR 記錄上游 SHA、來源路徑、修改及未採用部分，保留 [MIT 著作權與授權](https://github.com/deterministic-machines/deslop-please/blob/v0.3.0/LICENSE)。後續以固定 tag 比對，不在一般 CI 依賴變動中的上游分支。

## 3. P1｜先建立可驗證的語言介面

### 3.1 Grammar 選型

Pro 與上游的鎖檔目前都用 `tree-sitter 0.25.10`。下表是待驗證的候選版本。版本來源為[上游 Cargo.toml](https://github.com/deterministic-machines/deslop-please/blob/v0.3.0/Cargo.toml) 和各 crate 的發布資料。

| 語言 | CLI 名稱與別名 | 候選 grammar | 第一個相容性測試 |
| --- | --- | --- | --- |
| Kotlin | `kotlin`、`kt` | [tree-sitter-kotlin-codanna 0.4.0](https://crates.io/crates/tree-sitter-kotlin-codanna/0.4.0) | package、別名、巢狀類別、擴充函式、lambda |
| C++ | `cpp`、`c++` | [tree-sitter-cpp 0.23.4](https://crates.io/crates/tree-sitter-cpp/0.23.4) | namespace、模板、類外定義、前置處理指令 |
| C | `c` | [tree-sitter-c 0.24.2](https://docs.rs/crate/tree-sitter-c/0.24.2) | typedef、函式指標、巨集、條件編譯 |
| Dart | `dart` | [tree-sitter-dart 0.3.0](https://docs.rs/crate/tree-sitter-dart/0.3.0) | records、patterns、extension、async、part。該 crate 開發測試依賴 0.26，須實測 Pro 的 0.25 runtime |

先以隔離測試載入 grammar、編譯查詢、解析合法與不完整樣本，檢查錯誤節點、缺漏節點及欄位名稱。記錄授權、native scanner、編譯時間、封裝大小。在 Linux x86-64 musl、Linux ARM64 musl、macOS ARM64 上執行。任一 grammar 不相容，單獨評估替代版本或 runtime 升級，重跑原有語言測試後才合併。

### 3.2 Pro 程式接點

| 接點 | 必做工作 |
| --- | --- |
| [語言模型](src/model.rs)、[CLI](src/main.rs) | 統一別名、名稱、模組分隔符、說明、錯誤訊息與可重複或逗號分隔的 `--lang`。確認物件、值、指標與引用語意，避免用同一個布林值概括 C++ 所有參數 |
| [前端註冊](src/treesitter/mod.rs)、[工作區](src/treesitter/lang/mod.rs) | 拆開自動偵測與明確選用。實驗語言可用 `--lang` 掃描，預設不改舊專案結果。只讀工作區中的 manifest 與原始碼 |
| [摘要](src/treesitter/summary.rs)、[解析](src/treesitter/resolve/mod.rs) | 優先沿用宣告、匯入、呼叫和位置欄位。缺少必要資訊才增欄位。以語言、套件、模組、作用域與宣告區分身分，不能只用名稱 |
| [規則](src/lint/mod.rs)、[篩選](src/selection.rs) | 為 19 條規則建立逐語言能力表。區分已驗證、實驗、未支援。只運行有足夠資料的檢查，無法唯一解析的引用不得製造跨模組依賴 |
| [比較](src/compare/mod.rs)、[例外](src/allow.rs)、[輸出](src/format/mod.rs) | 驗證兩個 revision 使用同一語言選擇、位置及鍵值穩定。測新邊、搬檔、同名套件、舊例外與更新範圍。既有鍵值不做全面改寫 |

**失敗與降級。** 明確指定的語言沒有可分析檔案、明確指定不支援的單語言規則組合、必要檔案不可讀或分析器失敗，提供可行動的錯誤並退出 2。多語言請求可執行的組合繼續掃描，清楚列出跳過項目。部分符號解析失敗只略過依賴該符號的推論，統計受影響檔案與原因。警告走 stderr，不能污染 JSON 或 SARIF。避免把零覆蓋視為乾淨。

**執行邊界。** 不執行 Gradle、Maven、Dart、Flutter、CMake、編譯器或專案腳本，不下載依賴。測試用空 `PATH` 與離線環境驗證一般掃描。另測需要 Git 的 `--base`。路徑正規化後限制在各次掃描根目錄內，避免連結循環或讀到另一個 revision 的檔案。

## 4. P2–P5｜各語言交付

### P2 Kotlin

- 參考上游 [JVM 探索](https://github.com/deterministic-machines/deslop-please/tree/v0.3.0/src/treesitter/lang/jvm) 與 [Kotlin 抽取](https://github.com/deterministic-machines/deslop-please/tree/v0.3.0/src/treesitter/lang/jvm/kotlin)。讀取 Gradle、Gradle Kotlin DSL、Maven 的靜態資訊。明確指定時也接受純 `.kt` 目錄。建置用 `.gradle.kts` 不當作產品碼。
- 建置模組決定套件身分，[Kotlin package 宣告](https://kotlinlang.org/docs/packages.html) 決定命名空間。辨認 `main`、`test`、`androidTest`、`commonMain`、`commonTest`。略過 `.gradle/` 和建置產物。遇到動態設定列出限制。
- 抽取頂層函式、屬性、類別、介面、object、companion、可見性與 import alias。區分檔案私有、模組 internal 和公開宣告。只解析接收者唯一的擴充函式。Java 外部符號、複雜 overload、隱式 receiver 和 `expect/actual` 配對未驗證前保持未知。
- 驗收用多模組 Android/Kotlin、同 package 跨目錄、跨 build 同名型別、別名、lambda 遮蔽、測試與正式碼。建立一個跨檔循環和一個只有 import 沒有實際使用的對照組。

### P3 C++

- 參考上游 [C++ 前端與測試](https://github.com/deterministic-machines/deslop-please/tree/v0.3.0/src/treesitter/lang/cpp)。支援 `.cc .cpp .cxx .hh .hpp .hxx`，追蹤專案內引號引用的 `.h`。明確指定可掃純原始碼目錄，使用根目錄與巢狀 CMake `project(...)` 區分專案。
- 目錄建立模組，namespace 與 class 限定符號。合併可唯一匹配的標頭宣告與類外定義，位置指向定義。處理 `this`、欄位、靜態方法、lambda 與明確捕獲。區別傳值、指標及引用。
- 建立與 C 共用的本地 include 索引。先處理相對引號路徑，再評估唯讀的 [compile_commands.json](https://clang.llvm.org/docs/JSONCompilationDatabase.html) 引用目錄。只取白名單旗標，不執行 command、不展開外部 response file。比對模式只採兩側可重現的設定。
- 驗收用跨目錄 class、同名 namespace、重複 include、巢狀工程與歧義 overload。只有 include 不構成業務依賴。模板實例化、繼承分派、巨集展開和建置條件未解時不得猜測呼叫目標。

### P4 C 與混合工作區

- 使用獨立 C grammar 讀取 `.c`。支援純 C 目錄、Makefile 與 CMake 專案。標頭依引用它的翻譯單元決定語境，不能把所有 `.h` 預設成 C++。只有標頭且無歸屬時要求明確指定語言。
- 識別函式宣告與定義、`typedef`、struct、union、enum、全域與檔案內 `static`。以翻譯單元區分內部連結。外部宣告只連唯一可見定義。函式指標、多個候選與未解巨集保留未知。
- C/C++ 共用標頭可分語境解析，依來源位置、規則與語意目標去除重複診斷。保留不同翻譯單元內真正獨立的 `static`。跨語言呼叫只在明確 `extern "C"` 與唯一 C 定義對應時連邊，否則維持分離。
- 驗收用同名 static、共用標頭、include guard、循環 include、條件分支互斥、缺少的系統標頭、C API 被 C++ 呼叫。比對 `--lang c`、`--lang cpp`、`--lang c,cpp` 的檔案集合、鍵值與重複數。

### P5 Dart 與 Flutter

- 以 `pubspec.yaml` 和 [Pub workspace](https://dart.dev/tools/pub/workspaces) 找 package，辨認 `lib/`、`bin/`、`test/`、`integration_test/`。略過 `.dart_tool/`、`build/` 與明確識別的產生碼。產生的 part 缺失時保留可解析手寫碼並記錄缺口。
- 以 [Dart library](https://dart.dev/language/libraries) 為模組。相對 URI 與本工作區的 `package:` URI 正規化至同一目標。`part` 與 `part of` 歸同一 library，保留實際檔案和行號。處理 `as`、`show`、`hide`、`export`、私有名稱與 re-export 循環。`dart:` 和外部套件不造成本地依賴。
- 抽取頂層宣告、class、mixin、extension、建構子、方法、欄位、命名參數與 async 呼叫。命名布林參數不能套用位置布林門檻。dynamic、平台條件匯入與無法唯一判斷的 extension 不連邊。
- 驗收用純 Dart、多 package Flutter、相對與套件 URI 混用、part 私有存取、缺少產生檔、條件匯入及測試。Flutter 專案的 Android 與 native 子樹另由 Kotlin、C、C++ 前端負責，不推論平台通道或 FFI 呼叫。

## 5. 規則與驗收

以下是實作順序，每個語言獨立驗收。尚未通過的格子不對外宣稱支援。

| 批次 | 規則 | 前置證據 |
| --- | --- | --- |
| A 檔案 | `long-file`、`wide-directory` | 檔案歸屬、過濾、行數與標頭去重正確 |
| B 架構 | `module-cycle`、`tangle`、`field-leak`、`shallow-module` | 可唯一解析的引用、可見性、欄位與模組邊界。先交付 cycle，其餘分別驗證 |
| C 語法與測試 | `boolean-trap`、`parrot-comment`、`time-in-test`、`hollow-test` | 語言特定簽章、註解、測試框架、時鐘與斷言辨識 |
| D 資料流 | `pass-through-chain`、`feature-envy`、`junk-drawer`、`speculative-abstraction`、`structural-clone`、`thin-wrapper`、`tramp-data` | 穩定的 owner、呼叫目標、參數流及型別語意。沒有對應語法的規則可標為不適用 |
| E 錯誤處理 | `silent-fallback`、`swallowed-error` | Kotlin 例外與 Result、Dart Future 與例外、C 回傳狀態、C++ 例外與錯誤物件分別設計。不能把每個被忽略的回傳值當錯誤 |

第一個可試用版本至少通過 A、`module-cycle`、選擇與比較測試。每個「語言 × 規則」都需要正例、乾淨反例、歧義或邊界案例。涵蓋檔案位置、規則 ID、例外鍵和退出碼。實驗語言的報告先在 CI 以非阻擋方式展示，分析失敗仍須使工作失敗。

### 使用者驗收範例

下列指令是預定介面，需等相應前端合併後才可執行。每個 fixture 應包含可比對的基準提交、一個已知問題與一個新增問題。

```sh
deslop --lang kotlin --rule module-cycle --base origin/main
deslop --lang cpp --rule module-cycle --json
deslop --lang c,cpp --base origin/main --sarif
deslop --lang dart --rule module-cycle --base origin/main
```

完整掃描必須找出已知與新增問題。差異掃描只把新增問題列為新診斷，並指向引入依賴的程式碼。完全沒有問題的專案應退出 0。只有既有問題的專案在完整掃描時退出 1，在差異掃描時退出 0。新增問題時兩者都退出 1，指定不存在的基準退出 2。

### 自動化與實測

1. **回歸**。每個前端放置最小 fixture、跨檔專案及兩個 revision 的變更。驗證 `--lang`、`--rule`、範圍、`--base`、`--allow`、`--update-allow`、JSON 與 SARIF。覆蓋新增一條舊循環的邊、搬檔、修復、同名檔案和未選語言的例外保留。
2. **語料**。保留既有 [strict corpus](tests/slop_corpus/README.md)。為實驗語言增加明確選用的語料工作，檢查實際掃描檔數和正反例數，防止零檔通過。舊語言的預期輸出有變更必須逐項說明。
3. **真實專案**。每個新語言至少兩個有授權、固定 SHA 的公開樣本，另選混合專案。至少一個留作盲測。涵蓋 Android/Kotlin、Flutter、多翻譯單元 C、CMake C++。比較檔案召回、已解析引用比例、錯邊、漏報、誤報及未知原因。上游僅作 Kotlin、C++ 的交叉檢查。
4. **準確度**。[現有計分腳本](benchmarks/scorecard.py) 只驗證 Python、TypeScript 相關檔案。新增語言分派、獨立標註與分母統計，列出跳過的案例。沿用 [試點門檻](docs/plan.md)，按規則與語言分開計算，95% Wilson 下限至少 90%，不確定算未通過，第二人複核共享樣本。已有語言成績不能移用。
5. **效能與可靠度**。在相同 runner、固定 CPU 與 checkout 做至少三輪，分列完整和雙版本掃描的牆鐘時間、峰值 RSS、檔案數、產物大小與建置時間。沿用每百萬行 15 秒、1 GiB 的待驗證目標。另測深層遮蔽、include 或 export 循環、語法殘缺、非 UTF-8 與大型生成檔。
6. **CI/CD**。PR 跑既有檢查及新語言 fixture，定期或手動跑固定專案基準。發布演練在三個平台都用封裝後的 `deslop` 掃描各已交付語言，不只驗證版本字串。保留校驗失敗測試與發布後安裝回放。

從專案根目錄執行現有基本檢查。新增的 fixture 必須能被一般測試指令發現。

```sh
pre-commit run --all-files
cargo test --release --locked
cargo build --release --locked --bin deslop
python3 -B tests/slop_corpus/check.py target/release/deslop tests/fixtures/slop_corpus --strict
tests/fixtures/new_module_cycle/replay.sh target/release/deslop
```

## 6. 合併、發布與回退

| PR | 範圍 | 審查材料 |
| --- | --- | --- |
| 1 | 兩處 Rust 崩潰的失敗測試及共用修復 | 修前與修後命令、堆疊摘要、真陽性與控制組、ZeroClaw 結果 |
| 2 | 修補版與發布說明 | 版本與鎖檔、三平台演練、實際安裝檔雜湊。獨立於語言擴充 |
| 3 | 候選 grammar 驗證、語言註冊、能力表與測試工具 | 原有 CLI 快照、編譯矩陣、無工具鏈掃描。正式依賴隨各語言加入 |
| 4–7 | Kotlin、C++、C、Dart 各自交付 | 每個語言至少一個獨立 PR。探索、跨檔解析與進階規則可再拆小。C 等待共用 include 索引，Dart 只依賴 PR 3 |
| 8 起 | 混合專案、計分、效能、文件及預設啟用 | 逐語言發出放行決定，附舊版與新版差異、未支援清單及回退結果 |

從包含 `v0.2.0` 的最新 `main` 建立修復分支，與現有 `docs/roadmap` 工作分離。每次發布先合併再標記，保留歷史版本。若新語言造成既有工作區誤報或效能退化，先停用該前端的自動偵測，保留明確選用。若會崩潰則停用該版本並回到最近通過 Rust 修復驗收的發行版。不要藉由重寫使用者的 allow 檔來掩蓋差異。

**完成定義**。四種語言各有一份可重現的專案範例、明確支援表、混合工作區測試與發布後安裝紀錄。首次使用者能知道掃到哪些檔案、哪些檢查實際執行、哪些分析仍有缺口，以及如何只檢查此次變更。
