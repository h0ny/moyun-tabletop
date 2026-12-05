import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, extname } from 'node:path';

const roots = ['index.html', 'room.html', 'src'];
const exts = new Set(['.html', '.ts', '.js', '.css']);
const violations = [];

function walk(path) {
  const st = statSync(path);
  if (st.isDirectory()) {
    for (const entry of readdirSync(path)) {
      walk(join(path, entry));
    }
    return;
  }
  if (!exts.has(extname(path))) return;
  const content = readFileSync(path, 'utf8');
  const lines = content.split('\n');
  lines.forEach((line, idx) => {
    if (/<select[\s>]/i.test(line)) {
      violations.push(`${path}:${idx + 1}: bare <select> is forbidden; use custom accessible dropdown component`);
    }
  });
}

for (const r of roots) {
  walk(r);
}

if (violations.length > 0) {
  console.error('UI Guardrail failed:\n' + violations.join('\n'));
  process.exit(1);
}
console.log('UI Guardrail OK: no bare <select> found.');
