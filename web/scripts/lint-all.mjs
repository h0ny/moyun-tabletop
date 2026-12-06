import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { extname, join, relative, resolve } from 'node:path';
import { gzipSync } from 'node:zlib';

const WEB_ROOT = resolve(import.meta.dirname, '..');
const REPO_ROOT = resolve(WEB_ROOT, '..');
const errors = [];

function toPosixRel(path) {
  return relative(REPO_ROOT, path).replace(/\\/g, '/');
}

function hasLightColorSchemeMeta(html) {
  for (const tag of html.matchAll(/<meta\b[^>]*>/gi)) {
    const t = tag[0];
    if (/\bname=["']color-scheme["']/i.test(t) && /\bcontent=["']light["']/i.test(t)) {
      return true;
    }
  }
  return false;
}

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
    errors.push(`${toPosixRel(target)}: bare <select> is forbidden`);
  }
  if (!hasLightColorSchemeMeta(txt)) {
    errors.push(`${toPosixRel(target)}: missing explicit <meta name="color-scheme" content="light">`);
  }
}

walk(join(WEB_ROOT, 'src'), new Set(['.ts', '.js', '.css']), (file, content) => {
  const relFile = toPosixRel(file);
  const lines = content.split('\n');
  lines.forEach((line, idx) => {
    const loc = `${relFile}:${idx + 1}`;
    if (/<select[\s>]/i.test(line)) {
      errors.push(`${loc}: bare <select> is forbidden; use InkDropdown`);
    }
    if (file.endsWith('.ts') && /\bconsole\.log\(/.test(line)) {
      errors.push(`${loc}: stray console.log() in production source`);
    }
    if (
      (relFile.startsWith('web/src/core/') || relFile.startsWith('web/src/games/')) &&
      file.endsWith('.ts') &&
      /(:\s*any\b|\bas\s+any\b|<any>|Array<\s*any\s*>|Record<[^>]*\bany\b|\bany\[\])/.test(line)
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
const piecesGlbPath = join(REPO_ROOT, 'web/public/models/scholar_pieces.glb');
if (existsSync(piecesGlbPath)) {
  const glbBuf = readFileSync(piecesGlbPath);
  const jsonLen = glbBuf.readUInt32LE(12);
  const gltfJson = JSON.parse(glbBuf.subarray(20, 20 + jsonLen).toString('utf8'));
  const nodeNames = new Set((gltfJson.nodes || []).map((n) => n.name));
  for (const requiredNode of ['Piece_Gomoku', 'Piece_Xiangqi', 'Piece_Chess', 'Piece_Doudizhu', 'Piece_Junqi']) {
    if (!nodeNames.has(requiredNode)) {
      errors.push(`web/public/models/scholar_pieces.glb: missing required node \`${requiredNode}\``);
    }
  }
}

// 4. 3D performance & accessibility safeguards (replaces prose design constraints)
const lobby3dSrc = readFileSync(join(WEB_ROOT, 'src/lobby3d/index.ts'), 'utf8');
if (!/Math\.min\([^;]*devicePixelRatio[^;]*,\s*2(?:\.0+)?\s*\)/.test(lobby3dSrc)) {
  errors.push('web/src/lobby3d/index.ts: missing DPR <= 2 cap');
}
if (!lobby3dSrc.includes('visibilitychange')) {
  errors.push('web/src/lobby3d/index.ts: missing visibilitychange pause listener');
}
if (!lobby3dSrc.includes('prefersReducedMotion')) {
  errors.push('web/src/lobby3d/index.ts: missing prefers-reduced-motion degradation');
}

// 5. First-paint gzip budget (<= 250 KB) and lazy-loaded 3D chunk check when dist/ exists
const distIndex = join(WEB_ROOT, 'dist/index.html');
if (existsSync(distIndex)) {
  const html = readFileSync(distIndex, 'utf8');
  if (/vendor-three|lobby3d/.test(html)) {
    errors.push('web/dist/index.html: 3D chunks (vendor-three / lobby3d) must stay lazy-loaded, not preloaded in HTML');
  }
  const refs = [...html.matchAll(/(?:src|href)="(\/assets\/[^"]+)"/g)].map((m) => m[1]);
  let firstPaintGzipBytes = gzipSync(Buffer.from(html)).length;
  for (const ref of refs) {
    const assetPath = join(WEB_ROOT, 'dist', ref);
    if (!existsSync(assetPath)) {
      errors.push(`web/dist/index.html references missing asset: ${ref}`);
    } else {
      firstPaintGzipBytes += gzipSync(readFileSync(assetPath)).length;
    }
  }
  if (firstPaintGzipBytes > 250 * 1024) {
    errors.push(
      `web/dist/index.html first-paint gzip budget exceeded: ${(firstPaintGzipBytes / 1024).toFixed(1)} KB > 250 KB`
    );
  }
}

// 6. Verify all local markdown links & image links in README.md and docs/games/*.md resolve to real files,
//    and every docs/games/*.md file is linked from README.md (no orphaned game docs).
const readmePath = join(REPO_ROOT, 'README.md');
const readmeTxt = existsSync(readmePath) ? readFileSync(readmePath, 'utf8') : '';
const mdFiles = [readmePath];
const docsGamesDir = join(REPO_ROOT, 'docs/games');
if (existsSync(docsGamesDir)) {
  for (const f of readdirSync(docsGamesDir)) {
    if (f.endsWith('.md')) {
      mdFiles.push(join(docsGamesDir, f));
      const expectedRef = `docs/games/${f}`;
      if (!readmeTxt.includes(`(${expectedRef})`)) {
        errors.push(`README.md: missing link to ${expectedRef}`);
      }
    }
  }
}
for (const md of mdFiles) {
  if (!existsSync(md)) continue;
  const dir = resolve(md, '..');
  const txt = readFileSync(md, 'utf8');
  for (const m of txt.matchAll(/!?\[[^\]]*\]\(([^)#]+)(?:#[^)]*)?\)|<img[^>]+src="([^"]+)"/g)) {
    const link = (m[1] || m[2] || '').trim();
    if (!link || /^(?:https?:|mailto:|#)/i.test(link)) continue;
    const resolved = resolve(dir, link);
    if (!existsSync(resolved)) {
      errors.push(`${toPosixRel(md)}: broken local reference -> ${link}`);
    }
  }
  // Prevent CommonMark/GFM CJK bold delimiter breakage (e.g. `**foo（bar）**是`)
  txt.split('\n').forEach((line, idx) => {
    if (/[））」》】？：！]\*\*[^\s，。、：；！？））」》】.,:;!?)\]]/.test(line)) {
      errors.push(`${toPosixRel(md)}:${idx + 1}: CJK punctuation before closing ** followed by word breaks GFM bold rendering`);
    }
  });
  // Every docs/games/*.md must keep at least one clickable https:// authoritative rule link
  if (toPosixRel(md).startsWith('docs/games/') && !/权威依据[\s\S]{0,400}https:\/\//.test(txt)) {
    errors.push(`${toPosixRel(md)}: missing clickable https:// hyperlink in 权威依据`);
  }
}

// 7. SEO & AI-SEO (AgentReady AR-FIND-01 / AR-READ-01) guardrails
const indexHtml = readFileSync(join(WEB_ROOT, 'index.html'), 'utf8');
if (!/<meta\b[^>]*name=["']description["'][^>]*content=["'][^"']{40,}["']/i.test(indexHtml)) {
  errors.push('web/index.html: missing substantive <meta name="description">');
}
if (!/<meta\b[^>]*property=["']og:title["']/i.test(indexHtml)) {
  errors.push('web/index.html: missing Open Graph og:title metadata');
}
if (!/<link\b[^>]*href=["']\/llms\.txt["']/i.test(indexHtml)) {
  errors.push('web/index.html: missing <link> reference to /llms.txt');
}
const ldMatch = indexHtml.match(/<script\b[^>]*type=["']application\/ld\+json["'][^>]*>([\s\S]*?)<\/script>/i);
if (!ldMatch) {
  errors.push('web/index.html: missing JSON-LD structured data');
} else {
  try {
    JSON.parse(ldMatch[1]);
  } catch (err) {
    errors.push(`web/index.html: invalid JSON-LD (${err.message})`);
  }
}
const mainAppMatch = indexHtml.match(/<main\b[^>]*id=["']app["'][^>]*>([\s\S]*?)<\/main>/i);
if (!mainAppMatch || mainAppMatch[1].replace(/<[^>]+>/g, '').trim().length < 80) {
  errors.push('web/index.html: <main id="app"> must include initial semantic HTML content (AR-READ-01)');
}

const roomHtml = readFileSync(join(WEB_ROOT, 'room.html'), 'utf8');
if (!/<meta\b[^>]*name=["']robots["'][^>]*content=["'][^"']*noindex/i.test(roomHtml)) {
  errors.push('web/room.html: private room shell must declare <meta name="robots" content="noindex, nofollow">');
}

for (const pubRel of ['web/public/robots.txt', 'web/public/sitemap.xml', 'web/public/llms.txt', 'web/public/llms-full.txt']) {
  const full = join(REPO_ROOT, pubRel);
  if (!existsSync(full) || readFileSync(full, 'utf8').trim().length < 20) {
    errors.push(`${pubRel}: missing or empty SEO/AI discovery file`);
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
