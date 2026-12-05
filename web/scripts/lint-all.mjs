import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { extname, join, resolve } from 'node:path';

const WEB_ROOT = resolve(import.meta.dirname, '..');
const REPO_ROOT = resolve(WEB_ROOT, '..');
const errors = [];

function walk(dir, exts, visitor) {
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    const st = statSync(full);
    if (st.isDirectory()) {
      if (entry === 'node_modules' || entry === 'dist') continue;
      walk(full, exts, visitor);
    } else if (exts.has(extname(full))) {
      visitor(full, readFileSync(full, 'utf8'));
    }
  }
}

// 1. No bare native <select> in HTML/TS/JS/CSS
for (const target of [join(WEB_ROOT, 'index.html'), join(WEB_ROOT, 'room.html')]) {
  const txt = readFileSync(target, 'utf8');
  if (/<select[\s>]/i.test(txt)) {
    errors.push(`${target}: bare <select> is forbidden`);
  }
  if (!/name="color-scheme"\s+content="light"/i.test(txt)) {
    errors.push(`${target}: missing explicit <meta name="color-scheme" content="light">`);
  }
}

walk(join(WEB_ROOT, 'src'), new Set(['.ts', '.js', '.css']), (file, content) => {
  const lines = content.split('\n');
  lines.forEach((line, idx) => {
    const loc = `${file.replace(REPO_ROOT + '/', '')}:${idx + 1}`;
    if (/<select[\s>]/i.test(line)) {
      errors.push(`${loc}: bare <select> is forbidden; use InkDropdown`);
    }
    if (file.endsWith('.ts') && /\bconsole\.log\(/.test(line)) {
      errors.push(`${loc}: stray console.log() in production source`);
    }
    if (
      (file.includes('/src/core/') || file.includes('/src/games/')) &&
      file.endsWith('.ts') &&
      /(:\s*any\b|\bas\s+any\b)/.test(line)
    ) {
      errors.push(`${loc}: explicit \`any\` forbidden in core/games`);
    }
  });
});

// 2. Explicit color-scheme: light in tokens.css
const tokensCss = readFileSync(join(WEB_ROOT, 'src/styles/tokens.css'), 'utf8');
if (!/color-scheme:\s*light\s*;/.test(tokensCss)) {
  errors.push('web/src/styles/tokens.css: missing explicit `color-scheme: light;`');
}

// 3. Blender GLB asset & SVG brand asset integrity + size budget (< 800 KB combined GLB)
const requiredAssets = [
  'web/public/models/ink_scroll_board.glb',
  'web/public/models/scholar_pieces.glb',
  'web/public/brand/moyun-logo-icon.svg',
  'web/public/brand/moyun-logo-horizontal.svg',
  'web/public/brand/moyun-logo-vertical.svg',
  'web/public/brand/moyun-logo-mono-dark.svg',
];
let totalGlbBytes = 0;
for (const rel of requiredAssets) {
  const full = join(REPO_ROOT, rel);
  if (!existsSync(full)) {
    errors.push(`missing required asset: ${rel}`);
  } else if (rel.endsWith('.glb')) {
    totalGlbBytes += statSync(full).size;
  }
}
if (totalGlbBytes > 800 * 1024) {
  errors.push(`GLB bundle budget exceeded: ${(totalGlbBytes / 1024).toFixed(1)} KB > 800 KB`);
}

// 4. Verify markdown image links in README.md and docs/games/*.md resolve to real files
const mdFiles = [join(REPO_ROOT, 'README.md')];
const docsGamesDir = join(REPO_ROOT, 'docs/games');
if (existsSync(docsGamesDir)) {
  for (const f of readdirSync(docsGamesDir)) {
    if (f.endsWith('.md')) mdFiles.push(join(docsGamesDir, f));
  }
}
for (const md of mdFiles) {
  if (!existsSync(md)) continue;
  const dir = resolve(md, '..');
  const txt = readFileSync(md, 'utf8');
  for (const m of txt.matchAll(/!\[[^\]]*\]\(([^)]+)\)|<img[^>]+src="([^"]+)"/g)) {
    const link = (m[1] || m[2] || '').trim();
    if (!link || /^https?:\/\//i.test(link)) continue;
    const resolved = resolve(dir, link);
    if (!existsSync(resolved)) {
      errors.push(`${md.replace(REPO_ROOT + '/', '')}: broken image reference -> ${link}`);
    }
  }
}

if (errors.length > 0) {
  console.error(`UI & Asset Lint FAILED (${errors.length} issue(s)):\n- ` + errors.join('\n- '));
  process.exit(1);
}
console.log(
  `UI & Asset Lint OK (0 native <select>, strict color-scheme, 0 any/console.log, GLBs ${(
    totalGlbBytes / 1024
  ).toFixed(1)} KB <= 800 KB, all doc images valid).`
);
