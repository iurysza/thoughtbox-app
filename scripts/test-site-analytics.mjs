// End-to-end verification for Thoughtbox site analytics against real wrangler dev.
// Proves with curl and headless Chromium that:
//   - every allowed event produces exactly one Analytics Engine write with exact fields
//   - bad, oversized, non-POST, and cross-origin requests are rejected with zero writes
//   - /install and /install.sh return 302 both with and without the ANALYTICS binding
//   - Do Not Track and Global Privacy Control suppress all client events
//   - scripts/site-stats.mjs queries the SQL API cleanly and never prints credentials
//
// Usage:
//   node scripts/test-site-analytics.mjs
import assert from 'node:assert/strict';
import { execFile, execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const INSTALL_URL = 'https://raw.githubusercontent.com/iurysza/thoughtbox-app/main/install.sh';

async function getFreePort() {
  const srv = net.createServer();
  await new Promise(resolve => srv.listen(0, '127.0.0.1', resolve));
  const { port } = srv.address();
  await new Promise(resolve => srv.close(resolve));
  return port;
}

async function startWrangler({ configPath, logAnalytics = false }) {
  const port = await getFreePort();
  const origin = `http://127.0.0.1:${port}`;
  const args = [
    'wrangler',
    'dev',
    '--config',
    configPath,
    '--local',
    '--ip',
    '127.0.0.1',
    '--port',
    String(port),
    '--inspector-port',
    '0'
  ];
  if (logAnalytics) args.push('--var', 'ANALYTICS_LOG:1');

  const proc = spawn('bunx', args, {
    cwd: ROOT,
    env: { ...process.env, WRANGLER_HIDE_BANNER: 'true' },
    stdio: ['ignore', 'pipe', 'pipe']
  });

  const events = [];
  let output = '';
  let buf = '';
  const consume = chunk => {
    const text = chunk.toString();
    output += text;
    buf += text;
    const lines = buf.split(/\r?\n/);
    buf = lines.pop() ?? '';
    for (const line of lines) {
      const idx = line.indexOf('[analytics] ');
      if (idx >= 0) {
        events.push(JSON.parse(line.slice(idx + '[analytics] '.length)));
      }
    }
  };
  proc.stdout.on('data', consume);
  proc.stderr.on('data', consume);

  const deadline = Date.now() + 30_000;
  let ready = false;
  while (Date.now() < deadline) {
    if (proc.exitCode !== null) {
      throw new Error(`wrangler dev exited early (${proc.exitCode}):\n${output}`);
    }
    try {
      const res = await fetch(`${origin}/install`, { method: 'HEAD', redirect: 'manual' });
      if (res.status === 302) {
        ready = true;
        break;
      }
    } catch {
      // Still booting.
    }
    await sleep(150);
  }
  if (!ready) {
    proc.kill('SIGTERM');
    throw new Error(`Timed out waiting for wrangler dev on ${origin}:\n${output}`);
  }

  return {
    origin,
    events,
    clearEvents() { events.length = 0; },
    async waitForEvents(count, timeoutMs = 4000) {
      const end = Date.now() + timeoutMs;
      while (Date.now() < end) {
        if (events.length >= count) return events.slice();
        await sleep(50);
      }
      return events.slice();
    },
    async stop() {
      proc.kill('SIGTERM');
      await Promise.race([
        new Promise(resolve => proc.once('exit', resolve)),
        sleep(3000).then(() => proc.kill('SIGKILL'))
      ]);
    }
  };
}

function curlRequest(url, extraArgs = []) {
  const raw = execFileSync(
    'curl',
    ['-sS', '-i', ...extraArgs, url],
    { encoding: 'utf8' }
  );
  const splitIdx = raw.indexOf('\r\n\r\n');
  const head = splitIdx >= 0 ? raw.slice(0, splitIdx) : raw;
  const lines = head.split('\r\n');
  const statusMatch = lines[0]?.match(/^HTTP\/\S+\s+(\d+)/);
  assert.ok(statusMatch, `Unexpected curl response:\n${raw}`);
  const headers = {};
  for (const line of lines.slice(1)) {
    const colon = line.indexOf(':');
    if (colon > 0) {
      headers[line.slice(0, colon).trim().toLowerCase()] = line.slice(colon + 1).trim();
    }
  }
  return { status: Number(statusMatch[1]), headers };
}

function findChromeBinary() {
  const candidates = [];
  if (process.env.CHROME_BIN) candidates.push(process.env.CHROME_BIN);
  const pwRoots = [
    path.join(os.homedir(), 'Library', 'Caches', 'ms-playwright'),
    path.join(os.homedir(), '.cache', 'ms-playwright')
  ];
  for (const root of pwRoots) {
    if (!existsSync(root)) continue;
    for (const dir of readdirSync(root).filter(d => d.startsWith('chromium-')).sort().reverse()) {
      candidates.push(
        path.join(root, dir, 'chrome-mac-arm64', 'Google Chrome for Testing.app', 'Contents', 'MacOS', 'Google Chrome for Testing'),
        path.join(root, dir, 'chrome-mac', 'Google Chrome for Testing.app', 'Contents', 'MacOS', 'Google Chrome for Testing'),
        path.join(root, dir, 'chrome-mac-arm64', 'Chromium.app', 'Contents', 'MacOS', 'Chromium'),
        path.join(root, dir, 'chrome-linux', 'chrome')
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
      '--autoplay-policy=no-user-gesture-required',
      'about:blank'
    ];
    const proc = spawn(chromeBin, args, { stdio: ['ignore', 'pipe', 'pipe'] });
    let stderr = '';
    const onData = chunk => {
      stderr += chunk.toString();
      const match = stderr.match(/DevTools listening on (ws:\/\/[^\s]+)/);
      if (match) {
        proc.stderr.off('data', onData);
        resolve({ proc, wsUrl: match[1] });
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
    this.ready = new Promise((resolve, reject) => {
      this.ws.addEventListener('open', resolve, { once: true });
      this.ws.addEventListener('error', reject, { once: true });
    });
    this.ws.addEventListener('message', ev => {
      const msg = JSON.parse(ev.data);
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) reject(new Error(`${msg.error.code}: ${msg.error.message}`));
        else resolve(msg.result);
      }
    });
  }
  send(method, params = {}, sessionId) {
    const id = ++this.id;
    const payload = sessionId ? { id, method, params, sessionId } : { id, method, params };
    this.ws.send(JSON.stringify(payload));
    return new Promise((resolve, reject) => this.pending.set(id, { resolve, reject }));
  }
  close() { this.ws.close(); }
}

async function runCurlChecks(worker) {
  const { origin } = worker;

  // 1. Valid POST /e cases
  const validCases = [
    {
      name: 'pageview direct desktop',
      body: { e: 'pageview', d: 'desktop', r: '' },
      expected: { indexes: ['pageview'], blobs: ['pageview', '', 'direct', 'desktop'], doubles: [1] }
    },
    {
      name: 'pageview t.co -> x.com',
      body: { e: 'pageview', d: 'mobile', r: 't.co' },
      expected: { indexes: ['pageview'], blobs: ['pageview', '', 'x.com', 'mobile'], doubles: [1] }
    },
    {
      name: 'pageview regional google -> google.com',
      body: { e: 'pageview', d: 'tablet', r: 'www.google.de' },
      expected: { indexes: ['pageview'], blobs: ['pageview', '', 'google.com', 'tablet'], doubles: [1] }
    },
    {
      name: 'pageview unknown external host -> other (no free-form stored)',
      body: { e: 'pageview', d: 'desktop', r: 'some-random-blog.example.org' },
      expected: { indexes: ['pageview'], blobs: ['pageview', '', 'other', 'desktop'], doubles: [1] }
    },
    {
      name: 'download_click panel',
      body: { e: 'download_click', t: 'panel' },
      expected: { indexes: ['download_click'], blobs: ['download_click', 'panel', '', ''], doubles: [1] }
    },
    {
      name: 'download_click toast',
      body: { e: 'download_click', t: 'toast' },
      expected: { indexes: ['download_click'], blobs: ['download_click', 'toast', '', ''], doubles: [1] }
    },
    {
      name: 'install_copy panel',
      body: { e: 'install_copy', t: 'panel' },
      expected: { indexes: ['install_copy'], blobs: ['install_copy', 'panel', '', ''], doubles: [1] }
    },
    {
      name: 'film_play launch',
      body: { e: 'film_play', t: 'launch' },
      expected: { indexes: ['film_play'], blobs: ['film_play', 'launch', '', ''], doubles: [1] }
    },
    {
      name: 'film_play maker',
      body: { e: 'film_play', t: 'maker' },
      expected: { indexes: ['film_play'], blobs: ['film_play', 'maker', '', ''], doubles: [1] }
    },
    {
      name: 'github_click footer',
      body: { e: 'github_click', t: 'footer' },
      expected: { indexes: ['github_click'], blobs: ['github_click', 'footer', '', ''], doubles: [1] }
    }
  ];

  for (const c of validCases) {
    worker.clearEvents();
    const res = curlRequest(`${origin}/e`, [
      '-X', 'POST',
      '-H', `Origin: ${origin}`,
      '-H', 'Content-Type: text/plain;charset=UTF-8',
      '--data', JSON.stringify(c.body)
    ]);
    assert.equal(res.status, 204, `${c.name}: expected 204, got ${res.status}`);
    assert.equal(res.headers['cache-control'], 'no-store', `${c.name}: expected Cache-Control: no-store`);
    const writes = await worker.waitForEvents(1);
    assert.equal(writes.length, 1, `${c.name}: expected 1 write, got ${writes.length}`);
    assert.deepEqual(writes[0], c.expected, `${c.name}: payload mismatch`);
  }

  // 2. Rejected requests must write nothing
  worker.clearEvents();
  const rejectCases = [
    { name: 'GET /e', args: ['-X', 'GET'], status: 405 },
    { name: 'missing Origin', args: ['-X', 'POST', '--data', '{"e":"install_copy","t":"panel"}'], status: 403 },
    {
      name: 'cross-origin Origin',
      args: ['-X', 'POST', '-H', 'Origin: https://evil.example', '--data', '{"e":"install_copy","t":"panel"}'],
      status: 403
    },
    {
      name: 'cross-site Sec-Fetch-Site',
      args: ['-X', 'POST', '-H', `Origin: ${origin}`, '-H', 'Sec-Fetch-Site: cross-site', '--data', '{"e":"install_copy","t":"panel"}'],
      status: 403
    },
    {
      name: 'oversized body (>256B)',
      args: ['-X', 'POST', '-H', `Origin: ${origin}`, '--data', JSON.stringify({ e: 'pageview', d: 'desktop', r: 'a'.repeat(300) })],
      status: 413
    },
    {
      name: 'malformed JSON',
      args: ['-X', 'POST', '-H', `Origin: ${origin}`, '--data', '{not json'],
      status: 400
    },
    {
      name: 'unknown event',
      args: ['-X', 'POST', '-H', `Origin: ${origin}`, '--data', '{"e":"custom_event","t":"panel"}'],
      status: 400
    },
    {
      name: 'client spoofing server-only install_fetch',
      args: ['-X', 'POST', '-H', `Origin: ${origin}`, '--data', '{"e":"install_fetch","t":"curl"}'],
      status: 400
    },
    {
      name: 'disallowed target value',
      args: ['-X', 'POST', '-H', `Origin: ${origin}`, '--data', '{"e":"download_click","t":"arbitrary"}'],
      status: 400
    },
    {
      name: 'disallowed device value',
      args: ['-X', 'POST', '-H', `Origin: ${origin}`, '--data', '{"e":"pageview","d":"watch"}'],
      status: 400
    },
    {
      name: 'unexpected extra key',
      args: ['-X', 'POST', '-H', `Origin: ${origin}`, '--data', '{"e":"install_copy","t":"panel","extra":"freeform"}'],
      status: 400
    },
    {
      name: 'invalid referrer URL/path',
      args: ['-X', 'POST', '-H', `Origin: ${origin}`, '--data', '{"e":"pageview","d":"desktop","r":"https://x.com/secret?token=1"}'],
      status: 400
    }
  ];

  for (const c of rejectCases) {
    const res = curlRequest(`${origin}/e`, c.args);
    assert.equal(res.status, c.status, `${c.name}: expected ${c.status}, got ${res.status}`);
  }
  await sleep(250);
  assert.equal(worker.events.length, 0, `Expected 0 writes for rejected requests, got ${worker.events.length}`);

  // 3. /install and /install.sh
  const installCases = [
    { path: '/install', ua: 'curl/8.7.1', detail: 'curl' },
    {
      path: '/install.sh',
      ua: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15',
      detail: 'browser'
    },
    { path: '/install', ua: '', detail: 'other' }
  ];
  for (const c of installCases) {
    worker.clearEvents();
    const res = curlRequest(`${origin}${c.path}`, ['-A', c.ua]);
    assert.equal(res.status, 302, `${c.path} (${c.detail}): expected 302, got ${res.status}`);
    assert.equal(res.headers.location, INSTALL_URL, `${c.path}: wrong Location header`);
    assert.equal(res.headers['cache-control'], 'no-store', `${c.path}: missing Cache-Control: no-store`);
    const writes = await worker.waitForEvents(1);
    assert.equal(writes.length, 1, `${c.path} (${c.detail}): expected 1 write`);
    assert.deepEqual(writes[0], {
      indexes: ['install_fetch'],
      blobs: ['install_fetch', c.detail, '', ''],
      doubles: [1]
    });
  }

  worker.clearEvents();
  const headRes = curlRequest(`${origin}/install`, ['-I', '-A', 'curl/8.7.1']);
  assert.equal(headRes.status, 302, 'HEAD /install: expected 302');
  assert.equal(headRes.headers.location, INSTALL_URL);
  await sleep(200);
  assert.equal(worker.events.length, 0, 'HEAD /install should not write an install_fetch event');

  console.log('PASS Check 1 (curl against wrangler dev): all valid events, rejections, and /install redirects verified');
}

async function runBrowserChecks(worker) {
  const { origin } = worker;
  const chromeBin = findChromeBinary();
  const profileDir = mkdtempSync(path.join(os.tmpdir(), 'thoughtbox-site-analytics-'));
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

    const evalVal = async expression => {
      const res = await cdp.send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true }, sessionId);
      if (res.exceptionDetails) {
        throw new Error(`Page eval error: ${res.exceptionDetails.text}`);
      }
      return res.result.value;
    };

    // 1. Desktop pageview (direct)
    worker.clearEvents();
    await cdp.send('Page.navigate', { url: `${origin}/` }, sessionId);
    let writes = await worker.waitForEvents(1);
    await sleep(300);
    assert.equal(worker.events.length, 1, `Expected 1 pageview on load, got ${worker.events.length}`);
    assert.deepEqual(writes[0], {
      indexes: ['pageview'],
      blobs: ['pageview', '', 'direct', 'desktop'],
      doubles: [1]
    });

    // Prevent outbound link navigation so the test stays on the page while click handlers run.
    await evalVal(`(() => {
      document.addEventListener('click', e => {
        if (e.target.closest('a[data-download-link], a[data-repo-link]')) e.preventDefault();
      });
      return true;
    })()`);

    // 2. install_copy (open panel + click Copy)
    worker.clearEvents();
    await evalVal(`(() => {
      document.querySelector('#nav-download').click();
      document.querySelector('#dl-copy-install').click();
      return true;
    })()`);
    writes = await worker.waitForEvents(1);
    await sleep(250);
    assert.equal(worker.events.length, 1, `install_copy: expected 1 write, got ${worker.events.length}`);
    assert.deepEqual(writes[0], {
      indexes: ['install_copy'],
      blobs: ['install_copy', 'panel', '', ''],
      doubles: [1]
    });

    // 3. download_click (panel)
    worker.clearEvents();
    await evalVal('document.querySelector("#dl-dmg-link").click(); true;');
    writes = await worker.waitForEvents(1);
    await sleep(250);
    assert.equal(worker.events.length, 1, `download_click panel: expected 1 write, got ${worker.events.length}`);
    assert.deepEqual(writes[0], {
      indexes: ['download_click'],
      blobs: ['download_click', 'panel', '', ''],
      doubles: [1]
    });

    // 4. download_click (toast)
    worker.clearEvents();
    await evalVal(`(() => {
      document.querySelector('#tb-share').click();
      document.querySelector('#tb-toast-link').click();
      return true;
    })()`);
    writes = await worker.waitForEvents(1);
    await sleep(250);
    assert.equal(worker.events.length, 1, `download_click toast: expected 1 write, got ${worker.events.length}`);
    assert.deepEqual(writes[0], {
      indexes: ['download_click'],
      blobs: ['download_click', 'toast', '', ''],
      doubles: [1]
    });

    // 5. github_click (footer)
    worker.clearEvents();
    await evalVal('document.querySelector("a[data-repo-link]").click(); true;');
    writes = await worker.waitForEvents(1);
    await sleep(250);
    assert.equal(worker.events.length, 1, `github_click: expected 1 write, got ${worker.events.length}`);
    assert.deepEqual(writes[0], {
      indexes: ['github_click'],
      blobs: ['github_click', 'footer', '', ''],
      doubles: [1]
    });

    // 6. film_play (launch, deduplicated on pause/resume, then maker)
    worker.clearEvents();
    await evalVal('document.querySelector(".play-glass").click(); true;');
    writes = await worker.waitForEvents(1, 6000);
    await sleep(300);
    assert.equal(worker.events.length, 1, `film_play launch: expected 1 write, got ${worker.events.length}`);
    assert.deepEqual(writes[0], {
      indexes: ['film_play'],
      blobs: ['film_play', 'launch', '', ''],
      doubles: [1]
    });

    // Pause and resume Launch Film -> must NOT emit a duplicate event.
    worker.clearEvents();
    await evalVal(`(async () => {
      const v = document.querySelector('#launch-video');
      v.pause();
      await v.play();
      v.pause();
      return true;
    })()`);
    await sleep(300);
    assert.equal(worker.events.length, 0, 'film_play launch should only fire once per page load');

    // Switch to Maker Demo and play -> 1 maker event.
    worker.clearEvents();
    await evalVal(`(() => {
      document.querySelector('#video-switch button:nth-child(2)').click();
      document.querySelector('.play-glass').click();
      return true;
    })()`);
    writes = await worker.waitForEvents(1, 6000);
    await sleep(300);
    assert.equal(worker.events.length, 1, `film_play maker: expected 1 write, got ${worker.events.length}`);
    assert.deepEqual(writes[0], {
      indexes: ['film_play'],
      blobs: ['film_play', 'maker', '', ''],
      doubles: [1]
    });

    // 7. External referrer (t.co -> x.com); unsafeUrl avoids HTTPS->HTTP downgrade strip on localhost
    worker.clearEvents();
    await cdp.send('Page.navigate', {
      url: `${origin}/`,
      referrer: 'https://t.co/abc123',
      referrerPolicy: 'unsafeUrl'
    }, sessionId);
    writes = await worker.waitForEvents(1);
    await sleep(250);
    assert.equal(worker.events.length, 1, 'Expected 1 pageview for referrer navigation');
    assert.deepEqual(writes[0], {
      indexes: ['pageview'],
      blobs: ['pageview', '', 'x.com', 'desktop'],
      doubles: [1]
    });

    // 8. Mobile viewport -> mobile device class
    await cdp.send('Browser.setWindowBounds', { windowId, bounds: { width: 390, height: 844 } });
    await sleep(200);
    worker.clearEvents();
    await cdp.send('Page.navigate', { url: `${origin}/` }, sessionId);
    writes = await worker.waitForEvents(1);
    await sleep(250);
    assert.equal(worker.events.length, 1, 'Expected 1 pageview on mobile load');
    assert.deepEqual(writes[0], {
      indexes: ['pageview'],
      blobs: ['pageview', '', 'direct', 'mobile'],
      doubles: [1]
    });
    await cdp.send('Browser.setWindowBounds', { windowId, bounds: { width: 1440, height: 900 } });

    // 9. Do Not Track suppresses all client events
    const dntScript = await cdp.send(
      'Page.addScriptToEvaluateOnNewDocument',
      { source: "Object.defineProperty(navigator, 'doNotTrack', { get: () => '1', configurable: true });" },
      sessionId
    );
    worker.clearEvents();
    await cdp.send('Page.navigate', { url: `${origin}/` }, sessionId);
    await sleep(400);
    await evalVal(`(() => {
      document.querySelector('#nav-download').click();
      document.querySelector('#dl-copy-install').click();
      return true;
    })()`);
    await sleep(300);
    assert.equal(worker.events.length, 0, `DNT=1 must send 0 events, got ${worker.events.length}`);
    await cdp.send('Page.removeScriptToEvaluateOnNewDocument', { identifier: dntScript.identifier }, sessionId);

    // 10. Global Privacy Control suppresses all client events
    const gpcScript = await cdp.send(
      'Page.addScriptToEvaluateOnNewDocument',
      { source: 'Object.defineProperty(navigator, "globalPrivacyControl", { get: () => true, configurable: true });' },
      sessionId
    );
    worker.clearEvents();
    await cdp.send('Page.navigate', { url: `${origin}/` }, sessionId);
    await sleep(400);
    await evalVal(`(() => {
      document.querySelector('#nav-download').click();
      document.querySelector('#dl-copy-install').click();
      return true;
    })()`);
    await sleep(300);
    assert.equal(worker.events.length, 0, `GPC=true must send 0 events, got ${worker.events.length}`);
    await cdp.send('Page.removeScriptToEvaluateOnNewDocument', { identifier: gpcScript.identifier }, sessionId);

    console.log('PASS Check 2 (headless Chromium against wrangler dev): all browser events, referrers, mobile class, DNT, and GPC verified');
  } finally {
    cdp.close();
    proc.kill('SIGTERM');
    rmSync(profileDir, { recursive: true, force: true });
  }
}

async function runNoBindingCheck() {
  const tmpDir = mkdtempSync(path.join(os.tmpdir(), 'thoughtbox-no-binding-'));
  const tmpConfig = path.join(tmpDir, 'wrangler.jsonc');
  writeFileSync(tmpConfig, JSON.stringify({
    name: 'thoughtbox-no-analytics',
    main: path.join(ROOT, 'scripts', 'site-worker.js'),
    compatibility_date: '2026-01-01',
    assets: {
      directory: path.join(ROOT, 'site'),
      binding: 'ASSETS',
      run_worker_first: ['/e', '/assets/video/*', '/install', '/install.sh', '/*.js', '/*.css']
    }
  }, null, 2));

  const worker = await startWrangler({ configPath: tmpConfig, logAnalytics: false });
  try {
    const installRes = curlRequest(`${worker.origin}/install`, ['-A', 'curl/8.7.1']);
    assert.equal(installRes.status, 302, 'No-binding /install must still return 302');
    assert.equal(installRes.headers.location, INSTALL_URL);

    const pageRes = curlRequest(`${worker.origin}/`);
    assert.equal(pageRes.status, 200, 'No-binding / must still return 200');

    const evRes = curlRequest(`${worker.origin}/e`, [
      '-X', 'POST',
      '-H', `Origin: ${worker.origin}`,
      '--data', '{"e":"pageview","d":"desktop","r":""}'
    ]);
    assert.equal(evRes.status, 204, 'No-binding POST /e must still return 204');

    console.log('PASS Check 3 (wrangler dev without ANALYTICS binding): /, /install 302, and POST /e 204 all succeed');
  } finally {
    await worker.stop();
    rmSync(tmpDir, { recursive: true, force: true });
  }
}

async function runStatsScriptCheck() {
  const testAccount = 'acct-test-999999';
  const testToken = 'token-test-secret-value';
  const queriesSeen = [];

  const server = http.createServer(async (req, res) => {
    assert.equal(req.method, 'POST');
    assert.equal(req.url, `/accounts/${testAccount}/analytics_engine/sql`);
    assert.equal(req.headers.authorization, `Bearer ${testToken}`);
    assert.equal(req.headers['content-type'], 'text/plain');

    let body = '';
    for await (const chunk of req) body += chunk.toString();
    queriesSeen.push(body);

    let data = [];
    if (body.includes('blob1 AS event') && body.includes("'24' HOUR")) {
      data = [
        { event: 'pageview', detail: '', total: '42' },
        { event: 'download_click', detail: 'panel', total: '7' },
        { event: 'install_fetch', detail: 'curl', total: '5' }
      ];
    } else if (body.includes('blob1 AS event') && body.includes("'7' DAY")) {
      data = [
        { event: 'pageview', detail: '', total: '300' },
        { event: 'download_click', detail: 'panel', total: '50' },
        { event: 'install_fetch', detail: 'curl', total: '35' }
      ];
    } else if (body.includes('blob3 AS ref') && body.includes("'24' HOUR")) {
      data = [{ ref: 'x.com', total: '30' }, { ref: 'direct', total: '12' }];
    } else if (body.includes('blob3 AS ref') && body.includes("'7' DAY")) {
      data = [{ ref: 'x.com', total: '210' }, { ref: 'direct', total: '90' }];
    } else if (body.includes('blob4 AS device')) {
      data = [{ device: 'desktop', total: '250' }, { device: 'mobile', total: '50' }];
    }

    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ data, rows: data.length }));
  });

  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();

  try {
    const stdout = await new Promise((resolve, reject) => {
      execFile(
        'node',
        [path.join(ROOT, 'scripts', 'site-stats.mjs')],
        {
          cwd: ROOT,
          encoding: 'utf8',
          env: {
            ...process.env,
            CLOUDFLARE_ACCOUNT_ID: testAccount,
            CLOUDFLARE_API_TOKEN: testToken,
            CLOUDFLARE_API_BASE: `http://127.0.0.1:${port}`
          }
        },
        (err, out, errOut) => {
          if (err) reject(new Error(`${err.message}\n${errOut}`));
          else resolve(out);
        }
      );
    });
    assert.equal(queriesSeen.length, 5, `Expected 5 SQL queries, got ${queriesSeen.length}`);
    assert.ok(stdout.includes('pageview'), 'Expected pageview row in stats output');
    assert.ok(stdout.includes('x.com'), 'Expected x.com referrer in stats output');
    assert.ok(stdout.includes('desktop: 250'), 'Expected device counts in stats output');
    assert.ok(stdout.includes('GitHub release downloads'), 'Expected GitHub release downloads section');
    assert.ok(!stdout.includes(testAccount), 'Stats output must never print CLOUDFLARE_ACCOUNT_ID');
    assert.ok(!stdout.includes(testToken), 'Stats output must never print CLOUDFLARE_API_TOKEN');
    console.log('PASS Check 4 (scripts/site-stats.mjs against mock SQL API): queries, formatting, and secret hygiene verified');
  } finally {
    server.close();
  }
}

async function main() {
  const worker = await startWrangler({
    configPath: path.join(ROOT, 'wrangler.jsonc'),
    logAnalytics: true
  });
  try {
    await runCurlChecks(worker);
    await runBrowserChecks(worker);
  } finally {
    await worker.stop();
  }
  await runNoBindingCheck();
  await runStatsScriptCheck();
  console.log('\nALL SITE ANALYTICS CHECKS PASSED');
}

await main();
