// Measures palette.css with Rekta's colour library: node palette_check.mjs <path to rekta.color.js>
import { readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

const { contrast, apartFromStatus } = await import(pathToFileURL(process.argv[2]));
const read = name => readFileSync(new URL(name, import.meta.url), 'utf8');
const values = block => Object.fromEntries([...block.matchAll(/--([\w-]+):\s*(#\w{6});/g)].map(m => [m[1], m[2]]));
const blocks = css => [...css.matchAll(/:root[^{]*\{([^}]*)\}/g)].map(m => values(m[1]));

const [light, dark, lightMore, darkMore] = blocks(read('palette.css'));
const [rektaLight, rektaDark] = blocks(read('rekta/rekta.tokens.css'));
const sets = {
  light: [{ ...rektaLight, ...light }, 4.5],
  dark: [{ ...rektaDark, ...dark }, 4.5],
  'light, more contrast': [{ ...rektaLight, ...light, ...lightMore }, 7],
  'dark, more contrast': [{ ...rektaDark, ...dark, ...darkMore }, 7],
};
const TEXT = ['rk-text-primary', 'rk-text-contrast-high', 'rk-text-contrast-medium', 'rk-accent', 'code-type', 'code-literal'];
let failed = false;

function measure(set, text, ground, least) {
  const ratio = contrast(set[text], set[ground]);
  const low = ratio < least;
  failed ||= low;
  console.log(`  ${text} ${set[text]} on ${ground} ${set[ground]}: ${ratio.toFixed(2)}${low ? `  BELOW ${least}` : ''}`);
}

// No colour of the page may read as a status.
function measureApart(set, colour) {
  const theme = Object.fromEntries(Object.entries(set).map(([key, value]) => [key.replace(/^rk-/, ''), value]));
  const { problems } = apartFromStatus(set[colour], theme);
  failed ||= problems.length > 0;
  console.log(`  ${colour} apart from status: ${problems.length ? problems.join('; ') : 'yes'}`);
}

for (const [name, [set, least]] of Object.entries(sets)) {
  console.log(name);
  for (const text of TEXT) measure(set, text, 'rk-bg', least);
  for (const text of TEXT.slice(0, 3)) measure(set, text, 'rk-surface', least);
  measure(set, 'rk-on-accent', 'rk-accent', least);
  measure(set, 'rk-focus', 'rk-bg', 3);
  measure(set, 'rk-status-error-full', 'rk-bg', 3);
  for (const colour of ['rk-accent', 'code-type', 'code-literal']) measureApart(set, colour);
}
process.exit(failed ? 1 : 0);
