#!/usr/bin/env node
// Print Thoughtbox site analytics (Cloudflare Workers Analytics Engine)
// alongside GitHub release asset download counts.
//
// Required env vars for Cloudflare analytics:
//   CLOUDFLARE_ACCOUNT_ID  Cloudflare account ID
//   CLOUDFLARE_API_TOKEN   API token with Account -> Account Analytics -> Read
//
// Optional env vars:
//   THOUGHTBOX_ANALYTICS_DATASET  Dataset name (default: thoughtbox_site_events)
//   THOUGHTBOX_GITHUB_REPO        GitHub repo (default: iurysza/thoughtbox-app)
//
// Usage:
//   node scripts/site-stats.mjs
//   node scripts/site-stats.mjs --github-only
import { execFileSync } from 'node:child_process';

const DATASET = process.env.THOUGHTBOX_ANALYTICS_DATASET || 'thoughtbox_site_events';
const REPO = process.env.THOUGHTBOX_GITHUB_REPO || 'iurysza/thoughtbox-app';
const API_BASE = (process.env.CLOUDFLARE_API_BASE || 'https://api.cloudflare.com/client/v4').replace(/\/+$/, '');

const EVENT_ORDER = [
  ['pageview', ''],
  ['download_click', 'panel'],
  ['download_click', 'toast'],
  ['install_copy', 'panel'],
  ['install_fetch', 'curl'],
  ['install_fetch', 'browser'],
  ['install_fetch', 'other'],
  ['film_play', 'launch'],
  ['film_play', 'maker'],
  ['github_click', 'footer']
];

function usage() {
  console.log(`Usage: node scripts/site-stats.mjs [--github-only]

Reads Cloudflare credentials from environment variables (never printed):
  CLOUDFLARE_ACCOUNT_ID   Cloudflare account ID
  CLOUDFLARE_API_TOKEN    API token with Account -> Account Analytics -> Read

Optional environment variables:
  THOUGHTBOX_ANALYTICS_DATASET   Dataset name (default: thoughtbox_site_events)
  THOUGHTBOX_GITHUB_REPO         GitHub repo (default: iurysza/thoughtbox-app)`);
}

function fmtNum(n) {
  return Math.round(Number(n) || 0).toLocaleString('en-US');
}

function printTable(headers, rows, rightAlign = []) {
  const alignSet = new Set(rightAlign);
  const widths = headers.map((h, i) =>
    Math.max(h.length, ...rows.map(r => String(r[i] ?? '').length))
  );
  const render = cols =>
    cols.map((c, i) => {
      const s = String(c ?? '');
      return alignSet.has(i) ? s.padStart(widths[i]) : s.padEnd(widths[i]);
    }).join('  ');

  console.log(render(headers));
  console.log(widths.map(w => '-'.repeat(w)).join('  '));
  for (const row of rows) console.log(render(row));
}

async function queryAnalytics(accountId, apiToken, sql) {
  const endpoint = `${API_BASE}/accounts/${encodeURIComponent(accountId)}/analytics_engine/sql`;
  const response = await fetch(endpoint, {
    method: 'POST',
    headers: {
      'Authorization': `Bearer ${apiToken}`,
      'Content-Type': 'text/plain'
    },
    body: sql
  });

  const text = await response.text();
  if (!response.ok) {
    // Workers Analytics Engine returns 400 before the first data point creates the table.
    if (response.status === 400 && /does not exist|unknown table|not found/i.test(text)) {
      return { missingTable: true, data: [] };
    }
    const detail = text.slice(0, 200).replace(/\s+/g, ' ').trim();
    throw new Error(`Cloudflare SQL API returned HTTP ${response.status}${detail ? `: ${detail}` : ''}`);
  }

  const parsed = JSON.parse(text);
  return { missingTable: false, data: Array.isArray(parsed.data) ? parsed.data : [] };
}

function printSiteAnalytics(events24h, events7d, refs24h, refs7d, devices7d) {
  console.log(`Site events (${DATASET})`);

  const counts = new Map();
  for (const [event, detail] of EVENT_ORDER) {
    counts.set(`${event}\0${detail}`, { event, detail, h24: 0, d7: 0 });
  }
  const addRow = (row, field) => {
    const event = String(row.event ?? '');
    const detail = String(row.detail ?? '');
    const key = `${event}\0${detail}`;
    if (!counts.has(key)) counts.set(key, { event, detail, h24: 0, d7: 0 });
    counts.get(key)[field] += Number(row.total) || 0;
  };
  for (const row of events24h) addRow(row, 'h24');
  for (const row of events7d) addRow(row, 'd7');

  const eventRows = [...counts.values()].map(r => [
    r.event,
    r.detail || 'total',
    fmtNum(r.h24),
    fmtNum(r.d7)
  ]);
  printTable(['Event', 'Detail', '24h', '7d'], eventRows, [2, 3]);

  console.log('\nReferrers (pageview)');
  const refMap = new Map();
  for (const row of refs24h) {
    const host = String(row.ref || 'direct');
    refMap.set(host, { host, h24: Number(row.total) || 0, d7: 0 });
  }
  for (const row of refs7d) {
    const host = String(row.ref || 'direct');
    const entry = refMap.get(host) || { host, h24: 0, d7: 0 };
    entry.d7 = Number(row.total) || 0;
    refMap.set(host, entry);
  }
  const refRows = [...refMap.values()]
    .sort((a, b) => b.d7 - a.d7 || b.h24 - a.h24 || a.host.localeCompare(b.host))
    .map(r => [r.host, fmtNum(r.h24), fmtNum(r.d7)]);
  if (refRows.length === 0) {
    console.log('(no pageviews in the last 7 days)');
  } else {
    printTable(['Host', '24h', '7d'], refRows, [1, 2]);
  }

  console.log('\nDevices (pageview, 7d)');
  const devCounts = { desktop: 0, mobile: 0, tablet: 0 };
  for (const row of devices7d) {
    const key = String(row.device || '');
    if (key) devCounts[key] = (devCounts[key] || 0) + (Number(row.total) || 0);
  }
  console.log(
    Object.entries(devCounts)
      .map(([k, v]) => `${k}: ${fmtNum(v)}`)
      .join('  ')
  );
}

function fetchGitHubReleases() {
  const raw = execFileSync('gh', ['api', `repos/${REPO}/releases`, '--paginate'], {
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe']
  });
  const releases = JSON.parse(raw);
  return Array.isArray(releases) ? releases : [];
}

function printGitHubDownloads() {
  console.log(`GitHub release downloads (${REPO})`);
  let releases;
  try {
    releases = fetchGitHubReleases();
  } catch (error) {
    const msg = error?.stderr ? String(error.stderr).trim() : String(error?.message || error);
    console.log(`(unavailable via gh api: ${msg.split('\n')[0]})`);
    return;
  }

  const rows = [];
  for (const rel of releases) {
    if (rel.draft) continue;
    const tag = String(rel.tag_name || '');
    const assets = Array.isArray(rel.assets) ? rel.assets : [];
    for (const asset of assets) {
      rows.push([tag, String(asset.name || ''), fmtNum(asset.download_count)]);
    }
  }
  if (rows.length === 0) {
    console.log('(no published release assets found)');
    return;
  }
  printTable(['Release', 'Asset', 'Downloads'], rows, [2]);
}

async function main() {
  const args = process.argv.slice(2);
  if (args.includes('-h') || args.includes('--help')) {
    usage();
    return;
  }
  const githubOnly = args.includes('--github-only');
  const unknown = args.filter(a => a !== '--github-only');
  if (unknown.length > 0) {
    console.error(`Unknown argument: ${unknown[0]}`);
    process.exit(2);
  }

  if (!githubOnly) {
    if (!/^[A-Za-z0-9_]+$/.test(DATASET)) {
      console.error('Invalid THOUGHTBOX_ANALYTICS_DATASET: only letters, digits, and underscores are allowed.');
      process.exit(2);
    }

    const accountId = process.env.CLOUDFLARE_ACCOUNT_ID?.trim() || '';
    const apiToken = (process.env.CLOUDFLARE_API_TOKEN || process.env.CF_ANALYTICS_TOKEN || '').trim();
    if (!accountId || !apiToken) {
      const missing = [
        !accountId && 'CLOUDFLARE_ACCOUNT_ID',
        !apiToken && 'CLOUDFLARE_API_TOKEN'
      ].filter(Boolean);
      console.error(`Missing required environment variable(s): ${missing.join(', ')}`);
      console.error('Run with --help for setup details, or --github-only for release download counts.');
      process.exit(2);
    }

    const [e24, e7, r24, r7, d7] = await Promise.all([
      queryAnalytics(
        accountId,
        apiToken,
        `SELECT blob1 AS event, blob2 AS detail, SUM(_sample_interval) AS total FROM ${DATASET} WHERE timestamp >= NOW() - INTERVAL '24' HOUR GROUP BY event, detail ORDER BY total DESC FORMAT JSON`
      ),
      queryAnalytics(
        accountId,
        apiToken,
        `SELECT blob1 AS event, blob2 AS detail, SUM(_sample_interval) AS total FROM ${DATASET} WHERE timestamp >= NOW() - INTERVAL '7' DAY GROUP BY event, detail ORDER BY total DESC FORMAT JSON`
      ),
      queryAnalytics(
        accountId,
        apiToken,
        `SELECT blob3 AS ref, SUM(_sample_interval) AS total FROM ${DATASET} WHERE blob1 = 'pageview' AND timestamp >= NOW() - INTERVAL '24' HOUR GROUP BY ref ORDER BY total DESC LIMIT 20 FORMAT JSON`
      ),
      queryAnalytics(
        accountId,
        apiToken,
        `SELECT blob3 AS ref, SUM(_sample_interval) AS total FROM ${DATASET} WHERE blob1 = 'pageview' AND timestamp >= NOW() - INTERVAL '7' DAY GROUP BY ref ORDER BY total DESC LIMIT 20 FORMAT JSON`
      ),
      queryAnalytics(
        accountId,
        apiToken,
        `SELECT blob4 AS device, SUM(_sample_interval) AS total FROM ${DATASET} WHERE blob1 = 'pageview' AND timestamp >= NOW() - INTERVAL '7' DAY GROUP BY device ORDER BY total DESC FORMAT JSON`
      )
    ]);

    if (e24.missingTable || e7.missingTable) {
      console.log(`Site events (${DATASET})\n(no events recorded yet; dataset is created automatically on the first write)`);
    } else {
      printSiteAnalytics(e24.data, e7.data, r24.data, r7.data, d7.data);
    }
    console.log('');
  }

  printGitHubDownloads();
}

await main();
