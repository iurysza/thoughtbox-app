// Stamp every local script and stylesheet in site/index.html with a content
// hash (?v=<sha256 prefix>), and record the stamps for the Worker, which only
// marks a URL immutable when its stamp matches the file being served.
// A deploy can then never pair a fresh module with a stale cached one.
//   node scripts/site-stamp.mjs          rewrite stamps
//   node scripts/site-stamp.mjs --check  fail if any stamp is stale (deploy gate)
import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';

const page = 'site/index.html';
const html = readFileSync(page, 'utf8');
const versions = {};
const local = /((?:src|href)=")(?:\.\/)?([\w-]+\.(?:js|css))(?:\?v=[\w]*)?"/g;
const stamped = html.replace(local, (_, attr, name) => {
  versions['/' + name] ??= createHash('sha256').update(readFileSync('site/' + name)).digest('hex').slice(0, 12);
  return `${attr}${name}?v=${versions['/' + name]}"`;
});
if (process.argv.includes('--check')) {
  if (stamped !== html) {
    console.error('site/index.html has stale asset stamps: run node scripts/site-stamp.mjs');
    process.exit(1);
  }
} else if (stamped !== html) {
  writeFileSync(page, stamped);
}
mkdirSync('.wrangler', { recursive: true });
writeFileSync('.wrangler/asset-versions.json', JSON.stringify(versions));
console.log(`stamped ${Object.keys(versions).length} assets`);
