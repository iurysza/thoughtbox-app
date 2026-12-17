// Run bunx wrangler dev, then: node scripts/test-site-video.mjs http://127.0.0.1:8787
// Test the real server rather than a fixture that implements Range for us.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const origin = process.argv[2] || 'http://127.0.0.1:8787';
for (const name of ['launch-film', 'maker-demo']) {
  const path = `/assets/video/${name}.mp4`;
  const expected = readFileSync(new URL('../site' + path, import.meta.url));
  const size = expected.length;
  for (const [range, start, end] of [
    ['0-1', 0, 1],
    ['1048575-1048591', 1048575, 1048591],
    ['-512', size - 512, size - 1],
    [`${size - 1024}-`, size - 1024, size - 1],
    [`${size - 2}-${size + 10}`, size - 2, size - 1],
    [`${size}-`, size, null]
  ]) {
    const response = await fetch(origin + path, { headers: { Range: 'bytes=' + range } });
    assert.equal(response.status, end === null ? 416 : 206, `${path} bytes=${range}: HTTP ${response.status}`);
    const bytes = end === null ? '*' : start + '-' + end;
    assert.equal(response.headers.get('content-range'), `bytes ${bytes}/${size}`);
    if (end === null) continue;
    assert.equal(response.headers.get('content-type'), 'video/mp4');
    assert.equal(response.headers.get('accept-ranges'), 'bytes');
    assert.equal(Number(response.headers.get('content-length')), end - start + 1);
    assert.deepEqual(Buffer.from(await response.arrayBuffer()), expected.subarray(start, end + 1));
  }
  console.log(`PASS ${path}: probe, middle, suffix, open, clamped and unsatisfiable ranges`);
}
