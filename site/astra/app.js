'use strict';

const $ = selector => document.querySelector(selector);
const all = selector => [...document.querySelectorAll(selector)];
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const wrap = (index, length) => (index + length) % length;

// Single config object for the 2-video showcase.
// Note: launch-film.mp4 is the v10 local preview draft (720p30, 59.13s) ready to swap when final master lands.
// To enable Maker Demo, set maker.src to the exported MP4 path (1-line swap).
const VIDEO_TRACKS = {
  launch: {
    id: 'launch',
    label: 'Launch Film',
    src: '../assets/video/launch-film.mp4',
    poster: 'launch-film-poster.webp',
    caption: 'Launch Film (0:59) · Alternatives, Ghosting, Lens, local and cloud AI, and agent review in Thoughtbox.'
  },
  maker: {
    id: 'maker',
    label: 'Maker Demo',
    src: null,
    poster: '../assets/img/v2/hero.webp',
    caption: 'Maker Demo · Personal walkthrough slot ready for Iury\'s exported clip.'
  }
};

// Single easy-to-edit array for the "Why I built this" inspirations section.
// Keep quotes and URLs null until exact verbatim text and permalinks are confirmed.
const INSPIRATIONS = [
  {
    tag: 'Personal software',
    author: 'Jason Fried',
    role: '37signals',
    note: 'A reminder that a writing tool should be shaped around how you actually think, not stretched to satisfy every team workflow.',
    quote: null,
    url: null,
    status: 'Reference thread · link coming soon'
  },
  {
    tag: 'Writing to think',
    author: 'Dwarkesh Patel',
    role: 'Essayist & host',
    note: 'On using writing to test ideas in the open, keep what holds up under scrutiny, and cut the sentences that only sound clever.',
    quote: null,
    url: null,
    status: 'Reference thread · link coming soon'
  },
  {
    tag: 'Third reference',
    author: 'Reference slot',
    role: 'To be confirmed',
    note: 'Reserved for the third builder and post from Iury\'s inspiration list, added verbatim once the exact link is confirmed.',
    quote: null,
    url: null,
    status: 'Slot ready in INSPIRATIONS config',
    pending: true
  }
];

// Three bespoke illustrated worlds synced with the hero sky, footer, draft prose, alternatives, and Lens targets.
const WORLDS = [
  {
    id: 'train',
    name: 'The night train',
    file: 'The night train',
    passLabel: 'Hedges & Trim',
    parts: [
      ['slipped', 'wound', 'vanished'],
      [
        'For a moment I could see into every carriage.',
        'I could see inside each carriage.',
        'Every window held a different life.'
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
    parts: [
      ['swallows', 'erases', 'outlasts'],
      [
        'One steady candle does not conquer the dark, it only pushes it back a step.',
        'A single flame cannot empty the night, only hold a circle of clear air.',
        'The light is fragile, and that is why we guard it.'
      ],
      [
        'It is the wick that keeps the candle burning',
        'It is how we tell a real star from a lantern in the fog',
        'It is the craft of looking twice before believing'
      ]
    ],
    paragraphs: [
      [
        { t: 'text', v: 'Out beyond the ridge, the sky ' },
        { t: 'part', i: 0 },
        { t: 'text', v: ' ' },
        { t: 'lens', i: 0, kind: 'trim', v: 'practically', note: 'Trim hedge: “every story” hits cleaner without it.' },
        { t: 'text', v: ' every story we tell about it.' }
      ],
      [
        { t: 'text', v: 'Reading Sagan at night, I return to science as a small flame. ' },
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
    passLabel: 'Hedges & Trim',
    parts: [
      ['settled', 'rolled', 'folded'],
      [
        'The beam never stayed long enough to map the shore.',
        'Each turn gave the sea back its edge, then took it away.',
        'Only the mist kept a memory of where the light had been.'
      ],
      [
        'a first draft works like that lamp',
        'an outline works like that lamp',
        'thinking on paper works like that lamp'
      ]
    ],
    paragraphs: [
      [
        { t: 'text', v: 'Before the fog ' },
        { t: 'part', i: 0 },
        { t: 'text', v: ' ' },
        { t: 'lens', i: 0, kind: 'trim', v: 'completely', note: 'Trim adverb: let the verb carry the weight.' },
        { t: 'text', v: ' over the cove, the water went flat as dark glass.' }
      ],
      [
        { t: 'text', v: 'Every six seconds, the headland lamp swept across the rocks. ' },
        { t: 'part', i: 1 }
      ],
      [
        { t: 'lens', i: 1, kind: 'mark', v: 'In a way,', note: 'Hedge phrase: trust the comparison.' },
        { t: 'text', v: ' ' },
        { t: 'part', i: 2 },
        { t: 'lens', i: 2, kind: 'trim', v: ', just enough light to find the coast', note: 'Trim explanation: the image already says it.' },
        { t: 'text', v: '.' }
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
    card.className = 'insp-card' + (item.pending ? ' is-slot' : '');
    const top = document.createElement('div');
    top.className = 'insp-top';
    const tag = document.createElement('span');
    tag.className = 'insp-tag';
    tag.textContent = item.tag;
    const heading = document.createElement('h3');
    heading.textContent = item.author;
    const role = document.createElement('p');
    role.className = 'insp-role';
    role.textContent = item.role;
    const note = document.createElement('p');
    note.className = 'insp-note';
    note.textContent = item.quote || item.note;
    top.append(tag, heading, role, note);

    const foot = document.createElement('div');
    foot.className = 'insp-foot';
    if (item.url) {
      const link = document.createElement('a');
      link.className = 'insp-link';
      link.href = item.url;
      link.target = '_blank';
      link.rel = 'noopener noreferrer';
      link.textContent = 'Read source →';
      foot.append(link);
    } else {
      const status = document.createElement('span');
      status.textContent = item.status;
      foot.append(status);
    }
    card.append(top, foot);
    return card;
  }));
}

// Hero Worlds + In-Place Alternatives + Ghosting
const draft = $('.draft');
const workspace = $('#workspace');
const prose = $('#prose');
const draftTitle = $('#draft-title');
const sceneMeta = $('#scene-meta');
const shiftBtn = $('#shift-scene');
const fadeBtn = $('#fade');
const heroLensBtn = $('#hero-lens');
const lensCanvas = $('#lens-canvas');
const lensPill = $('#lens-pill');
const lensStatus = $('#lens-status');
const lensDetail = $('#lens-detail');
const lensStopBtn = $('#lens-stop');
const lensResetBtn = $('#lens-reset');
const countOut = $('#count');

const worldState = WORLDS.map(w => ({
  indices: w.parts.map(() => 0),
  faded: w.parts.map(() => false),
  activePart: 0
}));
let worldIndex = 0;
let parts = [];
let lensMarks = [];

function currentWorld() {
  return WORLDS[worldIndex];
}
function currentState() {
  return worldState[worldIndex];
}

function updateControls() {
  const world = currentWorld();
  const state = currentState();
  const idx = state.activePart;
  parts.forEach((btn, i) => {
    btn.classList.toggle('current', i === idx);
    btn.classList.toggle('faded', state.faded[i]);
  });
  countOut.textContent = (state.indices[idx] + 1) + ' of ' + world.parts[idx].length;
  const isFaded = state.faded[idx];
  fadeBtn.setAttribute('aria-pressed', isFaded);
  $('#fade span').textContent = isFaded ? 'Revive' : 'Fade';
}

function cycle(step) {
  const world = currentWorld();
  const state = currentState();
  const idx = state.activePart;
  state.indices[idx] = wrap(state.indices[idx] + step, world.parts[idx].length);
  const btn = parts[idx];
  if (btn) {
    btn.textContent = world.parts[idx][state.indices[idx]];
    if (!reduced.matches) btn.animate([{ opacity: .32 }, {}], { duration: 180 });
  }
  updateControls();
}

function renderProse(animateSwap) {
  const world = currentWorld();
  const state = currentState();
  const build = () => {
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
    prose.classList.add('is-swapping');
    setTimeout(() => {
      build();
      requestAnimationFrame(() => prose.classList.remove('is-swapping'));
    }, 150);
  } else {
    prose.classList.remove('is-swapping');
    build();
  }
}

function setWorld(index, animate = true) {
  stopHeroLens(true);
  worldIndex = wrap(index, WORLDS.length);
  const world = currentWorld();
  document.body.dataset.world = world.id;
  sceneMeta.textContent = (worldIndex + 1) + ' / ' + WORLDS.length + ' · ' + world.name;
  draftTitle.innerHTML = '';
  draftTitle.append(document.createTextNode(world.file));
  const ext = document.createElement('span');
  ext.textContent = '.md';
  draftTitle.append(ext);

  for (const layer of all('.sky-layer, .footer-layer')) {
    layer.classList.toggle('is-active', layer.classList.contains('sky-' + world.id));
  }
  renderProse(animate);
}

shiftBtn.onclick = () => setWorld(worldIndex + 1, true);
$('#prev').onclick = () => cycle(-1);
$('#next').onclick = () => cycle(1);
fadeBtn.onclick = () => {
  const state = currentState();
  state.faded[state.activePart] = !state.faded[state.activePart];
  updateControls();
};

// ---------------------------------------------------------------------------
// In-Place WebGL Liquid-Refraction Lens Shader (ported from shaders.metal)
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
uniform vec2 u_texel;

vec4 sampleBlur(vec2 uv, float radius) {
  vec2 mn = u_texel * 0.5;
  vec2 mx = vec2(1.0) - mn;
  vec2 c = clamp(uv, mn, mx);
  if (radius <= 0.15) return texture2D(u_tex, c);
  vec2 o = u_texel * radius;
  vec4 acc = texture2D(u_tex, c) * 0.32;
  acc += texture2D(u_tex, clamp(uv + vec2( o.x,  0.0), mn, mx)) * 0.17;
  acc += texture2D(u_tex, clamp(uv + vec2(-o.x,  0.0), mn, mx)) * 0.17;
  acc += texture2D(u_tex, clamp(uv + vec2( 0.0,  o.y), mn, mx)) * 0.17;
  acc += texture2D(u_tex, clamp(uv + vec2( 0.0, -o.y), mn, mx)) * 0.17;
  return acc;
}

void main() {
  float signed_y = (v_uv.y - u_beam_y) / max(0.001, u_strip_half);
  float dist = abs(signed_y);
  if (dist >= 1.0 || u_alpha <= 0.001) {
    gl_FragColor = vec4(0.0);
    return;
  }

  float vx = v_uv.x;
  float edge_x = smoothstep(0.0, 0.14, vx) * smoothstep(0.0, 0.14, 1.0 - vx);
  float warp_edge_x = smoothstep(0.0, 0.10, vx) * smoothstep(0.0, 0.10, 1.0 - vx);

  // Flowing liquid-glass waves + prism glint (Thoughtbox shaders.metal DNA)
  float wA = sin(vx * 14.5 + u_time * 3.1 + signed_y * 4.2);
  float wB = cos(vx * 23.0 - u_time * 2.35 - signed_y * 5.4);
  float wC = sin(vx * 8.5 - u_time * 1.55 + wA * 0.85);
  float crest = pow(max(0.0, 0.5 + 0.5 * (wA * 0.55 + wB * 0.45)), 2.1);

  float trail = pow(max(0.0, 1.0 - dist), 2.35);
  float core = exp(-dist * 13.5);
  float glint_pos = fract(u_time * 0.48);
  float glint = exp(-pow((vx - glint_pos) * 7.0, 2.0));

  // Warm amber (#e8a45c) -> lavender (#9a95ea) iridescent optical glow
  vec3 warm = vec3(0.91, 0.64, 0.36);
  vec3 cool = vec3(0.60, 0.58, 0.92);
  float blend = clamp(0.5 + 0.5 * sin(vx * 5.2 - u_time * 1.25 + signed_y * 3.0), 0.0, 1.0);
  vec3 glow_col = mix(warm, cool, clamp(blend * 0.68 + smoothstep(0.04, 0.45, dist) * 0.32, 0.0, 1.0));
  glow_col = mix(glow_col, vec3(1.0, 0.96, 0.90), clamp(0.36 * core + 0.30 * crest * trail + 0.38 * glint * core, 0.0, 0.85));

  float glow_intensity = (trail * (0.40 + 0.48 * crest + 0.30 * glint) + core * (0.68 + 0.35 * glint)) * edge_x * u_strength;

  float warp_env = pow(1.0 - smoothstep(0.08, 1.0, dist), 1.45) * warp_edge_x * u_alpha;
  float replace_mask = pow(1.0 - smoothstep(0.04, 1.0, dist), 1.35) * warp_edge_x * u_alpha;

  // 2D liquid-glass refraction + RGB chromatic dispersion split
  vec2 disp = vec2(wA * 3.6 + wC * 2.0, wB * 3.2 - wA * 1.5) * u_strength * warp_env * u_texel;
  vec2 chroma = vec2(2.3 + 2.5 * glint, 0.55) * u_strength * warp_env * u_texel;
  float blur_r = (1.35 + 1.2 * (0.5 + 0.5 * wA)) * u_strength * warp_env;
  vec2 warped = v_uv + disp;

  vec4 r = sampleBlur(warped - chroma, blur_r);
  vec4 g = sampleBlur(warped, blur_r * 0.85);
  vec4 b = sampleBlur(warped + chroma, blur_r);
  vec3 refracted = vec3(r.r, g.g, b.b);

  vec3 lit = clamp(refracted + glow_col * glow_intensity * 0.72, 0.0, 1.0);
  gl_FragColor = vec4(lit, clamp(replace_mask, 0.0, 1.0));
}
`;

let lensMode = 'idle'; // 'idle' | 'running' | 'ready'
let lensRaf = 0;
let glState = null;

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
    uTexel: gl.getUniformLocation(prog, 'u_texel')
  };
  return glState;
}

// Snapshot the live prose into an offscreen 2D canvas aligned pixel-for-pixel with DOM layout.
function snapshotProse(width, height, dpr) {
  const off = document.createElement('canvas');
  off.width = Math.max(1, Math.round(width * dpr));
  off.height = Math.max(1, Math.round(height * dpr));
  const ctx = off.getContext('2d');
  ctx.scale(dpr, dpr);

  const grad = ctx.createLinearGradient(0, 0, width, height);
  grad.addColorStop(0, '#10162c');
  grad.addColorStop(0.35, '#080d21');
  grad.addColorStop(0.8, '#060b1e');
  grad.addColorStop(1, '#0d1126');
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, width, height);

  const wsRect = workspace.getBoundingClientRect();
  const walker = document.createTreeWalker(prose, NodeFilter.SHOW_TEXT);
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
          const x = r.left - wsRect.left;
          const y = r.top - wsRect.top;
          ctx.fillText(token, x, y);
        }
      }
      offset = end;
    }

    if (el.matches('[data-part]')) {
      range.selectNodeContents(el);
      ctx.strokeStyle = el.classList.contains('current') ? '#e8a45c' : 'rgba(154, 149, 234, 0.6)';
      ctx.lineWidth = 1;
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

function drawFallbackBeam(ctx, width, height, beamY, alpha, time) {
  ctx.clearRect(0, 0, width, height);
  const cy = beamY * height;
  const band = height * 0.22;
  const grad = ctx.createLinearGradient(0, cy - band, 0, cy + band);
  grad.addColorStop(0, 'rgba(154,149,234,0)');
  grad.addColorStop(0.32, `rgba(154,149,234,${0.26 * alpha})`);
  grad.addColorStop(0.5, `rgba(232,164,92,${0.56 * alpha})`);
  grad.addColorStop(0.68, `rgba(154,149,234,${0.24 * alpha})`);
  grad.addColorStop(1, 'rgba(154,149,234,0)');
  ctx.fillStyle = grad;
  ctx.fillRect(0, cy - band, width, band * 2);

  ctx.fillStyle = `rgba(255,244,226,${0.65 * alpha})`;
  const wave = Math.sin(time * 4) * 1.5;
  ctx.fillRect(width * 0.06, cy - 1 + wave, width * 0.88, 2);
}

function activeMarkCount() {
  return lensMarks.filter(m => m.classList.contains('revealed') && !m.classList.contains('dismissed')).length;
}

function updateLensPillReady(customNote) {
  const remaining = activeMarkCount();
  lensPill.hidden = false;
  lensStopBtn.hidden = true;
  lensResetBtn.hidden = false;
  lensPill.classList.remove('is-running', 'is-ready', 'is-clear');
  if (remaining > 0) {
    lensPill.classList.add('is-ready');
    lensStatus.textContent = remaining + (remaining === 1 ? ' mark found' : ' marks found');
    lensDetail.textContent = customNote || 'Click a mark to dismiss';
  } else {
    lensPill.classList.add('is-clear');
    lensStatus.textContent = 'All clear';
    lensDetail.textContent = 'Every mark reviewed in place';
  }
}

function showMarkNote(btn) {
  if (lensMode !== 'ready' || !btn.classList.contains('revealed') || btn.classList.contains('dismissed')) return;
  updateLensPillReady(btn.dataset.note);
}

function dismissLensMark(btn) {
  if (!btn.classList.contains('revealed') || btn.classList.contains('dismissed')) return;
  btn.classList.add('dismissed');
  btn.tabIndex = -1;
  updateLensPillReady();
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
  if (resetMarks) {
    clearLensMarks();
    lensMode = 'idle';
    lensPill.hidden = true;
    heroLensBtn.setAttribute('aria-pressed', 'false');
  }
}

function runHeroLens() {
  if (lensMode === 'running') {
    stopHeroLens(true);
    return;
  }
  clearLensMarks();
  heroLensBtn.setAttribute('aria-pressed', 'true');

  if (reduced.matches) {
    lensMode = 'ready';
    for (const m of lensMarks) {
      m.classList.add('revealed');
      m.tabIndex = 0;
    }
    updateLensPillReady();
    return;
  }

  lensMode = 'running';
  heroLensBtn.classList.add('is-scanning');
  lensPill.hidden = false;
  lensPill.classList.remove('is-ready', 'is-clear');
  lensPill.classList.add('is-running');
  lensStatus.textContent = 'Analyzing';
  lensDetail.textContent = currentWorld().passLabel;
  lensStopBtn.hidden = false;
  lensResetBtn.hidden = true;

  const rect = workspace.getBoundingClientRect();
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

  const wsTop = rect.top;
  const targets = lensMarks.map(el => {
    const r = el.getBoundingClientRect();
    return {
      el,
      yNorm: (r.top + r.height * 0.5 - wsTop) / height,
      shown: false
    };
  });

  const duration = 2400;
  const start = performance.now();

  const frame = now => {
    if (lensMode !== 'running') return;
    const elapsed = now - start;
    const t = Math.min(1, elapsed / duration);
    // Smooth ease-in-out sweep across the draft
    const eased = t < 0.5 ? 2 * t * t : 1 - Math.pow(-2 * t + 2, 2) / 2;
    const beamY = -0.08 + eased * 1.16;
    const fadeEdge = Math.min(1, t * 7) * Math.min(1, (1 - t) * 7);
    const timeSec = elapsed * 0.001;

    for (const item of targets) {
      if (!item.shown && beamY >= item.yNorm - 0.02) {
        item.shown = true;
        item.el.classList.add('revealed');
        item.el.tabIndex = 0;
      }
    }

    if (state) {
      const { gl, prog, buf, tex, aPos, uTex, uTime, uBeamY, uStripHalf, uStrength, uAlpha, uTexel } = state;
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.useProgram(prog);
      gl.bindBuffer(gl.ARRAY_BUFFER, buf);
      gl.enableVertexAttribArray(aPos);
      gl.vertexAttribPointer(aPos, 2, gl.FLOAT, false, 0, 0);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.uniform1i(uTex, 0);
      gl.uniform1f(uTime, timeSec);
      gl.uniform1f(uBeamY, beamY);
      gl.uniform1f(uStripHalf, 0.22);
      gl.uniform1f(uStrength, 1.15);
      gl.uniform1f(uAlpha, fadeEdge);
      gl.uniform2f(uTexel, dpr / lensCanvas.width, dpr / lensCanvas.height);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    } else if (fallbackCtx) {
      drawFallbackBeam(fallbackCtx, lensCanvas.width, lensCanvas.height, beamY, fadeEdge, timeSec);
    }

    if (t < 1) {
      lensRaf = requestAnimationFrame(frame);
    } else {
      lensRaf = 0;
      lensCanvas.hidden = true;
      heroLensBtn.classList.remove('is-scanning');
      lensMode = 'ready';
      for (const item of targets) {
        item.el.classList.add('revealed');
        item.el.tabIndex = 0;
      }
      updateLensPillReady();
    }
  };

  lensRaf = requestAnimationFrame(frame);
}

heroLensBtn.onclick = runHeroLens;
lensStopBtn.onclick = () => stopHeroLens(true);
lensResetBtn.onclick = () => stopHeroLens(true);

draft.onkeydown = event => {
  if (event.altKey || event.metaKey || event.ctrlKey) return;
  if (event.key === 'Escape' && lensMode !== 'idle') {
    event.preventDefault();
    stopHeroLens(true);
    heroLensBtn.focus();
    return;
  }
  if (event.key === 'ArrowRight' || event.key === 'ArrowLeft') {
    event.preventDefault();
    cycle(event.key === 'ArrowRight' ? 1 : -1);
  }
};

for (const link of all('a[href="#alternatives"]')) {
  link.onclick = () => draft.focus({ preventScroll: true });
}

// Initialize World 0 (The night train)
setWorld(0, false);

// ---------------------------------------------------------------------------
// Dedicated 2-Video Showcase Player
// ---------------------------------------------------------------------------
const launchVideo = $('#launch-video');
const trackLaunch = $('#track-launch');
const trackMaker = $('#track-maker');
const cinemaCaption = $('#cinema-caption');

// If VIDEO_TRACKS.maker.src is populated later, mount the video element automatically.
if (VIDEO_TRACKS.maker.src && trackMaker) {
  const v = document.createElement('video');
  v.controls = true;
  v.playsInline = true;
  v.preload = 'metadata';
  v.poster = VIDEO_TRACKS.maker.poster;
  const s = document.createElement('source');
  s.src = VIDEO_TRACKS.maker.src;
  s.type = 'video/mp4';
  v.append(s);
  trackMaker.classList.remove('maker-stage');
  trackMaker.replaceChildren(v);
}

const selectVideoTrack = choices('#video-switch', index => {
  const isLaunch = index === 0;
  trackLaunch.hidden = !isLaunch;
  trackMaker.hidden = isLaunch;
  if (!isLaunch && launchVideo && !launchVideo.paused) launchVideo.pause();
  const makerVid = trackMaker.querySelector('video');
  if (isLaunch && makerVid && !makerVid.paused) makerVid.pause();
  cinemaCaption.textContent = isLaunch ? VIDEO_TRACKS.launch.caption : VIDEO_TRACKS.maker.caption;
});

$('#back-to-launch')?.addEventListener('click', () => selectVideoTrack(0));

// ---------------------------------------------------------------------------
// Real-app Lens Showcase Section (#lens) + Local AI (#local)
// ---------------------------------------------------------------------------
const film = $('#lens-video');
function stopFilm() {
  film.pause();
  film.hidden = true;
}
function play() {
  film.currentTime = 0;
  film.play().catch(() => {
    if (film.paused) film.hidden = true;
  });
}
film.onplaying = () => { film.hidden = false; };
film.onended = stopFilm;
reduced.onchange = () => {
  stopFilm();
  if (lensMode === 'running') {
    stopHeroLens(false);
    lensMode = 'ready';
    for (const m of lensMarks) {
      m.classList.add('revealed');
      m.tabIndex = 0;
    }
    updateLensPillReady();
  }
};
const observer = new IntersectionObserver(entries => {
  if (!entries[0].isIntersecting) return;
  observer.disconnect();
  if (!reduced.matches) play();
}, { threshold: .35 });
observer.observe($('.film'));

function show(selector, index) {
  all(selector).forEach((element, i) => { element.hidden = i !== index; });
}
const pass = choices('#passes', index => {
  observer.disconnect();
  stopFilm();
  show('.film picture', index);
  show('#lens .detail p', index);
  if (!index && !reduced.matches) play();
});
$('#replay').onclick = () => {
  pass(0);
  if (reduced.matches) play();
};
matchMedia('(max-width: 700px)').onchange = () => {
  stopFilm();
  film.load();
};
const service = choices('#service', index => {
  show('.settings img', index);
  show('#local .detail p', index);
});

// ---------------------------------------------------------------------------
// Command Palette (⌘ P)
// ---------------------------------------------------------------------------
const palette = $('dialog');
const input = $('input');
const results = $('#results');
const commands = [
  ['Shift the scene', '', draft, () => setWorld(worldIndex + 1, true)],
  ['Scene: The night train', '', draft, () => setWorld(0, true)],
  ['Scene: The demon-haunted world', '', draft, () => setWorld(1, true)],
  ['Scene: Fogbound lighthouse', '', draft, () => setWorld(2, true)],
  ['Next alternative', '⌥ ]', draft, () => cycle(1)],
  ['Previous alternative', '⌥ [', draft, () => cycle(-1)],
  ['Ghost or revive text', '⌘ /', draft, () => fadeBtn.click()],
  ['Run Lens on hero draft', '⌘ K', draft, () => runHeroLens()],
  ['Watch Launch Film', '', $('#film'), () => selectVideoTrack(0)],
  ['Watch Maker Demo', '', $('#film'), () => selectVideoTrack(1)],
  ['Lens: Typos', '', $('#lens'), () => pass(1)],
  ['Lens: Marks', '', $('#lens'), () => pass(2)],
  ['Lens: Trim', '', $('#lens'), () => pass(3)],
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
  if (event.key === 'Enter') run(selected);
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
  if (event.key === 'Escape' && lensMode !== 'idle') {
    event.preventDefault();
    stopHeroLens(true);
    return;
  }
  if (cmd && key === 'k' && !event.altKey && !event.shiftKey) {
    event.preventDefault();
    draft.scrollIntoView({ block: 'center' });
    runHeroLens();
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
    fadeBtn.click();
  }
});
