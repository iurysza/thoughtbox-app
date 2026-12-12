# editor

Pure Rust document model and editor for Thought Box RS. It follows the original app in
`~/dev/oss/thoughtbox-app/web/src/doc/` and has no dependencies.

## API

All offsets are UTF-8 byte offsets into `text()`, the visible text: one line per block,
joined by `\n`, without Markdown markers. Heading, list, quote and code are line kinds.

```rust
let mut e = editor::Editor::new("It is a test.".to_string());
e.select(8..12);                       // Range<usize>, clamped to char boundaries
let id = e.create_group().unwrap();     // Ctrl+Shift+A
e.add_variant(&id, "trial");           // shows it
e.cycle(1);                            // Ctrl+N; -1 is Ctrl+P
e.insert("x"); e.undo(); e.redo();
let file = e.encode();                 // Markdown + <!-- write_on {...} -->
let back = editor::Editor::decode(&file);
```

Rendering: `lines() -> Vec<Line>` (range, `LineKind`, paragraph group), `spans() -> Vec<Span>`
(range, bold, italic, underline, code, ghost, href, group) and `alternatives() -> Vec<GroupSpan>`
(groups with two or more versions).

Formatting: `toggle_bold/italic/underline/code`, `set_link`, `toggle_ghost`, `toggle_heading(level)`,
`toggle_code_block/quote/bullet_list/numbered_list`. Keys: `key("Ctrl+B")`, `key("Escape")` and so on.
Vim: `set_vim(true)`, `vim_mode()`, `key("d")`, `key("w")`.

## Checks

```sh
rustup run 1.96.1 cargo test                          # unit, API, format, golden and fuzz tests
EDITOR_FUZZ_SEEDS=600 rustup run 1.96.1 cargo test --release --test fuzz
node tests/golden/generate.mjs                        # regenerate golden cases from the original
```

`tests/golden/cases.json` holds what the original TypeScript returns for serialize, readable,
parse, emphasis, Vim motions and operator ranges, alternative targets and sentences.

## Where it differs from the original

- Offsets are UTF-8 bytes, not UTF-16 units. Graphemes come from a built-in approximation.
- Unicode classes (`\p{L}`, `\p{P}` and others) use `char` properties, close but not identical.
- `select()` to a new place ends a run of typing, so the next insert is its own undo step. The
  original only splits typing after 700 ms; that timer is kept too (`set_time_ms` for tests).
- Review notes are kept and written back as read, but not remapped when the text changes.
- Typing `**word**` does not turn bold: the user guide mentions it, but the original source
  does not implement it.
- Vim visual-line wrapping, page motions and `g d` need layout and are not here.
