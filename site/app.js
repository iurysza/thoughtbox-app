'use strict';

const DOWNLOAD_URL = 'https://github.com/iurysza/thoughtbox-releases/releases/latest';
const RELEASES_URL = 'https://github.com/iurysza/thoughtbox-releases';
const INSTALL_SH_URL = 'https://thoughtbox.ink/install.sh';
const QUICK_INSTALL_CMD = `curl -fsSL ${INSTALL_SH_URL} | sh`;
const HOMEBREW_CMD = 'brew install --cask iurysza/tap/thoughtbox';

const $ = selector => document.querySelector(selector);
const all = selector => [...document.querySelectorAll(selector)];
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const wrap = (index, length) => (index + length) % length;

for (const link of all('[data-download-link]')) link.href = DOWNLOAD_URL;
for (const link of all('[data-releases-link], [data-repo-link]')) link.href = RELEASES_URL;

// Single config object for the 2-video showcase.
const VIDEO_TRACKS = {
  launch: {
    id: 'launch',
    label: 'Launch Film',
    duration: '0:59',
    src: './assets/video/launch-film.mp4',
    poster: './assets/video/launch-film-poster.webp',
    caption: 'Launch Film (0:59) · Alternatives, Ghosting, Lens, local and cloud AI, and agent review in Thoughtbox.'
  },
  maker: {
    id: 'maker',
    label: 'Maker Demo',
    duration: '8:33',
    src: './assets/video/maker-demo.mp4',
    poster: './assets/video/maker-demo-poster.webp',
    caption: 'Maker Demo (8:33) · Unscripted walkthrough of Alternatives, Ghosting, Overflow, Lens, and themes in a live draft.'
  }
};

// Verbatim inspiration posts that shaped Thoughtbox.
const INSPIRATIONS = [
  {
    tag: 'Alternative control',
    author: 'Jason Fried',
    handle: '@jasonfried',
    date: 'Sep 30, 2026',
    paragraphs: [
      '“For years, maybe a decade, I\'ve wanted to build a writing tool that just did a few things I couldn\'t find anywhere else.',
      'A system that mimicked how I think when I write. A system that provided clear affordances, features, and places to do the things I wanted to do. A way to play with my writing as I\'m writing it. A way to settle into just the right way to say something.',
      '[…] Essentially it\'s "alternative control" at the word, sentence, and paragraph level, plus a way to dim stuff back, and stash stuff near by. Not version control, but alternative control.”'
    ],
    url: 'https://x.com/jasonfried/status/2105403067793584590'
  },
  {
    tag: 'Writing to think',
    author: 'Dwarkesh Patel',
    handle: '@dwarkesh_sp',
    date: 'Dec 8, 2026',
    paragraphs: [
      '“I personally feel like I\'m in the downlift era for writing and research.',
      'It\'s hard to stare at a blank Google Doc. And it\'s so tempting, and requires so much less activation energy, to just yap at Claude and then hope than a clear and well organized essay outline (or research synthesis or list of interview questions) comes out the other end.',
      'But whenever I centaur with AI, after 30 minutes of cleaning up shitty AI sentences, deleting bizarre tangents, and fixing confusing organization, I usually end up wishing I\'d just started with a blank sheet of paper instead.”'
    ],
    url: 'https://x.com/dwarkesh_sp/status/2130404937972568198'
  }
];

// Three bespoke illustrated worlds synced with hero sky, dusk footer, live draft,
// Alternatives sidebar, and in-place Lens pass.
// Every alternative in a slot is authored with matched monospace width for 0px vertical jump.
const WORLDS = [
  {
    id: 'train',
    name: 'The night train',
    file: 'The night train',
    passLabel: 'Hedges & filler',
    modelLabel: 'qwen3.5:27b',
    parts: [
      ['slipped', 'drifted', 'steamed'],
      [
        'For a moment I could see into every carriage.',
        'Each bright pane held a quiet, separate life.',
        'Warm amber light spilled across the sleepers.'
      ],
      [
        'in the last one, a man was reading my book.',
        'in the last one, a man looked up and waved.',
        'in the last window I saw my own reflection.'
      ]
    ],
    paragraphs: [
      [
        { t: 'text', v: 'At dusk, the train ' },
        { t: 'part', i: 0 },
        { t: 'text', v: ' ' },
        { t: 'lens', i: 0, kind: 'trim', v: 'silently', note: 'Trim filler: “slipped” already carries the quiet.' },
        { t: 'text', v: ' into the mountains.' }
      ],
      [
        { t: 'text', v: 'One by one, the windows lit up. ' },
        { t: 'part', i: 1 }
      ],
      [
        { t: 'lens', i: 1, kind: 'mark', v: 'Somehow,', note: 'Soft hedge: open straight on the image.' },
        { t: 'text', v: ' ' },
        { t: 'part', i: 2 },
        { t: 'text', v: ' ' },
        { t: 'lens', i: 2, kind: 'trim', v: 'As if he knew the ending.', note: 'Trim: let the scene end on the book.' }
      ]
    ]
  },
  {
    id: 'sagan',
    name: 'The demon-haunted world',
    file: 'A candle in the dark',
    passLabel: 'Clarity & Trim',
    modelLabel: 'qwen3.5:27b',
    parts: [
      ['swallows', 'eclipses', 'outlasts'],
      [
        'One small candle holds back a ring of clear night.',
        'One steady flame keeps a circle of clear air open.',
        'The light is fragile, and that is why we guard it.'
      ],
      [
        'It is the wick that keeps the flame alive',
        'It tells a real star from a harbor beacon',
        'It is the craft of looking twice at night'
      ]
    ],
    paragraphs: [
      [
        { t: 'text', v: 'Out beyond the ridge, the sky ' },
        { t: 'part', i: 0 },
        { t: 'text', v: ' ' },
        { t: 'lens', i: 0, kind: 'trim', v: 'practically', note: 'Trim hedge: “every story” hits cleaner without it.' },
        { t: 'text', v: ' every story we tell.' }
      ],
      [
        { t: 'text', v: 'Reading Sagan at night, science feels like a flame. ' },
        { t: 'part', i: 1 }
      ],
      [
        { t: 'lens', i: 1, kind: 'mark', v: 'Perhaps', note: 'Soft opener: commit to the claim directly.' },
        { t: 'text', v: ' doubt is not the enemy of wonder. ' },
        { t: 'part', i: 2 },
        { t: 'lens', i: 2, kind: 'trim', v: ', after all', note: 'Trim padding: end cleanly on the metaphor.' },
        { t: 'text', v: '.' }
      ]
    ]
  },
  {
    id: 'lighthouse',
    name: 'Fogbound lighthouse',
    file: 'The headland',
    passLabel: 'Hedges & filler',
    modelLabel: 'qwen3.5:27b',
    parts: [
      ['settled', 'wrapped', 'drifted'],
      [
        'The beam never lingered long enough to map the cove.',
        'Each turn gave the gray sea its edge, then moved on.',
        'Only the mist kept a memory of where the light went.'
      ],
      [
        'a messy first draft works like that lamp',
        'an honest outline works just like a lamp',
        'thinking on paper works like that beacon'
      ]
    ],
    paragraphs: [
      [
        { t: 'text', v: 'Before the fog ' },
        { t: 'part', i: 0 },
        { t: 'text', v: ' ' },
        { t: 'lens', i: 0, kind: 'trim', v: 'completely', note: 'Trim adverb: let the verb carry the weight.' },
        { t: 'text', v: ' over the cove, the water went flat.' }
      ],
      [
        { t: 'text', v: 'Every six seconds, the lamp swept across the rocks. ' },
        { t: 'part', i: 1 }
      ],
      [
        { t: 'lens', i: 1, kind: 'mark', v: 'In a way,', note: 'Hedge phrase: trust the comparison.' },
        { t: 'text', v: ' ' },
        { t: 'part', i: 2 },
        { t: 'text', v: '. ' },
        { t: 'lens', i: 2, kind: 'trim', v: 'Just enough to find the coast.', note: 'Trim explanation: the image already says it.' }
      ]
    ]
  }
];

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

// Render Inspirations cards from INSPIRATIONS config
const inspirationsRoot = $('#inspirations');
if (inspirationsRoot) {
  inspirationsRoot.replaceChildren(...INSPIRATIONS.map(item => {
    const card = document.createElement('article');
    card.className = 'insp-card';

    const top = document.createElement('div');
    top.className = 'insp-top';

    const head = document.createElement('div');
    head.className = 'insp-head';

    const authorGroup = document.createElement('div');
    authorGroup.className = 'insp-author-group';
    const heading = document.createElement('h3');
    heading.textContent = item.author;
    const handle = document.createElement('span');
    handle.className = 'insp-handle';
    handle.textContent = item.handle;
    authorGroup.append(heading, handle);

    const tag = document.createElement('span');
    tag.className = 'insp-tag';
    tag.textContent = item.tag;
    head.append(authorGroup, tag);

    const quote = document.createElement('blockquote');
    quote.className = 'insp-quote';
    for (const paraText of item.paragraphs) {
      const p = document.createElement('p');
      p.textContent = paraText;
      quote.append(p);
    }
    top.append(head, quote);

    const foot = document.createElement('div');
    foot.className = 'insp-foot';
    const date = document.createElement('span');
    date.className = 'insp-date';
    date.textContent = item.date;
    const link = document.createElement('a');
    link.className = 'insp-link';
    link.href = item.url;
    link.target = '_blank';
    link.rel = 'noopener';
    link.textContent = 'Read post on X ↗';
    foot.append(date, link);

    card.append(top, foot);
    return card;
  }));
}

// ---------------------------------------------------------------------------
// Hero Worlds + Authentic Build 124 Chrome + Left Alternatives Sidebar
// ---------------------------------------------------------------------------
const draft = $('.draft');
const workspace = $('#workspace');
const proseStage = $('.prose-stage');
const prose = $('#prose');
const draftTitle = $('#draft-title');
const wordcountEl = $('#wordcount');
const sceneMeta = $('#scene-meta');
const shiftBtn = $('#shift-scene');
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

const worldState = WORLDS.map(w => ({
  indices: w.parts.map(() => 0),
  faded: w.parts.map(() => false),
  activePart: 0
}));
let worldIndex = 0;
let altsOpen = false;
let parts = [];
let lensMarks = [];
let toastTimer = 0;
let toastHideTimer = 0;
let toastHovered = false;
const TOAST_MS = 3200;
const TOAST_FADE_MS = 220;

function currentWorld() {
  return WORLDS[worldIndex];
}
function currentState() {
  return worldState[worldIndex];
}

function isToastOpen() {
  return Boolean(toastEl && !toastEl.hidden && toastEl.classList.contains('is-visible'));
}

function hideMicroToast(immediate = false) {
  if (!toastEl || toastEl.hidden) return;
  clearTimeout(toastTimer);
  clearTimeout(toastHideTimer);
  toastTimer = 0;
  toastHideTimer = 0;
  toastHovered = false;
  toastEl.classList.remove('is-visible');
  if (immediate || reduced.matches) {
    toastEl.hidden = true;
    toastEl.classList.remove('is-above-lens');
    return;
  }
  toastHideTimer = setTimeout(() => {
    toastEl.hidden = true;
    toastEl.classList.remove('is-above-lens');
    toastHideTimer = 0;
  }, TOAST_FADE_MS);
}

function scheduleToastDismiss(delay = TOAST_MS) {
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => {
    toastTimer = 0;
    if (!toastHovered) hideMicroToast(false);
  }, delay);
}

function showMicroToast(message, options = {}) {
  if (!toastEl || !toastTextEl) return;
  const { showDownload = false } = options;
  clearTimeout(toastTimer);
  clearTimeout(toastHideTimer);
  toastTimer = 0;
  toastHideTimer = 0;

  toastTextEl.textContent = message;
  if (toastLinkEl) {
    toastLinkEl.href = DOWNLOAD_URL;
    toastLinkEl.hidden = !showDownload;
  }
  const hasLensCard = Boolean(lensCard && !lensCard.hidden);
  toastEl.classList.toggle('is-above-lens', hasLensCard);

  if (toastEl.hidden) {
    toastEl.hidden = false;
    void toastEl.offsetWidth;
  }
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
  toastEl.addEventListener('click', event => {
    if (event.target.closest('a')) {
      hideMicroToast(false);
      return;
    }
    hideMicroToast(false);
  });
}

function updateWordCount() {
  const world = currentWorld();
  const state = currentState();
  // Count active visible words & chars (matches Thoughtbox's live word/char counter; faded parts excluded).
  let full = world.file;
  for (const para of world.paragraphs) {
    full += ' ';
    for (const node of para) {
      if (node.t === 'text') {
        full += node.v;
      } else if (node.t === 'part') {
        if (!state.faded[node.i]) full += world.parts[node.i][state.indices[node.i]];
      } else if (node.t === 'lens') {
        full += node.v;
      }
    }
  }
  const clean = full.replace(/\s+/g, ' ').trim();
  const words = clean ? clean.split(/\s+/).length : 0;
  const chars = clean.length;
  wordcountEl.textContent = `${words} ${words === 1 ? 'word' : 'words'} ${chars} ${chars === 1 ? 'char' : 'chars'}`;
}

function renderAlternativesDrawer() {
  const world = currentWorld();
  const state = currentState();
  const partIdx = state.activePart;
  const variants = world.parts[partIdx];
  const activeIdx = state.indices[partIdx];

  altsTabs.forEach((tab, i) => {
    tab.setAttribute('aria-selected', String(i === partIdx));
  });

  altsRows.replaceChildren(...variants.map((text, rowIdx) => {
    const li = document.createElement('li');
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'tb-alt-row';
    btn.setAttribute('role', 'option');
    btn.setAttribute('aria-selected', String(rowIdx === activeIdx));
    btn.textContent = text;
    btn.onclick = () => {
      state.indices[partIdx] = rowIdx;
      const partBtn = parts[partIdx];
      if (partBtn) {
        partBtn.textContent = text;
        if (!reduced.matches) partBtn.animate([{ opacity: .42 }, {}], { duration: 160 });
      }
      updateControls();
    };
    li.append(btn);
    return li;
  }));
}

function setAltsOpen(open) {
  altsOpen = Boolean(open);
  draft.classList.toggle('alts-open', altsOpen);
  altsToggleBtn.setAttribute('aria-pressed', String(altsOpen));
  altsDrawer.setAttribute('aria-hidden', String(!altsOpen));
  if (altsOpen) renderAlternativesDrawer();
}

function updateControls() {
  const world = currentWorld();
  const state = currentState();
  const idx = state.activePart;
  const paras = all('#prose p');
  paras.forEach(p => p.classList.remove('is-active-para'));

  parts.forEach((btn, i) => {
    const isCurrent = i === idx;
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

function cycle(step) {
  const world = currentWorld();
  const state = currentState();
  const idx = state.activePart;
  state.indices[idx] = wrap(state.indices[idx] + step, world.parts[idx].length);
  const btn = parts[idx];
  if (btn) {
    btn.textContent = world.parts[idx][state.indices[idx]];
    if (!reduced.matches) btn.animate([{ opacity: .42 }, {}], { duration: 160 });
  }
  updateControls();
}

function toggleFade() {
  const state = currentState();
  const idx = state.activePart;
  state.faded[idx] = !state.faded[idx];
  updateControls();
  showMicroToast(state.faded[idx] ? 'Passage ghosted · ⌘/ to revive' : 'Passage revived');
}

function renderProse(animateSwap) {
  const world = currentWorld();
  const state = currentState();
  const build = () => {
    draftTitle.textContent = world.file;
    const frag = document.createDocumentFragment();
    for (const para of world.paragraphs) {
      const p = document.createElement('p');
      for (const node of para) {
        if (node.t === 'text') {
          p.append(document.createTextNode(node.v));
        } else if (node.t === 'part') {
          const btn = document.createElement('button');
          btn.type = 'button';
          btn.dataset.part = String(node.i);
          btn.dataset.idx = String(state.indices[node.i]);
          btn.textContent = world.parts[node.i][state.indices[node.i]];
          btn.onclick = () => {
            state.activePart = node.i;
            cycle(1);
          };
          p.append(btn);
        } else if (node.t === 'lens') {
          const btn = document.createElement('button');
          btn.type = 'button';
          btn.className = 'lens-mark';
          btn.dataset.lens = String(node.i);
          btn.dataset.kind = node.kind;
          btn.dataset.note = node.note;
          btn.title = node.note;
          btn.tabIndex = -1;
          btn.textContent = node.v;
          btn.onclick = () => dismissLensMark(btn);
          btn.onpointerenter = () => showMarkNote(btn);
          btn.onfocus = () => showMarkNote(btn);
          p.append(btn);
        }
      }
      frag.append(p);
    }
    prose.replaceChildren(frag);
    parts = all('#prose [data-part]');
    lensMarks = all('#prose .lens-mark');
    updateControls();
  };

  if (animateSwap && !reduced.matches) {
    proseStage.classList.add('is-swapping');
    setTimeout(() => {
      build();
      requestAnimationFrame(() => proseStage.classList.remove('is-swapping'));
    }, 140);
  } else {
    proseStage.classList.remove('is-swapping');
    build();
  }
}

function setWorld(index, animate = true) {
  stopHeroLens(true);
  worldIndex = wrap(index, WORLDS.length);
  const world = currentWorld();
  document.body.dataset.world = world.id;
  sceneMeta.textContent = (worldIndex + 1) + ' / ' + WORLDS.length + ' · ' + world.name;

  for (const layer of all('.sky-layer, .footer-layer')) {
    layer.classList.toggle('is-active', layer.classList.contains('sky-' + world.id));
  }
  renderProse(animate);
}

shiftBtn.onclick = () => setWorld(worldIndex + 1, true);
altsToggleBtn.onclick = () => setAltsOpen(!altsOpen);
altsTabs.forEach((tab, i) => {
  tab.onclick = () => {
    currentState().activePart = i;
    updateControls();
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
// Authentic Thoughtbox Build 124 Metal ScanShader Port (Liquid + Prism Optics)
// + True Elastic-Pendulum Ping-Pong Choreography (src/lab_scan.rs)
// ---------------------------------------------------------------------------
const VERT_SRC = `
attribute vec2 a_pos;
varying vec2 v_uv;
void main() {
  v_uv = a_pos * 0.5 + 0.5;
  v_uv.y = 1.0 - v_uv.y;
  gl_Position = vec4(a_pos, 0.0, 1.0);
}
`;

const FRAG_SRC = `
precision mediump float;
varying vec2 v_uv;
uniform sampler2D u_tex;
uniform float u_time;
uniform float u_beam_y;
uniform float u_strip_half;
uniform float u_strength;
uniform float u_alpha;
uniform float u_dir;
uniform float u_vel_norm;
uniform float u_bloom;
uniform vec2 u_text_x;
uniform vec2 u_scan_x;
uniform vec2 u_texel;

vec4 sampleBlur(vec2 uv, float radius) {
  vec2 mn = u_texel * 0.5;
  vec2 mx = vec2(1.0) - mn;
  vec2 c = clamp(uv, mn, mx);
  if (radius <= 0.12) return texture2D(u_tex, c);
  vec2 o = u_texel * radius;
  vec2 d = o * 0.7071;
  vec4 acc = texture2D(u_tex, c) * 0.24;
  acc += texture2D(u_tex, clamp(uv + vec2( o.x,  0.0), mn, mx)) * 0.11;
  acc += texture2D(u_tex, clamp(uv + vec2(-o.x,  0.0), mn, mx)) * 0.11;
  acc += texture2D(u_tex, clamp(uv + vec2( 0.0,  o.y), mn, mx)) * 0.11;
  acc += texture2D(u_tex, clamp(uv + vec2( 0.0, -o.y), mn, mx)) * 0.11;
  acc += texture2D(u_tex, clamp(uv + vec2( d.x,  d.y), mn, mx)) * 0.08;
  acc += texture2D(u_tex, clamp(uv + vec2(-d.x,  d.y), mn, mx)) * 0.08;
  acc += texture2D(u_tex, clamp(uv + vec2( d.x, -d.y), mn, mx)) * 0.08;
  acc += texture2D(u_tex, clamp(uv + vec2(-d.x, -d.y), mn, mx)) * 0.08;
  return acc;
}

void main() {
  // signed_y > 0 above beam (behind downward travel), < 0 below beam
  float signed_y = (u_beam_y - v_uv.y) / max(0.001, u_strip_half);
  float dist = abs(signed_y);
  if (dist >= 1.0 || u_alpha <= 0.001) {
    gl_FragColor = vec4(0.0);
    return;
  }

  // Exact horizontal coverage across [u_text_x.x, u_text_x.y] with outer margin feather
  float left_span = max(0.004, u_text_x.x - u_scan_x.x);
  float right_span = max(0.004, u_scan_x.y - u_text_x.y);
  float left_t = clamp((v_uv.x - u_scan_x.x) / left_span, 0.0, 1.0);
  float right_t = clamp((u_scan_x.y - v_uv.x) / right_span, 0.0, 1.0);
  float edge_x = smoothstep(0.0, 1.0, left_t) * smoothstep(0.0, 1.0, right_t);
  float warp_edge_x = smoothstep(0.0, 0.55, left_t) * smoothstep(0.0, 0.55, right_t);
  if (edge_x <= 0.001) {
    gl_FragColor = vec4(0.0);
    return;
  }

  float vx = clamp((v_uv.x - u_scan_x.x) / max(0.01, u_scan_x.y - u_scan_x.x), 0.0, 1.0);
  float strength = u_strength * (1.0 + clamp(u_bloom, 0.0, 1.0) * 0.35);

  // Authentic Build 124 palette: LAB_DARK (#c81042) & ACCENT_DARK (#817cd4)
  vec3 u_lab = vec3(0.784, 0.063, 0.259);
  vec3 u_accent = vec3(0.506, 0.486, 0.831);
  vec3 cool_fringe = mix(u_accent, vec3(0.45, 0.88, 0.98), 0.44);
  vec3 warm_fringe = mix(u_lab, vec3(1.0, 0.48, 0.66), 0.28);

  // Liquid waves + directional optical wake
  float wA = sin(vx * 14.5 + u_time * 3.1 + signed_y * 4.2);
  float wB = cos(vx * 23.0 - u_time * 2.35 - signed_y * 5.4);
  float wC = sin(vx * 8.5 - u_time * 1.55 + wA * 0.85);
  float crest = pow(max(0.0, 0.5 + 0.5 * (wA * 0.55 + wB * 0.45)), 2.2);

  float behind = signed_y * (u_dir >= 0.0 ? 1.0 : -1.0);
  float wake_len = mix(0.42, 0.92, clamp(u_vel_norm, 0.2, 1.0));
  float wake = smoothstep(-0.04, 0.06, behind) * pow(max(0.0, 1.0 - behind / wake_len), 2.1);

  // Razor-crisp optical core + tight chromatic shoulder (matches lens_s080.png & lens-running.webp)
  float trail = pow(max(0.0, 1.0 - dist), 2.55);
  float core = exp(-dist * 15.0);
  float glint_pos = fract(u_time * 0.46);
  float glint = exp(-pow((vx - glint_pos) * 7.6, 2.0));

  // Cool cyan-violet upper fringe -> crimson-rose core & lower fringe
  float side_split = smoothstep(-0.35, 0.35, -signed_y);
  float wave_mix = clamp(0.5 + 0.5 * sin(vx * 5.2 - u_time * 1.2 + signed_y * 3.0), 0.0, 1.0);
  vec3 glow_col = mix(warm_fringe, cool_fringe, clamp(side_split * 0.62 + wave_mix * 0.28 + wake * 0.24, 0.0, 1.0));
  glow_col = mix(glow_col, vec3(1.0, 0.93, 0.96), clamp(core * (0.58 + 0.25 * glint) + 0.22 * crest * trail, 0.0, 0.92));

  float glow_intensity = (
    core * (0.76 + 0.30 * glint) +
    trail * (0.34 + 0.42 * crest) +
    wake * 0.26
  ) * edge_x * strength;

  float warp_env = pow(1.0 - smoothstep(0.12, 1.0, dist), 1.35) * warp_edge_x * u_alpha;
  float replace_mask = (1.0 - smoothstep(0.18, 1.0, dist)) * warp_edge_x * u_alpha;

  // Liquid-glass glyph refraction + RGB chromatic aberration split
  vec2 disp = vec2(
    wA * 3.4 + wC * 1.9,
    wB * 2.8 - wA * 1.4 - signed_y * exp(-dist * dist * 4.5) * 3.0
  ) * strength * warp_env * u_texel;
  vec2 chroma = vec2(2.0 + 1.8 * glint, 0.55) * strength * warp_env * u_texel;
  float blur_r = (1.2 + 1.15 * (0.5 + 0.5 * wA)) * strength * warp_env;
  vec2 warped = v_uv + disp;

  vec4 r = sampleBlur(warped - chroma, blur_r);
  vec4 g = sampleBlur(warped, blur_r * 0.85);
  vec4 b = sampleBlur(warped + chroma, blur_r);
  vec3 refracted = vec3(r.r, g.g, b.b);

  vec3 lit = clamp(refracted + glow_col * glow_intensity * 0.68, 0.0, 1.0);
  gl_FragColor = vec4(lit, clamp(replace_mask, 0.0, 1.0));
}
`;

let lensMode = 'idle'; // 'idle' | 'running' | 'ready'
let lensRaf = 0;
let glState = null;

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

function initWebGL(canvas) {
  if (glState) return glState;
  const gl = canvas.getContext('webgl', { alpha: true, antialias: true, premultipliedAlpha: false });
  if (!gl) return null;

  const compile = (type, src) => {
    const sh = gl.createShader(type);
    gl.shaderSource(sh, src);
    gl.compileShader(sh);
    if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) return null;
    return sh;
  };
  const vs = compile(gl.VERTEX_SHADER, VERT_SRC);
  const fs = compile(gl.FRAGMENT_SHADER, FRAG_SRC);
  if (!vs || !fs) return null;

  const prog = gl.createProgram();
  gl.attachShader(prog, vs);
  gl.attachShader(prog, fs);
  gl.linkProgram(prog);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) return null;

  const buf = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, buf);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);

  const tex = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, tex);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);

  glState = {
    gl,
    prog,
    buf,
    tex,
    aPos: gl.getAttribLocation(prog, 'a_pos'),
    uTex: gl.getUniformLocation(prog, 'u_tex'),
    uTime: gl.getUniformLocation(prog, 'u_time'),
    uBeamY: gl.getUniformLocation(prog, 'u_beam_y'),
    uStripHalf: gl.getUniformLocation(prog, 'u_strip_half'),
    uStrength: gl.getUniformLocation(prog, 'u_strength'),
    uAlpha: gl.getUniformLocation(prog, 'u_alpha'),
    uDir: gl.getUniformLocation(prog, 'u_dir'),
    uVelNorm: gl.getUniformLocation(prog, 'u_vel_norm'),
    uBloom: gl.getUniformLocation(prog, 'u_bloom'),
    uTextX: gl.getUniformLocation(prog, 'u_text_x'),
    uScanX: gl.getUniformLocation(prog, 'u_scan_x'),
    uTexel: gl.getUniformLocation(prog, 'u_texel')
  };
  return glState;
}

// Snapshot the live Thoughtbox prose stage pixel-for-pixel into a 2D canvas for WebGL refraction.
function snapshotProse(width, height, dpr) {
  const off = document.createElement('canvas');
  off.width = Math.max(1, Math.round(width * dpr));
  off.height = Math.max(1, Math.round(height * dpr));
  const ctx = off.getContext('2d');
  ctx.scale(dpr, dpr);

  ctx.fillStyle = '#050a1c';
  ctx.fillRect(0, 0, width, height);

  const wsRect = workspace.getBoundingClientRect();
  const walker = document.createTreeWalker(proseStage, NodeFilter.SHOW_TEXT);
  const range = document.createRange();
  ctx.textBaseline = 'top';

  let node;
  while ((node = walker.nextNode())) {
    const str = node.nodeValue;
    if (!str || !str.trim()) continue;
    const el = node.parentElement;
    const style = getComputedStyle(el);
    ctx.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
    ctx.fillStyle = style.color;
    ctx.globalAlpha = parseFloat(style.opacity) || 1;

    const tokens = str.match(/\S+|\s+/g) || [];
    let offset = 0;
    for (const token of tokens) {
      const end = offset + token.length;
      if (token.trim()) {
        range.setStart(node, offset);
        range.setEnd(node, end);
        const r = range.getBoundingClientRect();
        if (r.width > 0 && r.height > 0) {
          ctx.fillText(token, r.left - wsRect.left, r.top - wsRect.top);
        }
      }
      offset = end;
    }

    if (el.matches('[data-part]')) {
      range.selectNodeContents(el);
      ctx.strokeStyle = el.classList.contains('current') ? '#98a8e2' : 'rgba(129, 124, 212, 0.72)';
      ctx.lineWidth = 1.2;
      for (const r of range.getClientRects()) {
        const ux = r.left - wsRect.left;
        const uy = r.bottom - wsRect.top + 3;
        ctx.beginPath();
        ctx.moveTo(ux, uy);
        ctx.lineTo(ux + r.width, uy);
        ctx.stroke();
      }
    }
  }
  ctx.globalAlpha = 1;
  return off;
}

function drawFallbackBeam(ctx, width, height, beamY, stripHalfNorm, alpha, scanLeftNorm, scanRightNorm) {
  ctx.clearRect(0, 0, width, height);
  const cy = beamY * height;
  const band = Math.max(8, stripHalfNorm * height);
  const x0 = scanLeftNorm * width;
  const x1 = scanRightNorm * width;
  const w = x1 - x0;

  const grad = ctx.createLinearGradient(0, cy - band, 0, cy + band);
  grad.addColorStop(0, 'rgba(129,124,212,0)');
  grad.addColorStop(0.28, `rgba(115,224,250,${0.26 * alpha})`);
  grad.addColorStop(0.48, `rgba(200,16,66,${0.62 * alpha})`);
  grad.addColorStop(0.52, `rgba(255,226,238,${0.86 * alpha})`);
  grad.addColorStop(0.72, `rgba(200,16,66,${0.26 * alpha})`);
  grad.addColorStop(1, 'rgba(200,16,66,0)');
  ctx.fillStyle = grad;
  ctx.fillRect(x0, cy - band, w, band * 2);
}

function activeMarkCount() {
  return lensMarks.filter(m => m.classList.contains('revealed') && !m.classList.contains('dismissed')).length;
}

function updateLensCardReady(customNote) {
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
    lensStatus.textContent = remaining + (remaining === 1 ? ' mark found' : ' marks found');
    lensDetail.textContent = customNote || 'Click a mark to dismiss.';
  } else {
    lensCard.classList.add('is-clear');
    lensStatus.textContent = 'All clear';
    lensDetail.textContent = 'Every mark reviewed in place.';
  }
}

function showMarkNote(btn) {
  if (lensMode !== 'ready' || !btn.classList.contains('revealed') || btn.classList.contains('dismissed')) return;
  updateLensCardReady(btn.dataset.note);
}

function dismissLensMark(btn) {
  if (!btn.classList.contains('revealed') || btn.classList.contains('dismissed')) return;
  btn.classList.add('dismissed');
  btn.tabIndex = -1;
  updateLensCardReady();
}

function clearLensMarks() {
  for (const m of lensMarks) {
    m.classList.remove('revealed', 'dismissed');
    m.tabIndex = -1;
  }
}

function stopHeroLens(resetMarks) {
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
  if (isToastOpen()) hideMicroToast(true);
  clearLensMarks();
  heroLensBtn.setAttribute('aria-pressed', 'true');

  if (reduced.matches) {
    lensMode = 'ready';
    for (const m of lensMarks) {
      m.classList.add('revealed');
      m.tabIndex = 0;
    }
    updateLensCardReady();
    return;
  }

  const world = currentWorld();
  lensMode = 'running';
  heroLensBtn.classList.add('is-scanning');
  lensCard.hidden = false;
  lensCard.classList.remove('is-ready', 'is-clear');
  lensCard.classList.add('is-running');
  lensFamilyDot.hidden = true;
  lensRunningDot.hidden = false;
  lensSep.hidden = false;
  lensElapsed.hidden = false;
  lensStatus.textContent = world.passLabel;
  lensDetail.textContent = 'Analyzing with ' + world.modelLabel;
  lensElapsed.textContent = '1s';
  lensStopBtn.hidden = false;
  lensDoneBtn.hidden = true;

  const rect = workspace.getBoundingClientRect();
  const stageRect = proseStage.getBoundingClientRect();
  const proseRect = prose.getBoundingClientRect();
  const width = Math.max(1, Math.round(rect.width));
  const height = Math.max(1, Math.round(rect.height));
  const dpr = Math.min(window.devicePixelRatio || 1, 2);

  lensCanvas.width = Math.round(width * dpr);
  lensCanvas.height = Math.round(height * dpr);
  lensCanvas.hidden = false;

  const snap = snapshotProse(width, height, dpr);
  const state = initWebGL(lensCanvas);
  const fallbackCtx = state ? null : lensCanvas.getContext('2d');

  if (state) {
    const { gl, tex } = state;
    gl.viewport(0, 0, lensCanvas.width, lensCanvas.height);
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, snap);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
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
      gl.uniform1i(uTex, 0);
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
    if (isToastOpen()) {
      event.preventDefault();
      event.stopPropagation();
      hideMicroToast(false);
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

for (const link of all('a[href="#alternatives"]')) {
  link.onclick = () => {
    draft.focus({ preventScroll: true });
    if (link.hasAttribute('data-run-lens')) {
      setTimeout(() => {
        if (lensMode === 'idle') runHeroLens();
      }, 280);
    }
  };
}

// Initialize World 0 (The night train)
setWorld(0, false);

// ---------------------------------------------------------------------------
// Dedicated 2-Video Showcase Player
// ---------------------------------------------------------------------------
const launchVideo = $('#launch-video');
const makerVideo = $('#maker-video');
const trackLaunch = $('#track-launch');
const trackMaker = $('#track-maker');
const cinemaCaption = $('#cinema-caption');

function syncTrackMedia(videoEl, track) {
  if (!videoEl || !track) return;
  if (track.poster) videoEl.poster = track.poster;
  const source = videoEl.querySelector('source');
  if (source && track.src && source.getAttribute('src') !== track.src) {
    source.setAttribute('src', track.src);
    videoEl.load();
  }
}
syncTrackMedia(launchVideo, VIDEO_TRACKS.launch);
syncTrackMedia(makerVideo, VIDEO_TRACKS.maker);

const selectVideoTrack = choices('#video-switch', index => {
  const isLaunch = index === 0;
  trackLaunch.hidden = !isLaunch;
  trackMaker.hidden = isLaunch;
  if (!isLaunch && launchVideo && !launchVideo.paused) launchVideo.pause();
  if (isLaunch && makerVideo && !makerVideo.paused) makerVideo.pause();
  cinemaCaption.textContent = isLaunch ? VIDEO_TRACKS.launch.caption : VIDEO_TRACKS.maker.caption;
});

// ---------------------------------------------------------------------------
// Local / Cloud AI Settings Switcher (#local)
// ---------------------------------------------------------------------------
function show(selector, index) {
  all(selector).forEach((element, i) => { element.hidden = i !== index; });
}
const service = choices('#service', index => {
  show('.settings img', index);
  show('#local .detail p', index);
});

// ---------------------------------------------------------------------------
// BetterShot-style Download Popover (nav + footer triggers, 1-click copy)
// ---------------------------------------------------------------------------
const downloadMenu = $('#download-menu');
const downloadTriggers = all('[data-download-trigger]');
const installCmdEl = $('#dl-install-cmd');
const brewCmdEl = $('#dl-brew-cmd');
const copyButtons = all('[data-copy-kind]');
const copyTimers = new WeakMap();
let activeDownloadTrigger = null;

if (installCmdEl) installCmdEl.textContent = QUICK_INSTALL_CMD;
if (brewCmdEl) brewCmdEl.textContent = HOMEBREW_CMD;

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
  downloadMenu.style.left = Math.round(left + window.scrollX) + 'px';
  downloadMenu.style.top = Math.round(top) + 'px';
}

function closeDownloadMenu(restoreFocus = false) {
  if (!downloadMenu || downloadMenu.hidden) return;
  const prev = activeDownloadTrigger;
  activeDownloadTrigger = null;
  for (const t of downloadTriggers) t.setAttribute('aria-expanded', 'false');
  downloadMenu.hidden = true;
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
  downloadMenu.hidden = false;
  positionDownloadMenu(trigger);
}

async function copyText(text) {
  if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch (_) {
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
  } catch (_) {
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

for (const btn of copyButtons) {
  btn.addEventListener('click', async () => {
    const kind = btn.dataset.copyKind;
    const text = kind === 'brew' ? HOMEBREW_CMD : QUICK_INSTALL_CMD;
    await copyText(text);
    const pill = btn.querySelector('[data-copy-pill]');
    if (pill) pill.textContent = 'Copied ✓';
    btn.classList.add('is-copied');
    const prevTimer = copyTimers.get(btn);
    if (prevTimer) clearTimeout(prevTimer);
    copyTimers.set(btn, setTimeout(() => {
      btn.classList.remove('is-copied');
      if (pill) pill.textContent = 'Copy';
      copyTimers.delete(btn);
    }, 1800));
  });
}

document.addEventListener('click', event => {
  if (!isDownloadMenuOpen()) return;
  if (downloadMenu.contains(event.target)) return;
  if (event.target.closest('[data-download-trigger]')) return;
  closeDownloadMenu(false);
});

window.addEventListener('resize', () => {
  if (isDownloadMenuOpen() && activeDownloadTrigger) {
    positionDownloadMenu(activeDownloadTrigger);
  }
});

// ---------------------------------------------------------------------------
// Command Palette (⌘ P)
// ---------------------------------------------------------------------------
const palette = $('dialog');
const input = $('input');
const results = $('#results');
function openDownload() {
  window.open(DOWNLOAD_URL, '_blank', 'noopener,noreferrer');
}

const commands = [
  ['Download for macOS', '↗', null, openDownload],
  ['Shift the scene', '', draft, () => setWorld(worldIndex + 1, true)],
  ['Scene: The night train', '', draft, () => setWorld(0, true)],
  ['Scene: The demon-haunted world', '', draft, () => setWorld(1, true)],
  ['Scene: Fogbound lighthouse', '', draft, () => setWorld(2, true)],
  ['Toggle Alternatives sidebar', '⌘ \\', draft, () => setAltsOpen(!altsOpen)],
  ['Next alternative', '⌥ ]', draft, () => cycle(1)],
  ['Previous alternative', '⌥ [', draft, () => cycle(-1)],
  ['Ghost or revive text', '⌘ /', draft, toggleFade],
  ['Run Lens on draft', '⌘ K', draft, runHeroLens],
  ['Watch Launch Film', '', $('#film'), () => selectVideoTrack(0)],
  ['Watch Maker Demo', '', $('#film'), () => selectVideoTrack(1)],
  ['Local AI', '', $('#local'), () => service(0)],
  ['Cloud AI', '', $('#local'), () => service(1)],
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
for (const button of all('[data-open]')) button.onclick = openPalette;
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
    if (!event.repeat) palette.open ? palette.close() : openPalette();
    return;
  }
  if (palette.open) return;
  if (event.key === 'Escape') {
    if (isDownloadMenuOpen()) {
      event.preventDefault();
      closeDownloadMenu(true);
      return;
    }
    if (isToastOpen()) {
      event.preventDefault();
      hideMicroToast(false);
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
    draft.scrollIntoView({ block: 'center' });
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
