'use strict';

const REPO_URL = 'https://github.com/iurysza/thoughtbox-app';

const $ = selector => document.querySelector(selector);
const all = selector => [...document.querySelectorAll(selector)];
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const wrap = (index, length) => (index + length) % length;

for (const link of all('[data-releases-link], [data-repo-link]')) link.href = REPO_URL;

// The four indices are also the shader's time, vehicle, terrain and weather.
const world = {
  parts: [
    ['dusk', 'morning', 'midnight'],
    ['train', 'car', 'plane'],
    ['toward the mountains', 'along the coast', 'past the pines'],
    ['The air was still.', 'Rain streaked the glass.', 'Snow clung to the glass.']
  ],
  paragraphTakes: [
    'By dusk, the train was gliding quietly toward the mountains.',
    'By morning, the car was gliding quietly along the coast.',
    'By midnight, the plane was gliding quietly past the pines.'
  ],
  cuts: ['I hadn’t told anyone I was leaving.'],
  paragraphs: [
    [
      { t: 'text', v: 'By ' }, { t: 'part', i: 0 },
      { t: 'text', v: ', the ' }, { t: 'part', i: 1 },
      { t: 'text', v: ' was gliding ' },
      { t: 'lens', kind: 'trim', v: 'quietly', note: 'Redundant. ‘Gliding’ already implies quiet.' },
      { t: 'text', v: ' ' }, { t: 'part', i: 2 }, { t: 'text', v: '. ' }, { t: 'cut', i: 0 }
    ],
    [
      { t: 'part', i: 3 },
      { t: 'text', v: ' Beside me sat a secondhand paperback, opened to a ' },
      { t: 'lens', kind: 'mark', v: 'rather', note: 'Weakener. ‘Furious’ stands stronger alone.' },
      { t: 'text', v: ' ' }, { t: 'em', v: 'furious' },
      { t: 'text', v: ' pencil note in the margin.' }
    ],
    [
      { t: 'text', v: 'This is ' }, { t: 'strong', v: 'mostly' },
      { t: 'text', v: ' true, which is ' },
      { t: 'lens', kind: 'mark', v: 'somehow', note: 'Hedge. Cut it so the punchline lands harder.' },
      { t: 'text', v: ' worse than being wrong.' }
    ]
  ]
};

function choices(selector, change) {
  const buttons = all(selector + ' button');
  function select(index) {
    buttons.forEach((button, i) => button.setAttribute('aria-pressed', i === index));
    change(index);
  }
  buttons.forEach((button, i) => {
    button.onclick = () => select(i);
    button.onkeydown = event => {
      if (!['ArrowLeft', 'ArrowRight'].includes(event.key)) return;
      event.preventDefault();
      event.stopPropagation();
      const next = wrap(i + (event.key === 'ArrowRight' ? 1 : -1), buttons.length);
      buttons[next].focus();
      select(next);
    };
  });
  return select;
}

// ---------------------------------------------------------------------------
// Hero Worlds + Authentic Build 124 Chrome + Left Alternatives Sidebar
// ---------------------------------------------------------------------------
const draft = $('.draft');
const workspace = $('#workspace');
const proseStage = $('.prose-stage');
const prose = $('#prose');
const wordcountEl = $('#wordcount');
const heroLensBtn = $('#hero-lens');
const altsToggleBtn = $('#tb-alts-toggle');
const altsDrawer = $('#alts-drawer');
const altsTabs = all('#alts-tabs button');
const altsRows = $('#alts-rows');
const shareBtn = $('#tb-share');
const reviewBtn = $('#tb-review');
const overflowBtn = $('#tb-overflow');
const toastEl = $('#tb-toast');
const toastTextEl = $('#tb-toast-text');
const toastLinkEl = $('#tb-toast-link');

const lensCanvas = $('#lens-canvas');
const lensCard = $('#lens-card');
const lensFamilyDot = $('#lens-family-dot');
const lensRunningDot = $('#lens-running-dot');
const lensStatus = $('#lens-status');
const lensDetail = $('#lens-detail');
const lensSep = $('#lens-sep');
const lensElapsed = $('#lens-elapsed');
const lensStopBtn = $('#lens-stop');
const lensDoneBtn = $('#lens-done');
const lensTip = $('#lens-tip');
const lensTipKind = $('#lens-tip-kind');
const lensTipReason = $('#lens-tip-reason');

const SCOPE_WORD = 0;
const SCOPE_SENTENCE = 1;
const SCOPE_PARAGRAPH = 2;

const state = {
  indices: world.parts.map(() => 0),
  faded: world.parts.map(() => false),
  cuts: world.cuts.map(() => true),
  activeCut: 0,
  activePart: 0,
  activeWordPart: 0,
  activeSentencePart: 3,
  activeScope: SCOPE_WORD
};
let altsOpen = false;
let parts = [];
let lensMarks = [];
let inkVersion = 0;
let toastTimer = 0;
let toastHovered = false;
const TOAST_MS = 3200;

function isToastOpen() {
  return Boolean(toastEl && !toastEl.hidden && toastEl.classList.contains('is-visible'));
}

function hideMicroToast() {
  clearTimeout(toastTimer);
  toastHovered = false;
  toastEl.hidden = true;
  toastEl.classList.remove('is-visible');
}

function scheduleToastDismiss(delay = TOAST_MS) {
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => {
    toastTimer = 0;
    if (!toastHovered) hideMicroToast();
  }, delay);
}

function showMicroToast(message, options = {}) {
  if (!toastEl || !toastTextEl) return;
  const { showDownload = false } = options;
  clearTimeout(toastTimer);
  replaceLabel(toastTextEl, message);
  if (toastLinkEl) {
    toastLinkEl.hidden = !showDownload;
  }
  const hasLensCard = Boolean(lensCard && !lensCard.hidden);
  toastEl.classList.toggle('is-above-lens', hasLensCard);

  toastEl.hidden = false;
  toastEl.classList.add('is-visible');
  scheduleToastDismiss(TOAST_MS);
}

if (toastEl) {
  toastEl.addEventListener('pointerenter', () => {
    toastHovered = true;
    clearTimeout(toastTimer);
  });
  toastEl.addEventListener('pointerleave', () => {
    toastHovered = false;
    if (isToastOpen()) scheduleToastDismiss(1400);
  });
  toastEl.addEventListener('click', hideMicroToast);
}

// A new span restarts the short focus dissolve without a timer or layout read.
function replaceLabel(element, text) {
  if (element.textContent === text) return;
  const label = document.createElement('span');
  label.textContent = text;
  label.className = 'fresh-label';
  element.replaceChildren(label);
}

function updateWordCount() {
  // Count active visible words & chars (matches Thoughtbox's live word/char counter; faded parts excluded).
  const version = i => state.faded[i] ? '' : world.parts[i][state.indices[i]];
  let full = $('#draft-title').textContent;
  for (const para of world.paragraphs) {
    full += ' ';
    for (const node of para) {
      if (node.t === 'part') full += version(node.i);
      else if (node.t === 'cut') full += state.cuts[node.i] ? '' : world.cuts[node.i];
      else full += node.v;
    }
  }
  const clean = full.replace(/\s+/g, ' ').trim();
  const words = clean ? clean.split(/\s+/).length : 0;
  const chars = clean.length;
  wordcountEl.textContent = `${words} ${words === 1 ? 'word' : 'words'} ${chars} ${chars === 1 ? 'char' : 'chars'}`;
}

function activatePart(partIdx) {
  state.activeCut = null;
  state.activePart = partIdx;
  if (partIdx <= 1) {
    state.activeWordPart = partIdx;
    state.activeScope = SCOPE_WORD;
  } else {
    state.activeSentencePart = partIdx;
    state.activeScope = SCOPE_SENTENCE;
  }
}

function activeParagraphTake() {
  const [a, b, c] = state.indices;
  return a === b && b === c ? a : -1;
}

function renderAlternativesDrawer() {
  const scope = state.activeScope;
  let variants;
  let activeIdx;

  if (scope === SCOPE_PARAGRAPH) {
    variants = world.paragraphTakes;
    activeIdx = activeParagraphTake();
  } else {
    const partIdx = scope === SCOPE_WORD ? state.activeWordPart : state.activeSentencePart;
    variants = world.parts[partIdx];
    activeIdx = state.indices[partIdx];
  }

  altsTabs.forEach((tab, i) => {
    tab.setAttribute('aria-selected', String(i === scope));
  });

  // Keep the option nodes (and keyboard focus) when the selected version changes.
  variants.forEach((text, rowIdx) => {
    let btn = altsRows.children[rowIdx]?.firstElementChild;
    if (!btn) {
      const li = document.createElement('li');
      btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'tb-alt-row';
      btn.setAttribute('role', 'option');
      btn.onclick = () => selectScopeRow(rowIdx);
      btn.onkeydown = event => {
        if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
        event.preventDefault();
        event.stopPropagation();
        const next = wrap(rowIdx + (event.key === 'ArrowDown' ? 1 : -1), 3);
        const nextBtn = altsRows.children[next]?.firstElementChild;
        if (nextBtn) nextBtn.focus();
        selectScopeRow(next);
      };
      li.append(btn);
      altsRows.append(li);
    }
    btn.setAttribute('aria-selected', String(rowIdx === activeIdx));
    replaceLabel(btn, text);
  });
}

function setAltsOpen(open) {
  altsOpen = Boolean(open);
  draft.classList.toggle('alts-open', altsOpen);
  altsToggleBtn.setAttribute('aria-pressed', String(altsOpen));
  altsDrawer.setAttribute('aria-hidden', String(!altsOpen));
  altsDrawer.inert = !altsOpen;
}

function updateControls() {
  const idx = state.activePart;
  const isParagraphScope = state.activeScope === SCOPE_PARAGRAPH;
  for (const cut of all('#prose [data-cut]')) {
    const faded = state.cuts[cut.dataset.cut];
    cut.classList.toggle('faded', faded);
    cut.setAttribute('aria-pressed', String(faded));
  }
  for (const p of all('#prose .is-active-para')) p.classList.remove('is-active-para');

  parts.forEach((btn, i) => {
    const isCurrent = isParagraphScope ? i < 3 : i === idx;
    btn.classList.toggle('current', isCurrent);
    btn.classList.toggle('faded', state.faded[i]);
    btn.dataset.idx = String(state.indices[i]);
    if (isCurrent && btn.parentElement) {
      btn.parentElement.classList.add('is-active-para');
    }
  });

  updateWordCount();
  renderAlternativesDrawer();
}

// Like paint_marks.rs, center dots on the last line, not the full button.
// Batch layout reads before style writes so positioning never thrashes layout.
const dotRange = document.createRange();
function positionAllDots() {
  const centers = parts.map(btn => {
    dotRange.selectNodeContents(btn.lastChild);
    const lines = dotRange.getClientRects();
    const last = lines[lines.length - 1];
    return last ? (last.left - btn.getBoundingClientRect().left + last.width / 2) : null;
  });
  for (let i = 0; i < parts.length; i++) {
    if (centers[i] !== null) parts[i].style.setProperty('--dot-center', centers[i] + 'px');
  }
}
const dotObserver = new ResizeObserver(() => {
  positionAllDots();
  positionLensTip();
});
dotObserver.observe(prose);

function selectAlternative(index) {
  const idx = state.activePart;
  state.activeCut = null;
  if (state.indices[idx] !== index) {
    const button = parts[idx];
    const origin = button.getBoundingClientRect();
    draftSounds.tick(button, state.indices[idx], index);
    state.indices[idx] = index;
    inkVersion++;
    atmosphere.change(state.indices, origin);
    if (idx === 0) setTime(world.parts[0][index]);
    replaceLabel(button, world.parts[idx][index]);
    positionAllDots();
  }
  updateControls();
}

function selectParagraphTake(takeIdx) {
  state.activeCut = null;
  state.activeScope = SCOPE_PARAGRAPH;
  state.activePart = 0;
  const changed = [0, 1, 2].some(i => state.indices[i] !== takeIdx);
  if (changed) {
    const para = prose.firstElementChild || parts[0];
    const origin = para.getBoundingClientRect();
    draftSounds.tick(para, state.indices[0], takeIdx);
    const timeChanged = state.indices[0] !== takeIdx;
    for (const i of [0, 1, 2]) {
      if (state.indices[i] !== takeIdx) {
        state.indices[i] = takeIdx;
        replaceLabel(parts[i], world.parts[i][takeIdx]);
      }
    }
    inkVersion++;
    atmosphere.change(state.indices, origin);
    if (timeChanged) setTime(world.parts[0][takeIdx]);
    positionAllDots();
  }
  updateControls();
}

function selectScopeRow(rowIdx) {
  if (state.activeScope === SCOPE_PARAGRAPH) {
    selectParagraphTake(rowIdx);
  } else {
    state.activePart = state.activeScope === SCOPE_WORD ? state.activeWordPart : state.activeSentencePart;
    selectAlternative(rowIdx);
  }
}

function cycle(step) {
  if (state.activeScope === SCOPE_PARAGRAPH) {
    const current = activeParagraphTake();
    const base = current === -1 ? state.indices[0] : current;
    selectParagraphTake(wrap(base + step, world.paragraphTakes.length));
    return;
  }
  const idx = state.activePart;
  selectAlternative(wrap(state.indices[idx] + step, world.parts[idx].length));
}

function toggleFade() {
  const flags = state.activeCut == null ? state.faded : state.cuts;
  const idx = state.activeCut ?? state.activePart;
  flags[idx] = !flags[idx];
  inkVersion++;
  const target = state.activeCut == null ? parts[idx] : $('#prose [data-cut]');
  atmosphere.pulse(target.getBoundingClientRect());
  updateControls();
  showMicroToast(flags[idx] ? 'Passage faded · ⌘/ to revive' : 'Passage revived');
}

$('#guide-fade').onclick = toggleFade;

function renderProse() {
  function alternative(i) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.dataset.part = String(i);
    btn.dataset.idx = String(state.indices[i]);
    btn.textContent = world.parts[i][state.indices[i]];
    btn.onfocus = () => { activatePart(i); updateControls(); };
    btn.onclick = () => { activatePart(i); cycle(1); };
    btn.onkeydown = event => {
      if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
      event.preventDefault();
      event.stopPropagation();
      const next = wrap(i + (event.key === 'ArrowDown' ? 1 : -1), parts.length);
      activatePart(next);
      updateControls();
      parts[next].focus();
    };
    return btn;
  }
  const frag = document.createDocumentFragment();
  for (const [index, para] of world.paragraphs.entries()) {
    const p = document.createElement(index === 2 ? 'blockquote' : 'p');
    for (const node of para) {
      if (node.t === 'text') {
        p.append(document.createTextNode(node.v));
      } else if (node.t === 'em' || node.t === 'strong') {
        const inline = document.createElement(node.t);
        inline.textContent = node.v;
        p.append(inline);
      } else if (node.t === 'part') {
        p.append(alternative(node.i));
      } else if (node.t === 'cut') {
        const cut = document.createElement('button');
        cut.type = 'button';
        cut.dataset.cut = String(node.i);
        cut.textContent = world.cuts[node.i];
        cut.title = 'Fade or revive (⌘/)';
        cut.onfocus = () => { state.activeCut = node.i; };
        cut.onclick = () => { state.activeCut = node.i; toggleFade(); };
        p.append(cut);
      } else if (node.t === 'lens') {
        const btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'lens-mark';
        btn.dataset.lens = String(index) + '-' + p.childNodes.length;
        btn.dataset.kind = node.kind;
        btn.dataset.note = node.note;
        btn.tabIndex = -1;
        btn.textContent = node.v;
        btn.setAttribute('aria-describedby', 'lens-tip');
        // A click inspects the mark; only Esc or Done dismisses Lens.
        btn.onclick = () => pinLensMark(btn);
        btn.onfocus = () => pinLensMark(btn);
        p.append(btn);
      }
    }
    frag.append(p);
  }
  prose.replaceChildren(frag);
  parts = all('#prose [data-part]');
  positionAllDots();
  document.fonts.ready.then(positionAllDots);
  lensMarks = all('#prose .lens-mark');
  updateControls();
}

let frauncesWarmed = false;
function warmFraunces() {
  if (frauncesWarmed) return;
  frauncesWarmed = true;
  Promise.allSettled([
    document.fonts.load('455 24.5px Fraunces'),
    document.fonts.load('730 42px Fraunces'),
    document.fonts.load('italic 455 24.5px Fraunces')
  ]);
}
draft.addEventListener('pointerdown', warmFraunces, { once: true, passive: true });
draft.addEventListener('keydown', warmFraunces, { once: true });

// Crossfade the type specimen independently of the live GPU canvas. The
// outgoing copy is inert, so focus, Lens marks and the drawer stay live.
let outgoing;
function setTime(time) {
  const paper = time === 'morning';
  if (paper) warmFraunces();
  const changeType = paper !== (document.body.dataset.world === 'morning');
  if (changeType && !reduced.matches) {
    outgoing?.remove();
    outgoing = document.createElement('div');
    outgoing.className = 'outgoing';
    outgoing.inert = true;
    outgoing.dataset.world = document.body.dataset.world;
    for (const token of ['--tb-heading', '--tb-text']) {
      outgoing.style.setProperty(token, getComputedStyle(proseStage).getPropertyValue(token));
    }
    const copy = proseStage.cloneNode(true);
    for (const node of copy.querySelectorAll('[id]')) node.removeAttribute('id');
    outgoing.append(copy);
    workspace.append(outgoing);
    outgoing.onanimationend = event => {
      if (event.target === event.currentTarget) event.currentTarget.remove();
    };
    proseStage.animate([{ opacity: 0 }, { opacity: 0, offset: .36 }, { opacity: 1 }], 465);
  }
  document.body.dataset.world = workspace.dataset.world = time;
  if (!changeType) return;
  for (const image of all('.settings img')) {
    image.dataset.nightSrc ??= image.getAttribute('src');
    image.src = paper ? image.dataset.paperSrc : image.dataset.nightSrc;
  }
  $('meta[name=theme-color]').content = paper ? '#efe4e0' : '#050a1c';
  requestAnimationFrame(positionAllDots);
}

function selectScope(scopeIdx) {
  state.activeCut = null;
  state.activeScope = scopeIdx;
  if (scopeIdx === SCOPE_WORD) state.activePart = state.activeWordPart;
  else if (scopeIdx === SCOPE_SENTENCE) state.activePart = state.activeSentencePart;
  else state.activePart = 0;
  updateControls();
}

altsToggleBtn.onclick = () => setAltsOpen(!altsOpen);
altsTabs.forEach((tab, i) => {
  tab.onclick = () => selectScope(i);
  tab.onkeydown = event => {
    if (event.key !== 'ArrowRight' && event.key !== 'ArrowLeft') return;
    event.preventDefault();
    event.stopPropagation();
    const next = wrap(i + (event.key === 'ArrowRight' ? 1 : -1), altsTabs.length);
    altsTabs[next].focus();
    selectScope(next);
  };
});
shareBtn.onclick = () => {
  showMicroToast('Share & clean export — try it in the Mac app', { showDownload: true });
};
reviewBtn.onclick = () => {
  showMicroToast('Agent Review sidebar — try it in the Mac app', { showDownload: true });
};
overflowBtn.onclick = () => {
  showMicroToast('Overflow drawer & live preview — try it in the Mac app', { showDownload: true });
};

// ---------------------------------------------------------------------------
let lensMode = 'idle'; // 'idle' | 'running' | 'ready'
let lensRaf = 0;

// Telemetry exposed for programmatic ping-pong verification
window.__astraLens = {
  mode: 'idle',
  phase: 'idle',
  beamY: 0,
  dir: 1,
  wentDown: false,
  wentUp: false,
  minY: 1,
  maxY: 0
};

function activeMarkCount() {
  return lensMarks.filter(m => m.classList.contains('revealed')).length;
}

function updateLensCardReady() {
  const remaining = activeMarkCount();
  lensCard.hidden = false;
  lensCard.classList.remove('is-running', 'is-ready', 'is-clear');
  lensRunningDot.hidden = true;
  lensSep.hidden = true;
  lensElapsed.hidden = true;
  lensFamilyDot.hidden = false;
  lensStopBtn.hidden = true;
  lensDoneBtn.hidden = false;

  if (remaining > 0) {
    lensCard.classList.add('is-ready');
    replaceLabel(lensStatus, remaining + (remaining === 1 ? ' mark found' : ' marks found'));
    replaceLabel(lensDetail, 'Click a mark to inspect.');
  } else {
    lensCard.classList.add('is-clear');
    replaceLabel(lensStatus, 'All clear');
    replaceLabel(lensDetail, 'Every mark reviewed in place.');
  }
}

let pinnedMark = null;

// Pins the reason tip to a mark. Clicking another mark moves it; clicking the
// same mark again keeps it. Marks are never dismissed by a click.
function pinLensMark(btn) {
  if (lensMode !== 'ready' || !btn.classList.contains('revealed')) return;
  if (pinnedMark !== btn) {
    pinnedMark?.classList.remove('is-active');
    pinnedMark = btn;
    btn.classList.add('is-active');
    const note = btn.dataset.note;
    const cut = note.indexOf('. ');
    lensTipKind.textContent = cut > 0 ? note.slice(0, cut + 1) : '';
    lensTipReason.textContent = cut > 0 ? note.slice(cut + 2) : note;
    lensTip.dataset.mark = btn.textContent;
  }
  lensTip.hidden = false;
  positionLensTip();
}

// Above the mark when it fits under the window top, else below; clamped to the
// draft window and kept clear of the Lens card (lab_tip_view placement).
function positionLensTip() {
  if (!pinnedMark || lensTip.hidden) return;
  const frame = draft.getBoundingClientRect();
  const box = pinnedMark.getClientRects()[0] || pinnedMark.getBoundingClientRect();
  const maxW = Math.min(340, frame.width - 24);
  lensTip.style.maxWidth = maxW + 'px';
  const tipW = lensTip.offsetWidth;
  const tipH = lensTip.offsetHeight;
  const center = box.left + box.width / 2 - frame.left;
  const left = Math.max(12, Math.min(center - tipW / 2, frame.width - 12 - tipW));
  const topLimit = 12;
  const bottomLimit = (lensCard.hidden ? frame.height : lensCard.offsetTop) - 8;
  const above = box.top - frame.top - 8 - tipH;
  const below = box.bottom - frame.top + 8;
  const placeAbove = above >= topLimit || below + tipH > bottomLimit;
  lensTip.dataset.side = placeAbove ? 'above' : 'below';
  lensTip.style.left = left + 'px';
  lensTip.style.top = Math.max(topLimit, placeAbove ? above : below) + 'px';
}

function hideLensTip() {
  pinnedMark?.classList.remove('is-active');
  pinnedMark = null;
  lensTip.hidden = true;
}

function clearLensMarks() {
  hideLensTip();
  for (const m of lensMarks) {
    m.classList.remove('revealed');
    m.tabIndex = -1;
  }
}

function stopHeroLens(resetMarks) {
  draftSounds.stop();
  if (lensMode === 'running') hideMicroToast();
  if (lensRaf) {
    cancelAnimationFrame(lensRaf);
    lensRaf = 0;
  }
  lensCanvas.hidden = true;
  heroLensBtn.classList.remove('is-scanning');
  window.__astraLens.mode = resetMarks ? 'idle' : 'ready';
  window.__astraLens.phase = resetMarks ? 'idle' : 'ready';
  lensCanvas.dataset.phase = window.__astraLens.phase;
  if (resetMarks) {
    clearLensMarks();
    lensMode = 'idle';
    lensCard.hidden = true;
    heroLensBtn.setAttribute('aria-pressed', 'false');
  }
}

// Elastic-pendulum turnaround velocity profile from src/lab_scan.rs
function waitingVelNorm(u) {
  const clamped = Math.max(0, Math.min(1, u));
  const sine = Math.pow(Math.max(0, Math.sin(Math.PI * clamped)), 0.75);
  return 0.15 + 0.85 * sine;
}

function runHeroLens() {
  if (lensMode === 'running') {
    stopHeroLens(true);
    return;
  }
  if (lensMode === 'ready') {
    stopHeroLens(true);
    return;
  }
  // Close Alternatives sidebar and any active toast so prose & Lens card stay clear
  if (altsOpen) setAltsOpen(false);
  if (isToastOpen()) hideMicroToast();
  clearLensMarks();
  heroLensBtn.setAttribute('aria-pressed', 'true');

  if (reduced.matches) {
    draftSounds.scan(true);
    lensMode = 'ready';
    for (const m of lensMarks) {
      m.classList.add('revealed');
      m.tabIndex = 0;
    }
    updateLensCardReady();
    return;
  }

  lensMode = 'running';
  atmosphere.pulse(heroLensBtn.getBoundingClientRect());
  draftSounds.scan();
  heroLensBtn.classList.add('is-scanning');
  lensCard.hidden = false;
  lensCard.classList.remove('is-ready', 'is-clear');
  lensCard.classList.add('is-running');
  lensFamilyDot.hidden = true;
  lensRunningDot.hidden = false;
  lensSep.hidden = false;
  lensElapsed.hidden = false;
  lensStatus.textContent = 'Hedges & filler';
  lensDetail.textContent = 'Analyzing with qwen3.5:27b';
  lensElapsed.textContent = '1s';
  lensStopBtn.hidden = false;
  lensDoneBtn.hidden = true;

  const rect = workspace.getBoundingClientRect();
  const stageRect = proseStage.getBoundingClientRect();
  const proseRect = prose.getBoundingClientRect();
  const width = Math.max(1, Math.round(rect.width));
  const height = Math.max(1, Math.round(rect.height));
  const dpr = Math.min(window.devicePixelRatio || 1, width <= 500 ? 1.5 : 2);

  lensCanvas.width = Math.round(width * dpr);
  lensCanvas.height = Math.round(height * dpr);
  lensCanvas.hidden = false;

  let scannedVersion = inkVersion;
  const state = initWebGL(lensCanvas);
  const fallbackCtx = state ? null : lensCanvas.getContext('2d');

  if (state) {
    const { gl, tex } = state;
    gl.viewport(0, 0, lensCanvas.width, lensCanvas.height);
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, snapshotProse(width, height, dpr));
    // The browser composites straight alpha over the live draft.
    gl.disable(gl.BLEND);
  }

  // Measure real text band [bandTop, bandBottom] & horizontal column [textLeft, textRight]
  const bandTopPx = Math.max(24, proseRect.top - rect.top - 4);
  const bandBottomPx = Math.min(height - 96, proseRect.bottom - rect.top + 6);
  const bandTop = bandTopPx / height;
  const bandBottom = Math.max(bandTop + 0.14, bandBottomPx / height);
  const bandSpanPx = Math.max(40, (bandBottom - bandTop) * height);

  const textLeftNorm = Math.max(0.02, (stageRect.left - rect.left) / width);
  const textRightNorm = Math.min(0.98, (stageRect.right - rect.left) / width);
  const marginNorm = 42 / width;
  const scanLeftNorm = Math.max(0, textLeftNorm - marginNorm);
  const scanRightNorm = Math.min(1, textRightNorm + marginNorm);
  const baseStripHalfNorm = 34 / height; // Crisp 34px half-height matching Build 124 default (36px)

  const targets = lensMarks.map(el => {
    const r = el.getBoundingClientRect();
    return {
      el,
      yNorm: (r.top + r.height * 0.5 - rect.top) / height,
      shown: false
    };
  });

  // Ping-pong choreography state (port of src/lab_scan.rs)
  const PASS_SECS = 1.15; // ~1.15s down + ~1.15s back up = ~2.3s full ping-pong
  const TURNAROUND_MEAN = 0.7486;
  const avgSpeedPx = bandSpanPx / PASS_SECS;
  const peakSpeedNorm = (avgSpeedPx / TURNAROUND_MEAN) / height;
  const REVEAL_SECS = 0.98;
  const FADE_OUT_SECS = 0.24;

  let phase = 'waiting-down'; // 'waiting-down' -> 'waiting-up' -> 'revealing' -> 'fading-out'
  let beamY = bandTop;
  let dir = 1;
  let phaseElapsed = 0;
  let totalElapsed = 0;
  let lastNow = performance.now();

  window.__astraLens = {
    mode: 'running',
    phase,
    beamY,
    dir,
    wentDown: false,
    wentUp: false,
    minY: beamY,
    maxY: beamY
  };

  const frame = now => {
    if (lensMode !== 'running') return;
    const dt = Math.min(0.05, Math.max(0.001, (now - lastNow) * 0.001));
    lastNow = now;
    totalElapsed += dt;
    phaseElapsed += dt;

    lensElapsed.textContent = Math.max(1, Math.floor(totalElapsed + 0.35)) + 's';

    let alpha = 1;
    let thicknessScale = 1;
    let bloomBoost = 0;
    let velNorm = 0.8;

    if (phase === 'waiting-down' || phase === 'waiting-up') {
      alpha = Math.min(1, totalElapsed / 0.18);
      // Substep integration at 120Hz for identical turnaround physics across frame rates
      let rem = dt;
      while (rem > 1e-5) {
        const step = Math.min(rem, 1 / 120);
        rem -= step;
        const u = (beamY - bandTop) / Math.max(0.001, bandBottom - bandTop);
        velNorm = waitingVelNorm(u);
        const vNorm = peakSpeedNorm * velNorm;
        if (phase === 'waiting-down') {
          dir = 1;
          beamY += vNorm * step;
          if (beamY > bandTop + (bandBottom - bandTop) * 0.5) window.__astraLens.wentDown = true;
          if (beamY >= bandBottom) {
            beamY = bandBottom - (beamY - bandBottom);
            phase = 'waiting-up';
            dir = -1;
            phaseElapsed = 0;
          }
        } else {
          dir = -1;
          beamY -= vNorm * step;
          if (beamY < bandBottom - (bandBottom - bandTop) * 0.35) window.__astraLens.wentUp = true;
          if (beamY <= bandTop) {
            beamY = bandTop;
            phase = 'revealing';
            atmosphere.pulse(heroLensBtn.getBoundingClientRect());
            draftSounds.reveal();
            dir = 1;
            phaseElapsed = 0;
            break;
          }
        }
      }
    } else if (phase === 'revealing') {
      dir = 1;
      velNorm = 0.85;
      const p = Math.min(1, phaseElapsed / REVEAL_SECS);
      beamY = bandTop + (bandBottom - bandTop) * p;
      alpha = 1;

      for (const item of targets) {
        if (!item.shown && beamY >= item.yNorm - 0.015) {
          item.shown = true;
          item.el.classList.add('revealed');
          item.el.tabIndex = 0;
        }
      }

      if (p >= 1) {
        phase = 'fading-out';
        phaseElapsed = 0;
        beamY = bandBottom;
      }
    } else if (phase === 'fading-out') {
      dir = 1;
      const p = Math.min(1, phaseElapsed / FADE_OUT_SECS);
      const easeOut = 1 - Math.pow(1 - p, 2);
      alpha = Math.max(0, 1 - Math.pow(p, 1.6));
      thicknessScale = Math.max(0.06, 1 - 0.94 * easeOut);
      bloomBoost = Math.sin(p * Math.PI) * 0.55;
      velNorm = (1 - p) * 0.4;
      if (p >= 1) {
        draftSounds.finish();
        lensRaf = 0;
        lensCanvas.hidden = true;
        heroLensBtn.classList.remove('is-scanning');
        lensMode = 'ready';
        window.__astraLens.mode = 'ready';
        window.__astraLens.phase = 'ready';
        lensCanvas.dataset.phase = 'ready';
        for (const item of targets) {
          item.el.classList.add('revealed');
          item.el.tabIndex = 0;
        }
        updateLensCardReady();
        return;
      }
    }

    // Update live telemetry
    window.__astraLens.phase = phase;
    window.__astraLens.beamY = beamY;
    window.__astraLens.dir = dir;
    window.__astraLens.minY = Math.min(window.__astraLens.minY, beamY);
    window.__astraLens.maxY = Math.max(window.__astraLens.maxY, beamY);
    lensCanvas.dataset.phase = phase;
    lensCanvas.dataset.beamY = beamY.toFixed(4);
    lensCanvas.dataset.dir = String(dir);

    const stripHalf = Math.max(2 / height, baseStripHalfNorm * thicknessScale);

    if (state) {
      const {
        gl, prog, buf, tex, aPos, uTex, uTime, uBeamY, uStripHalf,
        uStrength, uAlpha, uDir, uVelNorm, uBloom, uTextX, uScanX, uTexel
      } = state;
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.useProgram(prog);
      gl.bindBuffer(gl.ARRAY_BUFFER, buf);
      gl.enableVertexAttribArray(aPos);
      gl.vertexAttribPointer(aPos, 2, gl.FLOAT, false, 0, 0);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, tex);
      // Keep the refraction and mark positions on the live words even if
      // the reader switches typefaces halfway through a scan.
      if (scannedVersion !== inkVersion) {
        scannedVersion = inkVersion;
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, snapshotProse(width, height, dpr));
        for (const target of targets) {
          const box = target.el.getBoundingClientRect();
          target.yNorm = (box.top + box.height / 2 - workspace.getBoundingClientRect().top) / height;
        }
      }
      gl.uniform1i(uTex, 0);
      gl.uniform1i(state.uPaper, document.body.dataset.world === 'morning');
      gl.uniform1f(uTime, totalElapsed);
      gl.uniform1f(uBeamY, beamY);
      gl.uniform1f(uStripHalf, stripHalf);
      gl.uniform1f(uStrength, 1.15);
      gl.uniform1f(uAlpha, alpha);
      gl.uniform1f(uDir, dir);
      gl.uniform1f(uVelNorm, velNorm);
      gl.uniform1f(uBloom, bloomBoost);
      gl.uniform2f(uTextX, textLeftNorm, textRightNorm);
      gl.uniform2f(uScanX, scanLeftNorm, scanRightNorm);
      gl.uniform2f(uTexel, dpr / lensCanvas.width, dpr / lensCanvas.height);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    } else if (fallbackCtx) {
      drawFallbackBeam(fallbackCtx, lensCanvas.width, lensCanvas.height, beamY, stripHalf, alpha, scanLeftNorm, scanRightNorm);
    }

    lensRaf = requestAnimationFrame(frame);
  };

  lensRaf = requestAnimationFrame(frame);
}

heroLensBtn.onclick = runHeroLens;
lensStopBtn.onclick = () => stopHeroLens(true);
lensDoneBtn.onclick = () => stopHeroLens(true);

reduced.onchange = () => {
  if (!reduced.matches) return;
  outgoing?.remove();
  for (const animation of proseStage.getAnimations()) animation.cancel();
  if (lensMode === 'running') {
    stopHeroLens(false);
    lensMode = 'ready';
    for (const m of lensMarks) {
      m.classList.add('revealed');
      m.tabIndex = 0;
    }
    updateLensCardReady();
  }
};

draft.onkeydown = event => {
  if (event.altKey || event.metaKey || event.ctrlKey) return;
  if (event.key === 'Escape') {
    if (isDownloadMenuOpen()) {
      event.preventDefault();
      closeDownloadMenu(true);
      return;
    }
    if (isToastOpen() && lensMode !== 'running') {
      event.preventDefault();
      event.stopPropagation();
      hideMicroToast();
      return;
    }
    if (lensMode !== 'idle') {
      event.preventDefault();
      event.stopPropagation();
      stopHeroLens(true);
      heroLensBtn.focus();
      return;
    }
    if (altsOpen) {
      event.preventDefault();
      event.stopPropagation();
      setAltsOpen(false);
      return;
    }
  }
  if (event.key === 'ArrowRight' || event.key === 'ArrowLeft') {
    event.preventDefault();
    cycle(event.key === 'ArrowRight' ? 1 : -1);
  }
};

$('.skip').onclick = () => draft.focus({ preventScroll: true });

renderProse();

// ---------------------------------------------------------------------------
// Film selection is also available from the hero command palette.
const selectVideoTrack = choices('#video-switch', setupCinema($('.cinema')));

// ---------------------------------------------------------------------------
// Cloud | Local AI Settings Switcher (#local), same order as the app's `Use` control
// ---------------------------------------------------------------------------
function show(selector, index) {
  all(selector).forEach((element, i) => { element.setAttribute('aria-hidden', i !== index); });
}
const service = choices('#service', index => {
  show('.settings img', index);
  show('#local .detail p', index);
});

// ---------------------------------------------------------------------------
// Shared Download popover
// ---------------------------------------------------------------------------
const downloadMenu = $('#download-menu');
const downloadTriggers = all('[data-download-trigger]');
const installCommand = $('#dl-install-cmd').textContent;
const copyButton = $('#dl-copy-install');
let copyTimer;
let activeDownloadTrigger = null;

function isDownloadMenuOpen() {
  return Boolean(downloadMenu && !downloadMenu.hidden);
}

function positionDownloadMenu(trigger) {
  if (!downloadMenu || !trigger) return;
  const rect = trigger.getBoundingClientRect();
  const menuW = downloadMenu.offsetWidth;
  const menuH = downloadMenu.offsetHeight;
  const margin = 12;
  const vw = document.documentElement.clientWidth;
  const isFooter = trigger.dataset.downloadTrigger === 'footer';
  const place = (left, top) => {
    downloadMenu.style.translate = Math.round(left) + 'px ' + Math.round(top) + 'px';
  };

  // Use empty masthead space rather than covering the headline on wide screens.
  const beside = !isFooter && rect.left - menuW - 20 > $('.brand').getBoundingClientRect().right;
  downloadMenu.classList.toggle('is-beside', beside);
  if (beside) {
    downloadMenu.classList.remove('is-above');
    place(rect.left - menuW - 12, margin);
    return;
  }

  let left = isFooter
    ? rect.left + (rect.width - menuW) / 2
    : rect.right - menuW;
  left = Math.max(margin, Math.min(vw - menuW - margin, left));

  let openAbove = isFooter && (rect.top - menuH - 10 >= margin);
  if (!isFooter && rect.bottom + menuH + 10 > window.innerHeight - margin && rect.top - menuH - 10 >= margin) {
    openAbove = true;
  }

  const top = openAbove
    ? rect.top + window.scrollY - menuH - 10
    : rect.bottom + window.scrollY + 10;

  downloadMenu.classList.toggle('is-above', openAbove);
  place(left + window.scrollX, top);
}

function closeDownloadMenu(restoreFocus = false) {
  if (!downloadMenu || downloadMenu.hidden) return;
  const prev = activeDownloadTrigger;
  activeDownloadTrigger = null;
  for (const t of downloadTriggers) t.setAttribute('aria-expanded', 'false');
  downloadMenu.hidden = true;
  clearTimeout(copyTimer);
  if (restoreFocus && prev) prev.focus();
}

function openDownloadMenu(trigger) {
  if (!downloadMenu || !trigger) return;
  if (activeDownloadTrigger === trigger && !downloadMenu.hidden) {
    closeDownloadMenu(false);
    return;
  }
  for (const t of downloadTriggers) t.setAttribute('aria-expanded', String(t === trigger));
  activeDownloadTrigger = trigger;
  copyButton.classList.remove('is-copied');
  copyButton.textContent = 'Copy';
  const fromFooter = trigger.dataset.downloadTrigger === 'footer';
  downloadMenu.classList.toggle('from-footer', fromFooter);
  downloadMenu.classList.toggle('is-above', fromFooter);
  downloadMenu.hidden = false;
  positionDownloadMenu(trigger);
  copyButton.focus({ preventScroll: true });
}

async function copyText(text) {
  if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // Fall through to execCommand fallback.
    }
  }
  const ta = document.createElement('textarea');
  ta.value = text;
  ta.setAttribute('readonly', '');
  ta.style.position = 'fixed';
  ta.style.top = '-9999px';
  ta.style.opacity = '0';
  document.body.appendChild(ta);
  ta.select();
  let ok = false;
  try {
    ok = document.execCommand('copy');
  } catch {
    ok = false;
  }
  ta.remove();
  return ok;
}

for (const trigger of downloadTriggers) {
  trigger.addEventListener('click', event => {
    event.stopPropagation();
    openDownloadMenu(trigger);
  });
}

copyButton.onclick = async () => {
  trackEvent('install_copy', { t: 'panel' });
  const copied = await copyText(installCommand);
  if (!isDownloadMenuOpen()) return;
  copyButton.classList.toggle('is-copied', copied);
  replaceLabel(copyButton, copied ? 'Copied' : 'Retry');
  clearTimeout(copyTimer);
  copyTimer = setTimeout(() => {
    copyButton.classList.remove('is-copied');
    replaceLabel(copyButton, 'Copy');
  }, 1800);
};

// ---------------------------------------------------------------------------
// Cookie-free first-party analytics (same-origin POST /e via sendBeacon)
// ---------------------------------------------------------------------------
function analyticsOptOut() {
  return (
    navigator.doNotTrack === '1' ||
    navigator.doNotTrack === 'yes' ||
    window.doNotTrack === '1' ||
    navigator.globalPrivacyControl === true
  );
}

function deviceClass() {
  if (window.innerWidth <= 640) return 'mobile';
  if (window.innerWidth <= 1024 && matchMedia('(pointer: coarse)').matches) return 'tablet';
  return 'desktop';
}

function referrerHost() {
  if (!document.referrer) return '';
  try {
    const host = new URL(document.referrer).hostname.toLowerCase();
    if (!host || host === location.hostname.toLowerCase() || host === 'localhost' || /^\d+(?:\.\d+){3}$/.test(host)) {
      return '';
    }
    return host;
  } catch {
    return '';
  }
}

function trackEvent(event, fields) {
  if (analyticsOptOut()) return;
  const payload = fields ? { e: event, ...fields } : { e: event };
  const body = JSON.stringify(payload);
  try {
    if (navigator.sendBeacon && navigator.sendBeacon('/e', body)) return;
  } catch {
    // Fall through to keepalive fetch if sendBeacon is unavailable.
  }
  try {
    fetch('/e', { method: 'POST', body, keepalive: true, credentials: 'omit' }).catch(() => {});
  } catch {
    // Analytics must never break the page.
  }
}

for (const link of all('[data-download-link]')) {
  const target = link.id === 'tb-toast-link' ? 'toast' : 'panel';
  link.addEventListener('click', () => trackEvent('download_click', { t: target }));
}

for (const link of all('[data-repo-link]')) {
  link.addEventListener('click', () => trackEvent('github_click', { t: 'footer' }));
}

for (const reel of all('.cinema video')) {
  const target = reel.id === 'maker-video' ? 'maker' : 'launch';
  reel.addEventListener('play', () => trackEvent('film_play', { t: target }), { once: true });
}

trackEvent('pageview', { d: deviceClass(), r: referrerHost() });

document.addEventListener('click', event => {
  if (!isDownloadMenuOpen()) return;
  if (downloadMenu.contains(event.target)) return;
  if (event.target.closest('[data-download-trigger]')) return;
  closeDownloadMenu(false);
});

window.addEventListener('resize', () => {
  positionLensTip();
  if (isDownloadMenuOpen() && activeDownloadTrigger) {
    positionDownloadMenu(activeDownloadTrigger);
  }
});

// ---------------------------------------------------------------------------
// Command Palette (⌘ P)
// ---------------------------------------------------------------------------
const palette = $('dialog');
const input = $('dialog input');
const results = $('#results');
function openDownload() {
  $('#dl-dmg-link').click();
}

const commands = [
  ['Download for macOS', '↓', null, openDownload],
  ['Toggle Alternatives sidebar', '⌘ \\', draft, () => setAltsOpen(!altsOpen)],
  ['Next alternative', '⌥ ]', draft, () => cycle(1)],
  ['Previous alternative', '⌥ [', draft, () => cycle(-1)],
  ['Ghost or revive text', '⌘ /', draft, toggleFade],
  ['Run Lens on draft', '⌘ K', draft, runHeroLens],
  ['Watch Launch Film', '', $('#film'), () => selectVideoTrack(0)],
  ['Watch Maker Demo', '', $('#film'), () => selectVideoTrack(1)],
  ['Cloud AI', '', $('#local'), () => service(0)],
  ['Local AI', '', $('#local'), () => service(1)],
  ['Why I built this', '', $('#why')],
  ['Native speed', '', $('#speed')]
];
let matches = [];
let selected = 0;

function choose(index) {
  selected = index;
  for (const [i, row] of [...results.children].entries()) {
    row.setAttribute('aria-selected', i === index);
  }
  const row = results.children[index];
  if (!row) {
    input.removeAttribute('aria-activedescendant');
    return;
  }
  input.setAttribute('aria-activedescendant', row.id);
  row.scrollIntoView({ block: 'nearest', behavior: 'instant' });
}
function run(index) {
  if (!matches[index]) return;
  const [, , target, action] = matches[index];
  palette.close();
  action?.();
  if (!target) return;
  if (target !== draft) target.tabIndex = -1;
  target.focus({ preventScroll: true });
  target.scrollIntoView({ block: 'center' });
}
function filter() {
  const query = input.value.trim().toLowerCase();
  matches = commands.filter(([name]) => name.toLowerCase().includes(query));
  $('#none').hidden = matches.length > 0;
  results.replaceChildren(...matches.map(([name, keys], i) => {
    const row = document.createElement('li');
    row.id = 'command-' + i;
    row.setAttribute('role', 'option');
    row.textContent = name;
    const shortcut = document.createElement('kbd');
    shortcut.textContent = keys;
    row.append(shortcut);
    row.onclick = () => run(i);
    row.onpointermove = () => { if (selected !== i) choose(i); };
    return row;
  }));
  choose(0);
}
function openPalette() {
  closeDownloadMenu(false);
  palette.showModal();
  input.value = '';
  filter();
  input.focus();
}
$('#close').onclick = () => palette.close();
palette.onclick = event => {
  if (event.target === palette) palette.close();
};
input.oninput = filter;
input.onkeydown = event => {
  if (event.isComposing || !matches.length) return;
  if (event.key === 'Enter') {
    event.preventDefault();
    run(selected);
  }
  if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
    event.preventDefault();
    choose(wrap(selected + (event.key === 'ArrowDown' ? 1 : -1), matches.length));
  }
};
document.addEventListener('keydown', event => {
  const key = event.key.toLowerCase();
  const cmd = event.metaKey || event.ctrlKey;
  if (cmd && key === 'p' && !event.altKey && !event.shiftKey) {
    event.preventDefault();
    if (!event.repeat) {
      if (palette.open) palette.close();
      else openPalette();
    }
    return;
  }
  if (palette.open) return;
  if (event.key === 'Escape') {
    if (isDownloadMenuOpen()) {
      event.preventDefault();
      closeDownloadMenu(true);
      return;
    }
    if (isToastOpen() && lensMode !== 'running') {
      event.preventDefault();
      hideMicroToast();
      return;
    }
    if (lensMode !== 'idle') {
      event.preventDefault();
      stopHeroLens(true);
      return;
    }
    if (altsOpen) {
      event.preventDefault();
      setAltsOpen(false);
      return;
    }
  }
  if (cmd && key === 'k' && !event.altKey && !event.shiftKey) {
    event.preventDefault();
    if (draft.getBoundingClientRect().bottom <= 0 || draft.getBoundingClientRect().top >= innerHeight) {
      draft.scrollIntoView({ block: 'center' });
    }
    runHeroLens();
    return;
  }
  if (cmd && key === '\\' && !event.altKey && !event.shiftKey) {
    event.preventDefault();
    setAltsOpen(!altsOpen);
    return;
  }
  const bounds = draft.getBoundingClientRect();
  if (bounds.top >= innerHeight || bounds.bottom <= 0) return;
  if (event.altKey && ['BracketLeft', 'BracketRight'].includes(event.code)) {
    event.preventDefault();
    cycle(event.code === 'BracketLeft' ? -1 : 1);
  }
  if (!cmd || event.altKey) return;
  if (key === '/') {
    event.preventDefault();
    toggleFade();
  }
});
