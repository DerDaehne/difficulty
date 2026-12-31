// Measures both palettes with Rekta's colour library: node palette_check.mjs <path to rekta.color.js>
import { readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

const { contrast, apartFromStatus, oklch } = await import(pathToFileURL(process.argv[2]));
const read = name => readFileSync(new URL(name, import.meta.url), 'utf8');

const BLOCK = /(?:@media ([^{]+?)\s*\{\s*)?(:root[^{}]*?)\s*\{([^}]*)\}/g;
const DARK = '(prefers-color-scheme: dark)', MORE = '(prefers-contrast: more)';
// The media queries and selectors that apply in each set; the page sets no data- attributes.
const SETS = {
  light: [4.5, [''], [':root']],
  dark: [4.5, ['', DARK], [':root', ':root:not([data-theme="light"])']],
  'light, more contrast': [7, ['', MORE], [':root', ':root:not([data-contrast="normal"])']],
  'dark, more contrast': [7, ['', DARK, MORE, `${MORE} and ${DARK}`],
    [':root', ':root:not([data-theme="light"])', ':root:not([data-contrast="normal"])',
      ':root:not([data-contrast="normal"]):not([data-theme="light"])']],
};
const NEUTRAL = ['rk-bg', 'rk-surface', 'rk-text-primary', 'rk-text-contrast-high', 'rk-text-contrast-medium', 'rk-text-contrast-low'];
const TEXT = ['rk-text-primary', 'rk-text-contrast-high', 'rk-text-contrast-medium', 'rk-accent', 'code-type', 'code-literal'];
let failed = false;

function values(sheets, media, selectors) {
  const blocks = sheets.flatMap(css => [...css.matchAll(BLOCK)])
    .filter(([, query = '', selector]) => media.includes(query) && selectors.includes(selector));
  blocks.sort((a, b) => a[2].split(':not').length - b[2].split(':not').length);
  const set = Object.assign({}, ...blocks.map(([, , , body]) =>
    Object.fromEntries([...body.matchAll(/--([\w-]+):\s*([^;]+);/g)].map(([, name, value]) => [name, value]))));
  const resolve = value => value.replace(/^var\(--([\w-]+)\)$/, (_, name) => resolve(set[name]));
  return Object.fromEntries(Object.entries(set).map(([name, value]) => [name, resolve(value)]));
}

function check(passed, line) {
  failed ||= !passed;
  console.log(`  ${line}${passed ? '' : '  FAILED'}`);
}

function ratio(set, text, ground, least) {
  const found = contrast(set[text], set[ground]);
  check(found >= least, `${text} ${set[text]} on ${ground} ${set[ground]}: ${found.toFixed(2)}`);
  return found;
}

// Rekta's limits for neutrals: a warm cast, hue 72 to 85 degrees, chroma at most 0.022.
function checkNeutrals(set) {
  for (const name of NEUTRAL) {
    const [, chroma, hue] = oklch(set[name]);
    const rounded = Math.round(chroma * 1000) / 1000;
    check(rounded <= 0.022 && hue >= 72 && hue <= 85, `${name} ${set[name]}: chroma ${chroma.toFixed(3)}, hue ${hue.toFixed(0)}`);
  }
}

// No colour of the page may read as a status.
function checkApart(set, colour) {
  const theme = Object.fromEntries(Object.entries(set).map(([key, value]) => [key.replace(/^rk-/, ''), value]));
  const { problems } = apartFromStatus(set[colour], theme);
  check(problems.length === 0, `${colour} apart from status: ${problems.join('; ') || 'yes'}`);
}

for (const palette of ['cream', 'rekta']) {
  const sheets = [read('rekta/rekta.tokens.css'), read('site.css'), read(`palette-${palette}.css`)];
  for (const [name, [least, media, selectors]] of Object.entries(SETS)) {
    console.log(`${palette}: ${name}`);
    const set = values(sheets, media, selectors);
    checkNeutrals(set);
    const texts = TEXT.map(text => ratio(set, text, 'rk-bg', least));
    texts.push(...TEXT.slice(0, 3).map(text => ratio(set, text, 'rk-surface', least)));
    texts.push(ratio(set, 'rk-on-accent', 'rk-accent', least));
    ratio(set, 'rk-focus', 'rk-bg', 3);
    ratio(set, 'rk-status-error-full', 'rk-bg', 3);
    for (const colour of ['rk-accent', 'code-type', 'code-literal']) checkApart(set, colour);
    console.log(`  lowest text contrast: ${Math.min(...texts).toFixed(2)} (at least ${least})`);
  }
}
process.exit(failed ? 1 : 0);
