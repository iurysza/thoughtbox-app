import lengths from '../.wrangler/video-lengths.json';
import versions from '../.wrangler/asset-versions.json';

const INSTALL_URL = 'https://raw.githubusercontent.com/iurysza/thoughtbox-app/main/install.sh';
const MAX_EVENT_BODY_BYTES = 256;
const ALLOWED_EVENT_KEYS = new Set(['e', 't', 'r', 'd']);
const ALLOWED_DEVICES = new Set(['desktop', 'tablet', 'mobile']);

const ALLOWED_EVENTS = {
  pageview: { targets: null },
  download_click: { targets: new Set(['toast', 'panel']) },
  install_copy: { targets: new Set(['panel']) },
  film_play: { targets: new Set(['launch', 'maker']) },
  github_click: { targets: new Set(['footer']) }
};

// Known referrer hosts mapped to canonical names. Any other syntactically valid
// external hostname buckets into 'other' so no free-form client string is stored.
const REFERRER_ALIASES = new Map([
  ['x.com', 'x.com'],
  ['mobile.x.com', 'x.com'],
  ['t.co', 'x.com'],
  ['twitter.com', 'x.com'],
  ['mobile.twitter.com', 'x.com'],
  ['news.ycombinator.com', 'news.ycombinator.com'],
  ['lobste.rs', 'lobste.rs'],
  ['reddit.com', 'reddit.com'],
  ['github.com', 'github.com'],
  ['gist.github.com', 'github.com'],
  ['bsky.app', 'bsky.app'],
  ['threads.net', 'threads.net'],
  ['threads.com', 'threads.net'],
  ['linkedin.com', 'linkedin.com'],
  ['lnkd.in', 'linkedin.com'],
  ['youtube.com', 'youtube.com'],
  ['m.youtube.com', 'youtube.com'],
  ['youtu.be', 'youtube.com'],
  ['duckduckgo.com', 'duckduckgo.com'],
  ['search.brave.com', 'search.brave.com'],
  ['kagi.com', 'kagi.com'],
  ['bing.com', 'bing.com'],
  ['perplexity.ai', 'perplexity.ai'],
  ['chatgpt.com', 'chatgpt.com'],
  ['chat.openai.com', 'chatgpt.com'],
  ['claude.ai', 'claude.ai'],
  ['substack.com', 'substack.com'],
  ['medium.com', 'medium.com'],
  ['dev.to', 'dev.to'],
  ['producthunt.com', 'producthunt.com'],
  ['indiehackers.com', 'indiehackers.com'],
  ['mastodon.social', 'mastodon.social'],
  ['hachyderm.io', 'hachyderm.io'],
  ['fosstodon.org', 'fosstodon.org'],
  ['infosec.exchange', 'infosec.exchange'],
  ['techhub.social', 'techhub.social'],
  ['mas.to', 'mas.to'],
  ['mstdn.social', 'mstdn.social'],
  ['daringfireball.net', 'daringfireball.net'],
  ['macstories.net', 'macstories.net'],
  ['9to5mac.com', '9to5mac.com'],
  ['macrumors.com', 'macrumors.com'],
  ['sixcolors.com', 'sixcolors.com'],
  ['tidbits.com', 'tidbits.com'],
  ['iurysouza.dev', 'iurysouza.dev'],
  ['discord.com', 'discord.com'],
  ['slack.com', 'slack.com'],
  ['t.me', 't.me'],
  ['whatsapp.com', 'whatsapp.com']
]);

const HOSTNAME_RE = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?)+$/;
const GOOGLE_HOST_RE = /^(?:[a-z0-9-]+\.)?google\.[a-z]{2,3}(?:\.[a-z]{2})?$/;

function noStore(status, extraHeaders = {}) {
  return new Response(null, {
    status,
    headers: { 'Cache-Control': 'no-store', ...extraHeaders }
  });
}

function writeEvent(env, { event, detail = '', ref = '', device = '' }) {
  const dataset = env?.ANALYTICS;
  if (!dataset || typeof dataset.writeDataPoint !== 'function') return;
  const dataPoint = {
    indexes: [event],
    blobs: [event, detail, ref, device],
    doubles: [1]
  };
  try {
    dataset.writeDataPoint(dataPoint);
    if (env?.ANALYTICS_LOG === '1') {
      console.log('[analytics]', JSON.stringify(dataPoint));
    }
  } catch {
    // Analytics must never break page delivery or installer redirects.
  }
}

function classifyInstallClient(ua) {
  if (!ua) return 'other';
  if (/\b(curl|wget|libcurl|httpie|fetch)\b/i.test(ua)) return 'curl';
  if (/\b(bot|crawl|spider|slurp|facebookexternalhit|twitterbot|slackbot|discordbot|whatsapp|preview)\b/i.test(ua)) {
    return 'other';
  }
  if (/\b(mozilla\/5\.0|applewebkit|gecko|chrome|safari|firefox|edg)\b/i.test(ua)) {
    return 'browser';
  }
  return 'other';
}

function normalizeReferrerHost(raw, selfHost) {
  if (raw === undefined || raw === '') return 'direct';
  if (typeof raw !== 'string' || raw.length > 128) return null;
  const host = raw.trim().toLowerCase().replace(/^www\./, '');
  if (!host) return 'direct';
  if (host === selfHost.toLowerCase().replace(/^www\./, '')) return 'direct';
  if (!HOSTNAME_RE.test(host)) return null;

  const exact = REFERRER_ALIASES.get(host);
  if (exact) return exact;
  if (GOOGLE_HOST_RE.test(host)) return 'google.com';
  if (host.endsWith('.reddit.com')) return 'reddit.com';
  if (host.endsWith('.substack.com')) return 'substack.com';
  if (host.endsWith('.threads.net')) return 'threads.net';
  if (host.endsWith('.linkedin.com')) return 'linkedin.com';
  if (host.endsWith('.iurysouza.dev')) return 'iurysouza.dev';
  return 'other';
}

function parseEventPayload(rawText, selfHost) {
  let payload;
  try {
    payload = JSON.parse(rawText);
  } catch {
    return null;
  }
  if (!payload || typeof payload !== 'object' || Array.isArray(payload)) return null;
  for (const key of Object.keys(payload)) {
    if (!ALLOWED_EVENT_KEYS.has(key)) return null;
  }

  const event = payload.e;
  if (typeof event !== 'string' || !Object.hasOwn(ALLOWED_EVENTS, event)) return null;
  const spec = ALLOWED_EVENTS[event];

  if (event === 'pageview') {
    if (payload.t !== undefined) return null;
    if (typeof payload.d !== 'string' || !ALLOWED_DEVICES.has(payload.d)) return null;
    const ref = normalizeReferrerHost(payload.r, selfHost);
    if (ref === null) return null;
    return { event: 'pageview', detail: '', ref, device: payload.d };
  }

  if (payload.r !== undefined || payload.d !== undefined) return null;
  if (typeof payload.t !== 'string' || !spec.targets.has(payload.t)) return null;
  return { event, detail: payload.t, ref: '', device: '' };
}

async function readBoundedText(request, maxBytes) {
  const lengthHeader = request.headers.get('Content-Length');
  if (lengthHeader !== null) {
    const declared = Number(lengthHeader);
    if (!Number.isFinite(declared) || declared < 0 || declared > maxBytes) {
      return { tooLarge: true, text: '' };
    }
  }
  if (!request.body) return { tooLarge: false, text: '' };

  const reader = request.body.getReader();
  const chunks = [];
  let total = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      total += value.byteLength;
      if (total > maxBytes) {
        await reader.cancel();
        return { tooLarge: true, text: '' };
      }
      chunks.push(value);
    }
  } finally {
    reader.releaseLock();
  }

  const combined = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    combined.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return { tooLarge: false, text: new TextDecoder().decode(combined) };
}

async function handleEvent(request, env, url) {
  if (request.method !== 'POST') return noStore(405, { 'Allow': 'POST' });

  const origin = request.headers.get('Origin');
  const fetchSite = request.headers.get('Sec-Fetch-Site');
  if (origin !== url.origin || (fetchSite && fetchSite !== 'same-origin')) {
    return noStore(403);
  }

  let body;
  try {
    body = await readBoundedText(request, MAX_EVENT_BODY_BYTES);
  } catch {
    return noStore(400);
  }
  if (body.tooLarge) return noStore(413);

  const parsed = parseEventPayload(body.text, url.hostname);
  if (!parsed) return noStore(400);

  writeEvent(env, parsed);
  return noStore(204);
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const { pathname } = url;

    if (pathname === '/e') {
      return handleEvent(request, env, url);
    }

    if ((pathname === '/install' || pathname === '/install.sh') &&
        (request.method === 'GET' || request.method === 'HEAD')) {
      if (request.method === 'GET') {
        writeEvent(env, {
          event: 'install_fetch',
          detail: classifyInstallClient(request.headers.get('User-Agent'))
        });
      }
      return new Response(null, {
        status: 302,
        headers: {
          'Location': INSTALL_URL,
          'Cache-Control': 'no-store'
        }
      });
    }

    // Static Assets can ignore Range, which makes the film unseekable in Chrome.
    const response = await env.ASSETS.fetch(request);
    if (response.status !== 200) return response;

    const headers = new Headers(response.headers);
    if (/\.(js|css)$/.test(pathname)) {
      // Only the exact stamp the page references may live forever; anything
      // else (bare or outdated ?v=) revalidates, so no release mix can stick.
      const current = versions[pathname] && url.searchParams.get('v') === versions[pathname];
      headers.set('Cache-Control', current ? 'public, max-age=31536000, immutable' : 'public, max-age=0, must-revalidate');
      return new Response(response.body, { status: response.status, headers });
    }
    if (pathname.startsWith('/assets/video/') && !headers.has('Cache-Control')) {
      headers.set('Cache-Control', 'public, max-age=2592000, stale-while-revalidate=86400');
    }
    if (!headers.get('Content-Type')?.startsWith('video/mp4')) {
      return new Response(response.body, { status: response.status, headers });
    }

    const size = Number(headers.get('Content-Length')) || lengths[pathname];
    if (!size) return new Response(response.body, { status: response.status, headers });
    headers.set('Accept-Ranges', 'bytes');

    // Media elements use a single range. Ignore malformed or multipart ranges.
    const match = /^bytes=(\d*)-(\d*)$/i.exec(request.headers.get('Range'));
    const validator = request.headers.get('If-Range');
    if (request.method !== 'GET' || !match || (!match[1] && !match[2]) ||
        (validator && validator !== headers.get('ETag'))) {
      return new Response(response.body, { headers });
    }

    const [, first, last] = match;
    const start = first ? Number(first) : Math.max(0, size - Number(last));
    const end = first && last ? Math.min(Number(last), size - 1) : size - 1;
    if (start > end) {
      response.body.cancel();
      return new Response(null, { status: 416, headers: { 'Content-Range': `bytes */${size}` } });
    }

    headers.set('Content-Range', `bytes ${start}-${end}/${size}`);
    headers.set('Content-Length', String(end - start + 1));
    const body = start === 0 && end === size - 1
      ? response.body
      : sliceStream(response.body, start, end + 1);
    return new Response(body, { status: 206, headers });
  }
};

// Send a known-length response without buffering one whole film per scrub.
function sliceStream(body, start, limit) {
  const { readable, writable } = new FixedLengthStream(limit - start);
  const writer = writable.getWriter();
  async function copy() {
    let offset = 0;
    for await (const chunk of body) {
      const next = offset + chunk.byteLength;
      if (next > start) {
        await writer.write(chunk.subarray(Math.max(0, start - offset), limit - offset));
      }
      if (next >= limit) break;
      offset = next;
    }
    await writer.close();
  }
  copy().catch(error => writer.abort(error));
  return readable;
}
