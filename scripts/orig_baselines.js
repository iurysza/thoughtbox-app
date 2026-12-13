// Reproducible offscreen baseline capture scenario for the original Thoughtbox.app
// Executed via scripts/capture_like_for_like.sh inside an isolated ditto copy with
// CFFIXED_USER_HOME + HOME + SHELL=/usr/bin/false + AI env unset.
//
// Captures exact 1920x1210 PNGs (1280x807 logical @ zoom 1.5) of canonical surfaces
// so Thought Box RS offscreen renders can be diffed like-for-like (same Markdown,
// same window size, same theme and font, zero clip captions or cursor artifacts).

const env = await t.call('test.environment');
t.assert(env.onADisplay === false, `expected off-screen window (onADisplay=false), got ${env.onADisplay}`);
t.assert(env.alpha === 0, `expected invisible window (alpha=0), got ${env.alpha}`);
t.assert(env.active === false, `expected non-activated app (active=false), got ${env.active}`);

const b64 = (s) => btoa(unescape(encodeURIComponent(s)));

const loadDoc = async (name, markdown) => {
  window.writeOn.files.show({ kind: 'file', name, text: markdown });
  await t.wait(220);
  await t.settle();
};

const blurCaret = async () => {
  if (document.activeElement && typeof document.activeElement.blur === 'function') {
    document.activeElement.blur();
  }
  getSelection()?.removeAllRanges();
  await t.settle();
};

// Shared fixtures injected by capture_like_for_like.sh via __FIXTURES__ or read from files written beside output.
const welcomeMd = (await t.call('test.readFile', { name: 'fixture-welcome.md' })).text;
const richMd = (await t.call('test.readFile', { name: 'fixture-rich.md' })).text;
const lightMd = (await t.call('test.readFile', { name: 'fixture-light.md' })).text;
const selectionMd = (await t.call('test.readFile', { name: 'fixture-selection.md' })).text;

// 1. Read Mode (welcome.md, default dark theme, 24px, no caret)
await loadDoc('welcome.md', welcomeMd);
await blurCaret();
await t.wait(200);
await t.snap('01-read-mode');

// 2. Edit Mode with bottom chrome
await t.chord('Ctrl+Shift+R');
await t.wait(260);
await blurCaret();
await t.snap('02-edit-chrome');

// 3. Alternatives panel with 3 variants ("keeps" / "remembers" / "holds on to") + empty draft row
{
  const pt = t.pointOfText('keeps');
  t.assert(pt !== null, 'located word "keeps"');
  await t.click(pt[0], pt[1]);
  await t.chord('Ctrl+Shift+A');
  await t.wait(320);
  // Press Return on active variant so the empty draft row is also visible (3 rows + empty draft row)
  await t.key('Enter');
  await t.wait(120);
  await blurCaret();
  await t.snap('03-alternatives-3rows');
  await t.key('Escape');
  await t.hover(10, 10);
  await t.wait(260);
}

// 4. Overflow sidebar with two stashed chunks (from welcome.md)
await t.chord('Ctrl+Shift+D');
await t.wait(320);
await blurCaret();
await t.snap('04-overflow-2chunks');
await t.chord('Ctrl+Shift+D');
await t.wait(260);

// 5. Review sidebar with 2 open cards (1 comment on "workbench" + 1 suggestion on "keeps")
{
  const review = window.writeOn.review;
  review.comment({
    block: 3,
    quote: 'workbench',
    body: 'Strong metaphor; keep this concrete.',
    author: 'Reviewer',
  });
  review.suggest({
    block: 3,
    quote: 'keeps',
    replace: 'holds onto',
    body: 'Tighter verb choice.',
    author: 'Reviewer',
  });
  review.open();
  await t.wait(320);
  await blurCaret();
  await t.snap('05-review-open-cards');
  review.close();
  await t.wait(240);
  review.clear();
  await t.settle();
}

// 6. Command Palette (empty) + Command Palette with typed query ("exp")
await t.chord('Cmd+P');
await t.wait(240);
await t.snap('06-palette-empty');
await t.type('exp');
await t.wait(120);
await t.snap('07-palette-typed-query');
await t.key('Escape');
await t.wait(120);

// 7. Shortcuts Card
window.writeOn.commands.run('shortcuts');
await t.wait(240);
await t.snap('08-shortcuts-card');
await t.key('Escape');
await t.wait(120);

// 8. Export overlay
await t.chord('Ctrl+U');
await t.wait(240);
await t.snap('09-export');
await t.key('Escape');
await t.wait(120);

// 9. Share popover (via button click so positioning matches real app)
{
  const shareBtn = document.querySelector('#share');
  if (shareBtn) {
    const [sx, sy] = t.center(shareBtn);
    await t.click(sx, sy);
    await t.wait(240);
    await t.snap('10-share');
    await t.key('Escape');
    await t.wait(160);
  }
}

// 10. Vim Normal mode
await t.call('test.settings', { vim: true });
await t.wait(180);
{
  const pt = t.pointOfText('Most');
  if (pt) await t.click(pt[0], pt[1]);
}
await t.wait(150);
await t.snap('11-vim-normal');
await t.call('test.settings', { vim: false });
await t.wait(150);

// 11. Rich formatting + Link popover (20px)
await loadDoc('rich.md', richMd);
await t.call('test.settings', { textSize: 20 });
await t.wait(200);
await blurCaret();
await t.snap('12-rich-formatting');
{
  const pt = t.pointOfText('link');
  if (pt) {
    await t.click(pt[0], pt[1]);
    await t.chord('Cmd+L');
    await t.wait(240);
    await t.snap('13-link-popover');
    await t.key('Escape');
    await t.wait(180);
  }
}
await t.call('test.settings', { textSize: 24 });
await t.wait(150);

// 12. Write On Light theme (light-sample.md)
await loadDoc('light.md', lightMd);
await t.call('test.settings', { themeMode: 'light', themeList: 'light', theme: 'write-on-light' });
await t.wait(260);
await blurCaret();
await t.snap('14-light-theme');
await t.call('test.settings', { themeMode: 'dark', themeList: 'dark', theme: 'write-on' });
await t.wait(260);

// 13. Selection states on selection.md: word pill, triple-click block frame+rail, drag across paragraphs
await loadDoc('selection.md', selectionMd);
await t.wait(200);
{
  const ptMorning = t.pointOfText('Morning');
  t.assert(ptMorning !== null, 'located "Morning" in selection fixture');
  await t.click(ptMorning[0], ptMorning[1], { count: 2 });
  await t.wait(200);
  await t.snap('15-word-selection-pill');

  await t.click(ptMorning[0], ptMorning[1], { count: 3 });
  await t.wait(240);
  await t.snap('16-triple-click-block-selection');

  const ptSun = t.pointOfText('sunlight');
  const ptRuns = t.pointOfText('runs');
  t.assert(ptSun !== null && ptRuns !== null, 'located cross-paragraph drag anchors');
  // Collapse triple-click block selection first so drag creates a partial-block cross-paragraph range.
  await t.click(ptSun[0], ptSun[1]);
  await t.wait(100);
  await t.drag(ptSun, ptRuns, 10);
  await t.wait(200);
  await t.snap('17-drag-range-selection');
}

// 14. Native Settings window (General tab)
await t.call('test.settings', { section: 'general', picture: '18-settings-general' });
await t.settle();
