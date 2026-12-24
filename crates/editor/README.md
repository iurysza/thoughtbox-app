# editor

Pure Rust document model and editor for Thoughtbox. Zero external dependencies.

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
let file = e.encode();                 // Markdown + <!-- thoughtbox {...} -->
let back = editor::Editor::decode(&file);
```

Rendering: `lines() -> Vec<Line>` (range, `LineKind`, paragraph group), `spans() -> Vec<Span>`
(range, bold, italic, underline, code, ghost, href, group) and `alternatives() -> Vec<GroupSpan>`
(groups with two or more versions).

Formatting: `toggle_bold/italic/underline/code`, `set_link`, `toggle_ghost`, `toggle_heading(level)`,
`toggle_code_block/quote/bullet_list/numbered_list/task_list`, `toggle_task_checked`,
`toggle_task_checked_at_selection` and `format_markdown`. Keys: `key("Ctrl+B")`, `key("Escape")` and so on.
Vim: `set_vim(true)`, `vim_mode()`, `key("d")`, `key("w")`. Wrapped-line motions (`gj`, `gk`,
`Ctrl+D`, `Ctrl+U`, and `j`/`k` when the layout says so) read the app's layout through the
`VimLayout` trait: `key_with_layout(chord, &mut layout)`. Without one, each block is one line and
a half page is `set_vim_half_page(n)` lines. An app that measures lines itself can call
`vim_count()` and then `vim_move_to_byte(byte)`, which keeps operators, visual selections and
counts working.

Automatic lists (`auto_lists`, on by default, `set_auto_lists(false)` to turn it off): `- `
(or `* `, `+ `), `1. `, and `- [ ] ` / `- [x] ` (including two-step `- ` then `[ ] `) at the
start of a paragraph promote the line to a bullet, numbered or task-list item. Full typed
Markdown (`autoformat`, off by default, `set_autoformat(true)` to turn it on) also converts
closing `**`, `*` or `` ` `` inline markers and `# ` to `###### `, `> ` and ```` ``` ```` line
prefixes. Each conversion is its own undo step, so one undo brings the typed markers back.

Reviews: `reviews()` and `set_reviews(items)` (`review::ReviewItem`, UTF-16 anchors as on the
`thoughtbox` wire). They are saved in the `thoughtbox` record and remapped on every edit, undo and
redo; an item whose text is gone is marked detached and re-attaches if the text comes back.

## Checks

```sh
env -u RUSTUP_TOOLCHAIN cargo +stable test            # unit, API, format, golden and fuzz tests
EDITOR_FUZZ_SEEDS=600 env -u RUSTUP_TOOLCHAIN cargo +stable test --release --test fuzz
```

`tests/golden/cases.json` holds static regression fixtures for serialize, readable,
parse, emphasis, Vim motions and operator ranges, alternative targets and sentences.

## Where it differs from the original

- Offsets are UTF-8 bytes, not UTF-16 units. Graphemes come from a built-in approximation.
- Unicode classes (`\p{L}`, `\p{P}` and others) use `char` properties, close but not identical.
- `select()` to a new place ends a run of typing, so the next insert is its own undo step. The
  original only splits typing after 700 ms; that timer is kept too (`set_time_ms` for tests).
- Typed Markdown follows the original up to 1.3 (`typedEmphasis`, `promoteHeading`) plus the
  line kinds added later. The current original turns it off ("command-only rich formatting").
- Review context strings never split a surrogate pair, so they can be a unit shorter than the
  original's 24. `createdAt` is read as a whole, non-negative number of milliseconds.
- `gj` and `gk` with an operator act on whole lines, like `j` and `k`. `g d` is not here.
