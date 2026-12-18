import lengths from '../.wrangler/video-lengths.json';
import versions from '../.wrangler/asset-versions.json';

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const { pathname } = url;
    if ((pathname === '/install' || pathname === '/install.sh') &&
        (request.method === 'GET' || request.method === 'HEAD')) {
      return new Response(null, {
        status: 302,
        headers: {
          'Location': 'https://raw.githubusercontent.com/iurysza/thoughtbox-app/main/install.sh',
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
