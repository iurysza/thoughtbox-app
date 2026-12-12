// Writes tests/golden/cases.json from the original app's own format code, so the Rust
// crate can be checked against it byte for byte. Read-only use of the original checkout.
//
//   node crates/editor/tests/golden/generate.mjs [path-to-thoughtbox-app]
//
// Default path: $THOUGHTBOX_APP or ~/dev/oss/thoughtbox-app. Needs Node 26 (native TS).

import { writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const app = process.argv[2] ?? process.env.THOUGHTBOX_APP ?? join(homedir(), 'dev/oss/thoughtbox-app');
const load = (rel) => import(pathToFileURL(join(app, rel)).href);
const { serialize, readable, parse, plainText } = await load('web/src/doc/format.ts');
const { readEmphasis, writeEmphasis } = await load('web/src/doc/emphasis.ts');
const { sampleState } = await load('web/src/sample.ts');
const { htmlToBlocks } = await load('web/src/doc/format.ts');
const vim = await load('web/src/doc/vim.ts');
const { resolveTarget } = await load('web/src/doc/target.ts');
const { sentences, wordAt } = await load('web/src/doc/text.ts');

const states = [
  sampleState(),
  { html: '<p>A <strong>bold</strong> <em>move</em> and <strong><em>both</em></strong>.</p>', groups: {}, overflow: '' },
  { html: '<p>Use <code>x*y</code> and <u>under</u> and <a href="https://example.com/a_(b)">a link</a>.</p>', groups: {}, overflow: '' },
  { html: '<p>Literal * star and `tick` and [bracket] and \\ slash.</p>', groups: {}, overflow: '' },
  { html: '<p data-plain># not a heading</p><p>&gt; not a quote</p><p>- not a list</p><p>1. not numbered</p><p>```not a fence</p>', groups: {}, overflow: '' },
  { html: '<p data-list="ul">one</p><p data-list="ul">two</p><p><br></p><p data-list="ol">first</p><p data-list="ol">second</p><p data-quote>quoted <strong>bold</strong></p><p data-code>let x = 1;</p><p data-code><br></p><p data-code>```inner</p>', groups: {}, overflow: '' },
  { html: '<p>Tabs\tand&nbsp;nbsp and emoji 👍🏽 and “quotes”.</p><p><br></p><p>## Second <span data-ghost>ghost <strong>bold</strong></span> end</p>', groups: {}, overflow: 'Over\n\n\nflow' },
  {
    html: '<p>It was a <span data-vid="w0rd001"><strong>great</strong></span> idea. <span data-vid="s3nt001">Then it ended.</span></p><p data-vid="p4r4001">One. Two.</p>',
    groups: {
      p4r4001: { scope: 'paragraph', variants: ['One. Two.', 'Three.'], active: 0 },
      w0rd001: { scope: 'word', variants: ['great', 'awful', 'odd'], active: 0, ai: ['odd', 'gone'] },
      s3nt001: { scope: 'sentence', variants: ['Other.', 'Then it ended.'], active: 1 },
    },
    overflow: '',
  },
  { html: '<p>Digits <span data-vid="1234567">first</span> and <span data-vid="abcdefg">letters</span>.</p>', groups: { abcdefg: { scope: 'word', variants: ['letters', 'chars'], active: 0 }, 1234567: { scope: 'word', variants: ['first', 'one'], active: 0 } }, overflow: '' },
  { html: '<p><br></p><p><br></p><p>Lead blanks.</p><p><br></p>', groups: {}, overflow: '' },
];

const files = [
  '# Notes\n\nFirst line.\nSecond line.\n',
  'A **bold** and *italic* and ***both*** and **unclosed\n',
  'snake_case_word and 2*3*4 and a * b * c and **a**b**c**\n',
  '- one\n* two\n+ three\n\n1. a\n10. b\n\n> q\n>no space\n\n```js\ncode *here*\n````\n```\n',
  '\\# escaped\n\\- escaped\n1\\. escaped\n\\> escaped\n\\*not italic\\*\n',
  '[link](https://example.com) [bad](javascript:alert(1)) ![img](https://x.y/z.png) [www](www.example.com)\n',
  '<u>under</u> <U>caps</U> <u>open\n',
  'Body\n\n<!-- overflow -->\n\n\nSpare\n\n',
  'Text\n\n<!-- write_on {"version":1,"html":"<p>Text</p>","groups":{}} -->\n',
  'Text\n\n<!-- write_on {"version":1,"html":"<p><span data-vid=\\"BAD!\\">Text</span></p>","groups":{}} -->\n',
  'It is a test.\n\n<!-- write_on {"version":1,"html":"<p>It was a <span data-vid=\\"aaaaaa1\\">test</span>.</p>","groups":{"aaaaaa1":{"scope":"word","variants":["test","trial"],"active":0}}} -->\n',
  '\r\n\r\nWindows\r\nlines\r\n',
  '`` code with ` tick `` and ` padded ` and `unclosed\n',
];

const lines = ['a **b** c', '*a **b** c*', '**a *b* c**', 'x * y', '`a` `` b ` c ``', '[a *b*](https://e.com) z', 'a\\*b', '_not_', '***x***', '**a**b', 'foo*bar*', '*foo*bar', 'a ** b ** c'];

const runs = (list) => list.map((run) => ({ text: run.text, bold: !!run.bold, italic: !!run.italic, underline: !!run.underline, code: !!run.code, href: run.href ?? null }));

const out = {
  serialize: states.map((state) => ({ state, file: serialize(state), readable: readable(state), plain: plainText(state, { withoutGhost: true, markdown: true }) })),
  parse: files.map((file) => {
    const { state, note } = parse(file);
    return { file, html: state.html, groups: state.groups, overflow: state.overflow, note, again: serialize(state) };
  }),
  emphasis: lines.map((line) => {
    const read = readEmphasis(line);
    return { line, runs: runs(read), written: writeEmphasis(read) };
  }),
};

// Vim motions and operator ranges on ASCII text (UTF-16 and UTF-8 offsets agree there).
const VIM_HTML = '<p>  one two-three, four</p><p><br></p><p>five(six) seven</p><p>   </p><p>eight nine.</p>';
const vimBlocks = htmlToBlocks(VIM_HTML);
const MOTIONS = ['left', 'right', 'down', 'up', 'lineStart', 'firstNonBlank', 'lineEnd', 'wordForward', 'wordBackward', 'wordEnd', 'top', 'bottom'];
const positions = [];
vimBlocks.forEach((block, b) => {
  const len = block.runs.map((r) => r.text).join('').length;
  for (let o = 0; o <= len; o += 1) positions.push({ block: b, offset: o });
});
out.vim = { html: VIM_HTML, cases: [] };
for (const pos of positions) {
  for (const motion of MOTIONS) {
    for (const count of [null, 2]) {
      const moved = vim.applyMotion(vimBlocks, pos, motion, count, null);
      const ranges = ['d', 'c'].map((op) => vim.operatorRange(vimBlocks, pos, motion, count, op));
      const r = (x) => (x === null ? null : x.kind === 'line' ? [x.from, x.to] : [x.start.block, x.start.offset, x.end.block, x.end.offset]);
      out.vim.cases.push([pos.block, pos.offset, motion, count, moved.pos.block, moved.pos.offset, r(ranges[0]), r(ranges[1])]);
    }
  }
}

// Targets for the alternatives panel.
const TARGET_HTML = '<p>It is a <span data-vid="w0rd001">test</span> of things. Second one here.</p><p data-vid="p4r4001">Whole para.</p>';
const targetBlocks = htmlToBlocks(TARGET_HTML);
const targetGroups = { w0rd001: { scope: 'word', variants: ['test', 'trial'], active: 0 }, p4r4001: { scope: 'paragraph', variants: ['Whole para.', 'x'], active: 0 } };
out.targets = { html: TARGET_HTML, groups: targetGroups, cases: [] };
const line = targetBlocks[0].runs.map((r) => r.text).join('');
for (let s = 0; s <= line.length; s += 3) {
  for (const e of [s, s + 1, s + 5, s + 12, line.length]) {
    if (e < s || e > line.length) continue;
    for (const scope of [null, 'word', 'sentence', 'paragraph']) {
      const t = resolveTarget(targetBlocks, targetGroups, { start: { block: 0, offset: s }, end: { block: 0, offset: e } }, scope);
      out.targets.cases.push({ start: s, end: e, scope, target: t });
    }
  }
}
out.sentences = ['One here. Two there! Mr. Smith left. A.B. went on. “Quoted.” Next', 'e.g. this. And U.S. that. 3 items. ok', 'No end'].map((text) => ({ text, spans: sentences(text), words: [0, 3, 5, 9].map((o) => wordAt(text, o)) }));

const target = join(dirname(fileURLToPath(import.meta.url)), 'cases.json');
writeFileSync(target, `${JSON.stringify(out)}\n`);
console.log(`wrote ${target}`);
