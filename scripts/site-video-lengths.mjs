// The ASSETS binding can omit Content-Length even when the public URL has it.
// Record file sizes at build time instead of loading each MP4 into Worker memory.
import { mkdirSync, readdirSync, statSync, writeFileSync } from 'node:fs';

const lengths = {};
for (const name of readdirSync('site/assets/video')) {
  if (!name.endsWith('.mp4')) continue;
  const path = '/assets/video/' + name;
  lengths[path] = statSync('site' + path).size;
}
mkdirSync('.wrangler', { recursive: true });
writeFileSync('.wrangler/video-lengths.json', JSON.stringify(lengths));
