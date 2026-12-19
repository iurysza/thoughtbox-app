// Automated regression test for site/ resize flicker, resize main-thread stalls,
// and terrain PRNG continuity during horizontal resizes.
//
// Usage:
//   node scripts/test-site-resize.mjs                         # starts ephemeral local server for site/
//   node scripts/test-site-resize.mjs --url http://127.0.0.1:8787
//   node scripts/test-site-resize.mjs --screenshots /tmp/out  # optional visual evidence PNGs
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import zlib from 'node:zlib';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const SITE_DIR = path.join(ROOT, 'site');

function parseArgs(argv) {
  const opts = { url: null, screenshots: null };
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--url' && argv[i + 1]) opts.url = argv[++i];
    else if (argv[i] === '--screenshots' && argv[i + 1]) opts.screenshots = argv[++i];
    else if (argv[i] === '--help' || argv[i] === '-h') {
      console.log('Usage: node scripts/test-site-resize.mjs [--url <url>] [--screenshots <dir>]');
      process.exit(0);
    } else {
      throw new Error(`Unknown argument: ${argv[i]}`);
    }
  }
  return opts;
}

// ---------------------------------------------------------------------------
// Check A (Pure Node): Terrain PRNG continuity across w = 800..1500 (4px step)
// ---------------------------------------------------------------------------
function runCheckA() {
  const src = readFileSync(path.join(SITE_DIR, 'landscape.js'), 'utf8');
  let recordedRidges = [];
  let currentPath = [];
  const mockCtx = {
    scale() {},
    fillStyle: '',
    strokeStyle: '',
    lineWidth: 1,
    globalAlpha: 1,
    fillRect() {},
    clearRect() {},
    save() {},
    restore() {},
    clip() {},
    translate() {},
    beginPath() { currentPath = []; },
    moveTo() {},
    lineTo(x, y) { currentPath.push([x, y]); },
    arc() {},
    roundRect() {},
    fill() {
      if (currentPath.length > 50 && (currentPath.at(-1)[1] === 760 || currentPath.at(-1)[1] >= 319)) {
        recordedRidges.push(currentPath.slice(0, -2));
      }
    },
    stroke() {},
    createRadialGradient() { return { addColorStop() {} }; },
    createLinearGradient() { return { addColorStop() {} }; }
  };
  const sandbox = {
    document: {
      createElement() {
        return { width: 0, height: 0, getContext() { return mockCtx; } };
      }
    },
    Math,
    Array,
    Object,
    Number
  };
  vm.runInNewContext(src + '\nglobalThis.landscape = landscape;', sandbox);

  function sampleRidge(line, w, u) {
    const tx = u * w;
    let best = line[0];
    let bestD = Infinity;
    for (const p of line) {
      const d = Math.abs(p[0] - tx);
      if (d < bestD) { bestD = d; best = p; }
    }
    return best[1];
  }

  let globalMaxJump = 0;
  let worstInfo = null;
  let totalJumpsOver6 = 0;

  for (const place of [0, 1, 2]) {
    let prev = null;
    for (let w = 800; w <= 1500; w += 4) {
      recordedRidges = [];
      sandbox.landscape.map([0, 0, place], w, 1);
      assert.ok(recordedRidges.length >= 5, `Expected >= 5 ridges for place=${place}, got ${recordedRidges.length}`);
      const samples = recordedRidges.map(line =>
        Array.from({ length: 19 }, (_, k) => sampleRidge(line, w, (k + 1) / 20))
      );
      if (prev) {
        assert.equal(samples.length, prev.length, `Ridge count changed at place=${place}, w=${w}`);
        for (let r = 0; r < samples.length; r++) {
          for (let k = 0; k < samples[r].length; k++) {
            const diff = Math.abs(samples[r][k] - prev[r][k]);
            if (diff > globalMaxJump) {
              globalMaxJump = diff;
              worstInfo = { place, w, ridge: r, u: (k + 1) / 20, diff: +diff.toFixed(4) };
            }
            if (diff > 6) totalJumpsOver6++;
          }
        }
      }
      prev = samples;
    }
  }

  assert.ok(
    globalMaxJump <= 6 && totalJumpsOver6 === 0,
    `Check A failed: max ridge jump ${globalMaxJump.toFixed(2)} world-px > 6 (${totalJumpsOver6} jumps > 6, worst: ${JSON.stringify(worstInfo)})`
  );
  const summary = { maxRidgeJumpPx: +globalMaxJump.toFixed(4), jumpsOver6: totalJumpsOver6, worst: worstInfo };
  console.log(`PASS Check A (Pure Node terrain continuity): maxRidgeJumpPx=${summary.maxRidgeJumpPx}, jumpsOver6=${summary.jumpsOver6}`);
  return summary;
}

// ---------------------------------------------------------------------------
// Check B (Static JS): Verify sync draw pairing and resolution governor safety
// ---------------------------------------------------------------------------
function extractFunctionBody(src, signaturePrefix) {
  const start = src.indexOf(signaturePrefix);
  assert.ok(start >= 0, `Could not find ${signaturePrefix} in site/atmosphere.js`);
  const braceStart = src.indexOf('{', start);
  assert.ok(braceStart >= 0, `Could not find opening brace for ${signaturePrefix}`);
  let depth = 0;
  for (let i = braceStart; i < src.length; i++) {
    if (src[i] === '{') depth++;
    else if (src[i] === '}') {
      depth--;
      if (depth === 0) return src.slice(braceStart, i + 1);
    }
  }
  throw new Error(`Unbalanced braces in ${signaturePrefix}`);
}

function runCheckB() {
  const src = readFileSync(path.join(SITE_DIR, 'atmosphere.js'), 'utf8');
  const resizeBody = extractFunctionBody(src, 'function resize(');
  const renderBody = extractFunctionBody(src, 'function render(');

  const canvasWIdx = resizeBody.indexOf('canvas.width =');
  const canvasHIdx = resizeBody.indexOf('canvas.height =');
  const footerWIdx = resizeBody.indexOf('footer.width =');
  const footerHIdx = resizeBody.indexOf('footer.height =');
  const engineResizeIdx = resizeBody.indexOf('engine.resize(');
  const engineDrawIdx = resizeBody.indexOf('engine.draw(');
  const mirrorIdx = resizeBody.indexOf('mirror.drawImage(');
  const footerStampIdx = resizeBody.indexOf('lastFooterDraw =', mirrorIdx);
  const scheduleIdx = resizeBody.lastIndexOf('schedule(');

  assert.ok(canvasWIdx >= 0 && canvasHIdx >= 0, 'Check B: resize() must mutate canvas.width/height');
  assert.ok(footerWIdx >= 0 && footerHIdx >= 0, 'Check B: resize() must mutate footer.width/height');
  assert.ok(engineResizeIdx > Math.max(canvasWIdx, canvasHIdx), 'Check B: engine.resize() must follow canvas dimension mutation');
  assert.ok(engineDrawIdx > engineResizeIdx, 'Check B: resize() must synchronously call engine.draw() after engine.resize()');
  assert.ok(scheduleIdx < 0 || engineDrawIdx < scheduleIdx, 'Check B: engine.draw() must run synchronously before schedule()');
  assert.ok(mirrorIdx > engineDrawIdx, 'Check B: resize() must synchronously mirror into footer after engine.draw()');
  assert.ok(footerStampIdx > mirrorIdx, 'Check B: resize() must update lastFooterDraw after mirroring footer');

  const betweenCanvasAndDraw = resizeBody.slice(canvasWIdx, engineDrawIdx);
  assert.ok(
    !/\b(await|setTimeout|requestAnimationFrame)\b/.test(betweenCanvasAndDraw),
    'Check B: async yield detected between canvas dimension mutation and synchronous engine.draw()'
  );

  assert.ok(
    !/resize\(\s*true\s*\)\s*;\s*return\b/.test(renderBody),
    'Check B: unpainted early return detected after resize(true) inside render()'
  );

  console.log('PASS Check B (Static JS resize guardrails): sync draw, footer mirror, and governor verified');
  return { ok: true };
}

// ---------------------------------------------------------------------------
// Local static server (used when --url is not supplied)
// ---------------------------------------------------------------------------
const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'application/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.webp': 'image/webp',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.svg': 'image/svg+xml',
  '.woff2': 'font/woff2',
  '.mp4': 'video/mp4',
  '.json': 'application/json'
};

async function startStaticServer() {
  const server = http.createServer((req, res) => {
    const pathname = new URL(req.url, 'http://127.0.0.1').pathname;
    const rel = pathname === '/' ? 'index.html' : pathname.replace(/^\/+/, '');
    const file = path.resolve(SITE_DIR, rel);
    if (!file.startsWith(SITE_DIR) || !existsSync(file) || statSync(file).isDirectory()) {
      res.writeHead(404);
      res.end('Not found');
      return;
    }
    const stat = statSync(file);
    const contentType = MIME[path.extname(file).toLowerCase()] || 'application/octet-stream';
    const range = req.headers.range;
    if (range) {
      const m = range.match(/^bytes=(\d*)-(\d*)$/);
      if (m) {
        const start = m[1] ? Number(m[1]) : Math.max(0, stat.size - Number(m[2]));
        const end = m[2] ? Math.min(stat.size - 1, Number(m[2])) : stat.size - 1;
        res.writeHead(206, {
          'content-type': contentType,
          'accept-ranges': 'bytes',
          'content-range': `bytes ${start}-${end}/${stat.size}`,
          'content-length': end - start + 1
        });
        res.end(readFileSync(file).subarray(start, end + 1));
        return;
      }
    }
    res.writeHead(200, {
      'content-type': contentType,
      'content-length': stat.size,
      'accept-ranges': 'bytes'
    });
    res.end(readFileSync(file));
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  return { server, url: `http://127.0.0.1:${port}/` };
}

// ---------------------------------------------------------------------------
// Portable Chromium binary discovery + minimal CDP client
// ---------------------------------------------------------------------------
function findChromeBinary() {
  const candidates = [];
  if (process.env.CHROME_BIN) candidates.push(process.env.CHROME_BIN);

  const pwRoots = [
    path.join(os.homedir(), 'Library', 'Caches', 'ms-playwright'),
    path.join(os.homedir(), '.cache', 'ms-playwright')
  ];
  for (const root of pwRoots) {
    if (!existsSync(root)) continue;
    const dirs = readdirSync(root)
      .filter(d => d.startsWith('chromium-'))
      .sort()
      .reverse();
    for (const d of dirs) {
      candidates.push(
        path.join(root, d, 'chrome-mac-arm64', 'Google Chrome for Testing.app', 'Contents', 'MacOS', 'Google Chrome for Testing'),
        path.join(root, d, 'chrome-mac', 'Google Chrome for Testing.app', 'Contents', 'MacOS', 'Google Chrome for Testing'),
        path.join(root, d, 'chrome-mac-arm64', 'Chromium.app', 'Contents', 'MacOS', 'Chromium'),
        path.join(root, d, 'chrome-mac', 'Chromium.app', 'Contents', 'MacOS', 'Chromium'),
        path.join(root, d, 'chrome-linux', 'chrome')
      );
    }
  }

  candidates.push(
    '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
    '/Applications/Chromium.app/Contents/MacOS/Chromium'
  );

  for (const bin of candidates) {
    if (bin && existsSync(bin)) return bin;
  }
  for (const cmd of ['google-chrome', 'chromium', 'chromium-browser']) {
    try {
      const resolved = execFileSync('which', [cmd], { encoding: 'utf8' }).trim();
      if (resolved && existsSync(resolved)) return resolved;
    } catch {}
  }
  throw new Error('Could not find Chromium/Chrome binary. Set CHROME_BIN or install Playwright Chromium.');
}

function launchChrome(chromeBin, profileDir) {
  return new Promise((resolve, reject) => {
    const args = [
      '--headless=new',
      '--remote-debugging-port=0',
      `--user-data-dir=${profileDir}`,
      '--window-size=1440,900',
      '--no-first-run',
      '--no-default-browser-check',
      '--disable-background-timer-throttling',
      '--disable-renderer-backgrounding',
      '--enable-webgl',
      '--ignore-gpu-blocklist',
      'about:blank'
    ];
    if (process.platform === 'darwin') {
      args.splice(-1, 0, '--use-gl=angle', '--use-angle=metal');
    }
    const proc = spawn(chromeBin, args, { stdio: ['ignore', 'pipe', 'pipe'] });
    let stderr = '';
    const onData = chunk => {
      stderr += chunk.toString();
      const m = stderr.match(/DevTools listening on (ws:\/\/[^\s]+)/);
      if (m) {
        proc.stderr.off('data', onData);
        resolve({ proc, wsUrl: m[1] });
      }
    };
    proc.stderr.on('data', onData);
    proc.on('exit', code => reject(new Error(`Chrome exited ${code}: ${stderr}`)));
  });
}

class CDP {
  constructor(wsUrl) {
    this.ws = new WebSocket(wsUrl);
    this.id = 0;
    this.pending = new Map();
    this.listeners = new Map();
    this.ready = new Promise((res, rej) => {
      this.ws.addEventListener('open', res, { once: true });
      this.ws.addEventListener('error', rej, { once: true });
    });
    this.ws.addEventListener('message', ev => {
      const msg = JSON.parse(ev.data);
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) reject(new Error(`${msg.error.code}: ${msg.error.message}`));
        else resolve(msg.result);
      } else if (msg.method) {
        for (const h of this.listeners.get(msg.method) || []) h(msg.params, msg.sessionId);
      }
    });
  }
  send(method, params = {}, sessionId) {
    const id = ++this.id;
    const payload = sessionId ? { id, method, params, sessionId } : { id, method, params };
    this.ws.send(JSON.stringify(payload));
    return new Promise((resolve, reject) => this.pending.set(id, { resolve, reject }));
  }
  on(method, fn) {
    if (!this.listeners.has(method)) this.listeners.set(method, []);
    this.listeners.get(method).push(fn);
  }
  off(method, fn) {
    const arr = this.listeners.get(method);
    if (!arr) return;
    const idx = arr.indexOf(fn);
    if (idx >= 0) arr.splice(idx, 1);
  }
  close() { this.ws.close(); }
}

// ---------------------------------------------------------------------------
// Pure-Node PNG decoder + sky-band luminance/black-flash detector
// ---------------------------------------------------------------------------
function decodePng(buf) {
  let off = 8;
  let w = 0;
  let h = 0;
  let colorType = 0;
  const idat = [];
  while (off < buf.length) {
    const len = buf.readUInt32BE(off);
    const type = buf.toString('ascii', off + 4, off + 8);
    const data = buf.subarray(off + 8, off + 8 + len);
    if (type === 'IHDR') {
      w = data.readUInt32BE(0);
      h = data.readUInt32BE(4);
      colorType = data[9];
    } else if (type === 'IDAT') {
      idat.push(data);
    }
    off += 12 + len;
  }
  const bpp = colorType === 6 ? 4 : colorType === 2 ? 3 : 4;
  const raw = zlib.inflateSync(Buffer.concat(idat));
  const stride = w * bpp;
  const out = Buffer.alloc(h * stride);
  const paeth = (a, b, c) => {
    const p = a + b - c;
    const pa = Math.abs(p - a);
    const pb = Math.abs(p - b);
    const pc = Math.abs(p - c);
    return pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
  };
  for (let y = 0; y < h; y++) {
    const filter = raw[y * (stride + 1)];
    const src = y * (stride + 1) + 1;
    const dst = y * stride;
    for (let x = 0; x < stride; x++) {
      const v = raw[src + x];
      const a = x >= bpp ? out[dst + x - bpp] : 0;
      const b = y > 0 ? out[dst - stride + x] : 0;
      const c = x >= bpp && y > 0 ? out[dst - stride + x - bpp] : 0;
      let r = v;
      if (filter === 1) r = (v + a) & 255;
      else if (filter === 2) r = (v + b) & 255;
      else if (filter === 3) r = (v + ((a + b) >> 1)) & 255;
      else if (filter === 4) r = (v + paeth(a, b, c)) & 255;
      out[dst + x] = r;
    }
  }
  return { w, h, bpp, data: out };
}

function measureBand(img, x0, x1, y0, y1) {
  const cx0 = Math.max(0, Math.min(img.w - 1, Math.floor(x0)));
  const cx1 = Math.max(cx0 + 1, Math.min(img.w, Math.floor(x1)));
  const cy0 = Math.max(0, Math.min(img.h - 1, Math.floor(y0)));
  const cy1 = Math.max(cy0 + 1, Math.min(img.h, Math.floor(y1)));
  let black = 0;
  let lumSum = 0;
  let count = 0;
  for (let y = cy0; y < cy1; y++) {
    for (let x = cx0; x < cx1; x++) {
      const i = (y * img.w + x) * img.bpp;
      const r = img.data[i];
      const g = img.data[i + 1];
      const b = img.data[i + 2];
      if (r <= 2 && g <= 2 && b <= 2) black++;
      lumSum += 0.2126 * r + 0.7152 * g + 0.0722 * b;
      count++;
    }
  }
  return {
    blackPct: +(100 * black / count).toFixed(2),
    meanLum: +(lumSum / count).toFixed(2)
  };
}

function analyzeSkyFrame(pngBuf) {
  const img = decodePng(pngBuf);
  // Left sky/horizon band (clear of headline and editor card across desktop/compact/mobile)
  const horizon = measureBand(img, img.w * 0.02, img.w * 0.20, Math.min(180, img.h * 0.2), Math.min(300, img.h * 0.34));
  // Top-center header backdrop (clear of brand on left and download pill on right)
  const header = measureBand(img, img.w * 0.35, img.w * 0.65, 10, Math.min(58, img.h * 0.08));
  return {
    w: img.w,
    h: img.h,
    blackPct: Math.max(horizon.blackPct, header.blackPct),
    horizonBlackPct: horizon.blackPct,
    headerBlackPct: header.blackPct,
    meanLum: horizon.meanLum
  };
}

// ---------------------------------------------------------------------------
// In-page instrumentation for Check C
// ---------------------------------------------------------------------------
const INSTRUMENT_SCRIPT = `(() => {
  const d = {
    inRO: false,
    inRAF: false,
    skyResizes: 0,
    footerResizes: 0,
    skyDrawsSameTurn: 0,
    footerDrawsSameTurn: 0,
    unpaintedSkyResizes: 0,
    unpaintedFooterResizes: 0,
    unpaintedResizes: 0,
    skyPendingDraw: false,
    footerPendingDraw: false,
    resizeDurationsMs: [],
    events: []
  };
  window.__resizeDiag = d;

  function isFooterVisible() {
    const echo = document.querySelector('.footer-sky');
    if (!echo) return false;
    const r = echo.getBoundingClientRect();
    return r.bottom > -100 && r.top < window.innerHeight + 100;
  }

  const OrigRO = window.ResizeObserver;
  window.ResizeObserver = class extends OrigRO {
    constructor(cb) {
      super((entries, obs) => {
        d.inRO = true;
        const beforeSky = d.skyResizes;
        const beforeFooter = d.footerResizes;
        const t0 = performance.now();
        try {
          cb(entries, obs);
        } finally {
          const dt = performance.now() - t0;
          d.inRO = false;
          if (d.skyResizes > beforeSky || d.footerResizes > beforeFooter) {
            d.resizeDurationsMs.push(+dt.toFixed(2));
            if (d.skyPendingDraw) {
              d.unpaintedSkyResizes++;
              d.unpaintedResizes++;
              d.events.push({ event: 'RO_UNPAINTED_SKY', dtMs: +dt.toFixed(2), innerWidth: window.innerWidth });
            }
            if (d.footerPendingDraw) {
              d.unpaintedFooterResizes++;
              d.unpaintedResizes++;
              d.events.push({ event: 'RO_UNPAINTED_FOOTER', dtMs: +dt.toFixed(2), innerWidth: window.innerWidth });
            }
          }
        }
      });
    }
  };

  const origRAF = window.requestAnimationFrame.bind(window);
  window.requestAnimationFrame = cb => origRAF(ts => {
    d.inRAF = true;
    const beforeSky = d.skyResizes;
    const beforeFooter = d.footerResizes;
    try {
      cb(ts);
    } finally {
      d.inRAF = false;
      if (d.skyResizes > beforeSky && d.skyPendingDraw) {
        d.unpaintedSkyResizes++;
        d.unpaintedResizes++;
        d.events.push({ event: 'RAF_UNPAINTED_SKY', innerWidth: window.innerWidth });
      }
      if (d.footerResizes > beforeFooter && d.footerPendingDraw) {
        d.unpaintedFooterResizes++;
        d.unpaintedResizes++;
        d.events.push({ event: 'RAF_UNPAINTED_FOOTER', innerWidth: window.innerWidth });
      }
    }
  });

  function hookDim(prop) {
    const desc = Object.getOwnPropertyDescriptor(HTMLCanvasElement.prototype, prop);
    Object.defineProperty(HTMLCanvasElement.prototype, prop, {
      configurable: true,
      enumerable: desc.enumerable,
      get() { return desc.get.call(this); },
      set(v) {
        const cls = this.parentElement?.classList;
        desc.set.call(this, v);
        if (cls?.contains('sky') && prop === 'width') {
          d.skyResizes++;
          d.skyPendingDraw = true;
        } else if (cls?.contains('footer-sky') && prop === 'width' && isFooterVisible()) {
          d.footerResizes++;
          d.footerPendingDraw = true;
        }
      }
    });
  }
  hookDim('width');
  hookDim('height');

  const origDrawArrays = WebGL2RenderingContext.prototype.drawArrays;
  WebGL2RenderingContext.prototype.drawArrays = function(...args) {
    if (this.canvas?.parentElement?.classList?.contains('sky') && d.skyPendingDraw) {
      d.skyPendingDraw = false;
      if (d.inRO) d.skyDrawsSameTurn++;
    }
    return origDrawArrays.apply(this, args);
  };

  const origDrawImage = CanvasRenderingContext2D.prototype.drawImage;
  CanvasRenderingContext2D.prototype.drawImage = function(...args) {
    const cls = this.canvas?.parentElement?.classList;
    if (cls?.contains('footer-sky') && d.footerPendingDraw) {
      d.footerPendingDraw = false;
      if (d.inRO) d.footerDrawsSameTurn++;
    } else if (cls?.contains('sky') && d.skyPendingDraw) {
      d.skyPendingDraw = false;
      if (d.inRO) d.skyDrawsSameTurn++;
    }
    return origDrawImage.apply(this, args);
  };
})();`;

function percentile(sorted, p) {
  if (!sorted.length) return 0;
  const idx = Math.min(sorted.length - 1, Math.ceil((p / 100) * sorted.length) - 1);
  return sorted[idx];
}

// ---------------------------------------------------------------------------
// Browser suite: Check C (instrumentation) + Check D (composited screencast)
// ---------------------------------------------------------------------------
async function runBrowserChecks(targetUrl, screenshotsDir) {
  const chromeBin = findChromeBinary();
  const profileDir = mkdtempSync(path.join(os.tmpdir(), 'thoughtbox-site-resize-'));
  if (screenshotsDir) mkdirSync(screenshotsDir, { recursive: true });

  const { proc, wsUrl } = await launchChrome(chromeBin, profileDir);
  const cdp = new CDP(wsUrl);
  await cdp.ready;

  try {
    const { targetInfos } = await cdp.send('Target.getTargets');
    const pageTarget = targetInfos.find(t => t.type === 'page');
    const { sessionId } = await cdp.send('Target.attachToTarget', {
      targetId: pageTarget.targetId,
      flatten: true
    });
    const { windowId } = await cdp.send('Browser.getWindowForTarget', {
      targetId: pageTarget.targetId
    });

    await cdp.send('Page.enable', {}, sessionId);
    await cdp.send('Runtime.enable', {}, sessionId);
    await cdp.send('Page.addScriptToEvaluateOnNewDocument', { source: INSTRUMENT_SCRIPT }, sessionId);

    const evalVal = async expression => {
      const res = await cdp.send('Runtime.evaluate', { expression, returnByValue: true }, sessionId);
      if (res.exceptionDetails) {
        throw new Error(`Page eval error: ${res.exceptionDetails.text}`);
      }
      return res.result.value;
    };

    const resetDiag = () => evalVal(`(() => {
      const d = window.__resizeDiag;
      d.skyResizes = 0;
      d.footerResizes = 0;
      d.skyDrawsSameTurn = 0;
      d.footerDrawsSameTurn = 0;
      d.unpaintedSkyResizes = 0;
      d.unpaintedFooterResizes = 0;
      d.unpaintedResizes = 0;
      d.skyPendingDraw = false;
      d.footerPendingDraw = false;
      d.resizeDurationsMs.length = 0;
      d.events.length = 0;
      return true;
    })()`);

    const readDiag = () => evalVal(`(() => {
      const d = window.__resizeDiag;
      return {
        world: document.body.dataset.world,
        skyResizes: d.skyResizes,
        footerResizes: d.footerResizes,
        skyDrawsSameTurn: d.skyDrawsSameTurn,
        footerDrawsSameTurn: d.footerDrawsSameTurn,
        unpaintedSkyResizes: d.unpaintedSkyResizes,
        unpaintedFooterResizes: d.unpaintedFooterResizes,
        unpaintedResizes: d.unpaintedResizes,
        resizeDurationsMs: d.resizeDurationsMs.slice(),
        events: d.events.slice(0, 10)
      };
    })()`);

    const setWorld = async targetWorld => {
      for (let tries = 0; tries < 4; tries++) {
        const cur = await evalVal('document.body.dataset.world');
        if (cur === targetWorld) return;
        await evalVal('document.querySelector("#prose button[data-part=\\"0\\"]").click()');
        await sleep(1100);
      }
      const finalWorld = await evalVal('document.body.dataset.world');
      assert.equal(finalWorld, targetWorld, `Failed to switch world to ${targetWorld} (got ${finalWorld})`);
    };

    await cdp.send('Page.navigate', { url: targetUrl }, sessionId);
    await sleep(1800);

    // Optional settled screenshots: dusk 1440x900, morning 1440x900, dusk 390x844
    if (screenshotsDir) {
      await cdp.send('Browser.setWindowBounds', { windowId, bounds: { width: 1440, height: 900 } });
      await sleep(700);
      const duskShot = await cdp.send('Page.captureScreenshot', { format: 'png' }, sessionId);
      writeFileSync(path.join(screenshotsDir, 'dusk-1440x900.png'), Buffer.from(duskShot.data, 'base64'));

      await setWorld('morning');
      await sleep(400);
      const morningShot = await cdp.send('Page.captureScreenshot', { format: 'png' }, sessionId);
      writeFileSync(path.join(screenshotsDir, 'morning-1440x900.png'), Buffer.from(morningShot.data, 'base64'));

      await setWorld('dusk');
      await cdp.send('Browser.setWindowBounds', { windowId, bounds: { width: 390, height: 844 } });
      await sleep(800);
      const mobileShot = await cdp.send('Page.captureScreenshot', { format: 'png' }, sessionId);
      writeFileSync(path.join(screenshotsDir, 'dusk-390x844.png'), Buffer.from(mobileShot.data, 'base64'));

      await cdp.send('Browser.setWindowBounds', { windowId, bounds: { width: 1440, height: 900 } });
      await sleep(600);
    }

    // -----------------------------------------------------------------------
    // Check C: Instrumentation across desktop, compact (890px), mobile (700px)
    //          in dusk, morning, prefers-reduced-motion: reduce, footer-scrolled
    // -----------------------------------------------------------------------
    const sweepWidths = [1360, 1180, 960, 910, 890, 860, 740, 700, 660, 440, 720, 920, 1440];
    const stateResults = {};
    const allDurations = [];
    let totalUnpainted = 0;
    let totalSkyResizes = 0;
    let totalFooterResizes = 0;

    async function runStateSweep(name, setupFn) {
      await setupFn();
      await sleep(250);
      await resetDiag();
      for (const w of sweepWidths) {
        await cdp.send('Browser.setWindowBounds', { windowId, bounds: { width: w, height: 900 } });
        await sleep(55);
      }
      await sleep(250);
      const diag = await readDiag();
      stateResults[name] = diag;
      totalUnpainted += diag.unpaintedResizes;
      totalSkyResizes += diag.skyResizes;
      totalFooterResizes += diag.footerResizes;
      allDurations.push(...diag.resizeDurationsMs);
      assert.ok(diag.skyResizes > 0, `Check C [${name}]: expected sky canvas resizes > 0`);
      assert.equal(
        diag.unpaintedResizes,
        0,
        `Check C [${name}]: unpaintedResizes=${diag.unpaintedResizes} (${JSON.stringify(diag.events)})`
      );
      if (name === 'footer-scrolled') {
        assert.ok(diag.footerResizes > 0, 'Check C [footer-scrolled]: expected visible footer canvas resizes > 0');
        assert.equal(diag.unpaintedFooterResizes, 0, 'Check C [footer-scrolled]: unpainted footer resize detected');
        assert.ok(diag.footerDrawsSameTurn > 0, 'Check C [footer-scrolled]: expected synchronous footer drawImage calls');
      }
    }

    await runStateSweep('dusk', async () => {
      await cdp.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }] }, sessionId);
      await evalVal('window.scrollTo({ top: 0, behavior: "instant" })');
      await setWorld('dusk');
    });

    await runStateSweep('morning', async () => {
      await evalVal('window.scrollTo({ top: 0, behavior: "instant" })');
      await setWorld('morning');
    });

    await runStateSweep('reduced-motion', async () => {
      await evalVal('window.scrollTo({ top: 0, behavior: "instant" })');
      await cdp.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] }, sessionId);
    });

    await runStateSweep('footer-scrolled', async () => {
      await cdp.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }] }, sessionId);
      await setWorld('dusk');
      await evalVal('document.querySelector("footer").scrollIntoView({ behavior: "instant", block: "end" })');
      await sleep(300);
    });

    const sortedDurations = [...allDurations].sort((a, b) => a - b);
    const p95Ms = percentile(sortedDurations, 95);
    const maxMs = sortedDurations.at(-1) ?? 0;

    assert.equal(totalUnpainted, 0, `Check C failed: total unpaintedResizes=${totalUnpainted}`);
    assert.ok(p95Ms <= 16, `Check C failed: ResizeObserver p95 ${p95Ms}ms > 16ms`);
    assert.ok(maxMs <= 16, `Check C failed: ResizeObserver max ${maxMs}ms > 16ms`);

    console.log(
      `PASS Check C (Headless Chromium instrumentation): unpaintedResizes=${totalUnpainted}, skyResizes=${totalSkyResizes}, footerResizes=${totalFooterResizes}, callbackMs p95=${p95Ms}ms max=${maxMs}ms (n=${allDurations.length})`
    );

    // -----------------------------------------------------------------------
    // Check D: CDP Page.startScreencast composited black-flash & lum-drop check
    // -----------------------------------------------------------------------
    await evalVal('window.scrollTo({ top: 0, behavior: "instant" })');
    await cdp.send('Browser.setWindowBounds', { windowId, bounds: { width: 1400, height: 900 } });
    await sleep(400);

    const screencastWidths = [1360, 1280, 1200, 1120, 1000, 880, 760, 680, 960, 1240, 1400];
    let totalBlackFlashFrames = 0;
    let totalLumDropFlashes = 0;
    let totalScreencastFrames = 0;

    async function runScreencast(worldName) {
      await setWorld(worldName);
      await sleep(350);
      const frames = [];
      const onFrame = async (params, sid) => {
        if (sid !== sessionId) return;
        frames.push({
          idx: frames.length,
          w: params.metadata.deviceWidth,
          buf: Buffer.from(params.data, 'base64')
        });
        try {
          await cdp.send('Page.screencastFrameAck', { sessionId: params.sessionId }, sessionId);
        } catch {}
      };
      cdp.on('Page.screencastFrame', onFrame);
      await cdp.send('Page.startScreencast', { format: 'png', everyNthFrame: 1 }, sessionId);
      await sleep(200);
      for (const w of screencastWidths) {
        await cdp.send('Browser.setWindowBounds', { windowId, bounds: { width: w, height: 900 } });
        await sleep(120);
      }
      await sleep(300);
      await cdp.send('Page.stopScreencast', {}, sessionId);
      cdp.off('Page.screencastFrame', onFrame);

      assert.ok(frames.length >= 6, `Check D [${worldName}]: expected >= 6 screencast frames, got ${frames.length}`);
      const metrics = frames.map(f => ({ idx: f.idx, ...analyzeSkyFrame(f.buf) }));
      let blackFlashes = 0;
      let lumDrops = 0;
      const offenders = [];

      for (let i = 0; i < metrics.length; i++) {
        const cur = metrics[i];
        if (cur.blackPct > 50) {
          blackFlashes++;
          offenders.push({ kind: 'black>50%', ...cur });
        }
        if (i > 0 && i < metrics.length - 1) {
          const prev = metrics[i - 1];
          const next = metrics[i + 1];
          if (prev.meanLum >= 15 && cur.meanLum < prev.meanLum * 0.6 && next.meanLum >= prev.meanLum * 0.75) {
            lumDrops++;
            offenders.push({ kind: 'lumDrop>40%Rebound', prevLum: prev.meanLum, curLum: cur.meanLum, nextLum: next.meanLum, ...cur });
          }
        }
      }

      if (screenshotsDir) {
        // Save a representative mid-resize frame (narrower than 1400, ideally ~1120 or ~1000)
        const mid = frames.find(f => f.w <= 1200 && f.w >= 880) || frames[Math.floor(frames.length / 2)];
        writeFileSync(path.join(screenshotsDir, `mid-resize-${worldName}.png`), mid.buf);
      }

      totalBlackFlashFrames += blackFlashes;
      totalLumDropFlashes += lumDrops;
      totalScreencastFrames += frames.length;

      assert.equal(
        blackFlashes + lumDrops,
        0,
        `Check D [${worldName}] failed: blackFlashes=${blackFlashes}, lumDropRebounds=${lumDrops}, offenders=${JSON.stringify(offenders.slice(0, 5))}`
      );
      return { frames: frames.length, blackFlashes, lumDrops };
    }

    const duskCast = await runScreencast('dusk');
    const morningCast = await runScreencast('morning');

    console.log(
      `PASS Check D (CDP screencast flash detector): frames=${totalScreencastFrames} (dusk=${duskCast.frames}, morning=${morningCast.frames}), blackFlashFrames=${totalBlackFlashFrames}, lumDropRebounds=${totalLumDropFlashes}`
    );

    return {
      checkC: { unpaintedResizes: totalUnpainted, skyResizes: totalSkyResizes, footerResizes: totalFooterResizes, p95Ms, maxMs, count: allDurations.length },
      checkD: { frames: totalScreencastFrames, blackFlashFrames: totalBlackFlashFrames, lumDropRebounds: totalLumDropFlashes }
    };
  } finally {
    cdp.close();
    proc.kill('SIGTERM');
    rmSync(profileDir, { recursive: true, force: true });
  }
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const checkA = runCheckA();
  const checkB = runCheckB();

  let server = null;
  let targetUrl = opts.url;
  if (!targetUrl) {
    const local = await startStaticServer();
    server = local.server;
    targetUrl = local.url;
  }

  try {
    const browser = await runBrowserChecks(targetUrl, opts.screenshots);
    console.log('\nSUMMARY:', JSON.stringify({ checkA, checkB, ...browser }));
  } finally {
    if (server) server.close();
  }
}

await main();
