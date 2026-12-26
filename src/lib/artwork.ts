/**
 * Offline-first procedural SVG artwork generators for Arcus dev preview & fallbacks.
 * Produces crisp 2:3 posters, 16:9 hero backdrops, transparent clear logos, and
 * EU-default platform banners matching the obsidian + turquoise aesthetic.
 */

function escapeXml(value: string): string {
  return value
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&apos;');
}

function toDataUri(svg: string): string {
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg.trim())}`;
}

export interface PosterOptions {
  title: string;
  subtitle?: string;
  year?: string;
  accentA: string;
  accentB: string;
  bgDark?: string;
  motif?: 'crystal' | 'city' | 'noir' | 'blade' | 'rings' | 'portal' | 'knight' | 'ember' | 'fog' | 'sigil';
}

function buildMotif(motif: PosterOptions['motif'], accentA: string, accentB: string): string {
  switch (motif) {
    case 'crystal':
      return `
        <polygon points="150,70 205,180 150,305 95,180" fill="${accentA}" fill-opacity="0.32" stroke="${accentA}" stroke-opacity="0.8" stroke-width="1.5"/>
        <polygon points="150,70 150,305 95,180" fill="#ffffff" fill-opacity="0.14"/>
        <polygon points="150,95 182,180 150,275 118,180" fill="${accentB}" fill-opacity="0.28"/>
        <circle cx="150" cy="180" r="88" fill="${accentA}" fill-opacity="0.12"/>
      `;
    case 'city':
      return `
        <rect x="28" y="185" width="38" height="160" fill="${accentB}" fill-opacity="0.28"/>
        <rect x="74" y="140" width="44" height="205" fill="${accentA}" fill-opacity="0.24"/>
        <rect x="128" y="110" width="52" height="235" fill="${accentB}" fill-opacity="0.32"/>
        <rect x="190" y="155" width="40" height="190" fill="${accentA}" fill-opacity="0.2"/>
        <rect x="238" y="198" width="36" height="147" fill="${accentB}" fill-opacity="0.22"/>
        <line x1="0" y1="220" x2="300" y2="165" stroke="${accentA}" stroke-opacity="0.45" stroke-width="2"/>
        <line x1="0" y1="245" x2="300" y2="210" stroke="${accentB}" stroke-opacity="0.35" stroke-width="1.5"/>
      `;
    case 'rings':
      return `
        <circle cx="150" cy="168" r="84" fill="none" stroke="${accentA}" stroke-width="5" stroke-opacity="0.7"/>
        <circle cx="150" cy="128" r="46" fill="none" stroke="${accentA}" stroke-width="2.5" stroke-opacity="0.5"/>
        <circle cx="122" cy="192" r="42" fill="none" stroke="${accentB}" stroke-width="2.5" stroke-opacity="0.55"/>
        <circle cx="178" cy="192" r="42" fill="none" stroke="${accentB}" stroke-width="2.5" stroke-opacity="0.55"/>
        <line x1="150" y1="62" x2="150" y2="275" stroke="${accentA}" stroke-width="3" stroke-opacity="0.7"/>
      `;
    case 'portal':
      return `
        <ellipse cx="110" cy="175" rx="46" ry="86" fill="none" stroke="#00B8FF" stroke-width="7" stroke-opacity="0.85"/>
        <ellipse cx="195" cy="175" rx="46" ry="86" fill="none" stroke="#FF8A1E" stroke-width="7" stroke-opacity="0.85"/>
        <ellipse cx="110" cy="175" rx="34" ry="70" fill="#00B8FF" fill-opacity="0.12"/>
        <ellipse cx="195" cy="175" rx="34" ry="70" fill="#FF8A1E" fill-opacity="0.12"/>
      `;
    case 'blade':
      return `
        <path d="M150 58 L168 250 L150 288 L132 250 Z" fill="${accentA}" fill-opacity="0.55"/>
        <path d="M98 205 L202 155" stroke="${accentB}" stroke-width="8" stroke-linecap="round" stroke-opacity="0.65"/>
        <circle cx="150" cy="178" r="78" fill="none" stroke="${accentA}" stroke-width="2" stroke-opacity="0.35"/>
      `;
    case 'ember':
      return `
        <circle cx="150" cy="165" r="95" fill="${accentA}" fill-opacity="0.16"/>
        <path d="M150 75 C195 140 218 195 150 278 C82 195 105 140 150 75 Z" fill="${accentA}" fill-opacity="0.38" stroke="${accentB}" stroke-width="2"/>
        <path d="M150 130 C175 168 182 205 150 248 C118 205 125 168 150 130 Z" fill="#ffffff" fill-opacity="0.16"/>
      `;
    case 'knight':
      return `
        <path d="M62 248 L112 102 L150 142 L188 102 L238 248 L188 212 L150 238 L112 212 Z" fill="${accentA}" fill-opacity="0.35" stroke="${accentB}" stroke-opacity="0.65" stroke-width="2"/>
        <circle cx="150" cy="150" r="90" fill="none" stroke="${accentB}" stroke-width="1.5" stroke-opacity="0.25"/>
      `;
    case 'noir':
      return `
        <rect x="0" y="0" width="300" height="450" fill="url(#beam)"/>
        <circle cx="150" cy="140" r="60" fill="${accentA}" fill-opacity="0.22"/>
        <path d="M110 290 L132 165 L168 165 L190 290 Z" fill="#05070B" fill-opacity="0.7"/>
      `;
    case 'fog':
      return `
        <ellipse cx="150" cy="150" rx="110" ry="60" fill="${accentA}" fill-opacity="0.18"/>
        <ellipse cx="120" cy="215" rx="120" ry="50" fill="${accentB}" fill-opacity="0.18"/>
        <path d="M70 250 Q150 190 230 250" fill="none" stroke="${accentA}" stroke-width="2.5" stroke-opacity="0.5"/>
      `;
    default:
      return `
        <rect x="65" y="95" width="170" height="170" rx="22" transform="rotate(45 150 180)" fill="${accentA}" fill-opacity="0.16" stroke="${accentA}" stroke-width="2" stroke-opacity="0.55"/>
        <circle cx="150" cy="180" r="56" fill="${accentB}" fill-opacity="0.25"/>
      `;
  }
}

export function makePoster(opts: PosterOptions): string {
  const bg = opts.bgDark ?? '#0E131E';
  const lines = wrapTitle(opts.title, 14);
  const titleYBase = opts.subtitle ? 364 : 378;
  const lineHeight = lines.length > 2 ? 25 : 29;

  const titleSvg = lines
    .map((line, i) => {
      const y = titleYBase - (lines.length - 1 - i) * lineHeight;
      return `<text x="150" y="${y}" text-anchor="middle" font-family="Inter, Segoe UI, sans-serif" font-weight="800" font-size="${lines.length > 2 ? 22 : 25}" letter-spacing="0.04em" fill="#F8FAFC">${escapeXml(line.toUpperCase())}</text>`;
    })
    .join('');

  const svg = `
  <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 300 450" width="300" height="450">
    <defs>
      <linearGradient id="bg" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0%" stop-color="${bg}"/>
        <stop offset="52%" stop-color="${opts.accentB}" stop-opacity="0.55"/>
        <stop offset="100%" stop-color="#07090D"/>
      </linearGradient>
      <radialGradient id="glow" cx="50%" cy="38%" r="58%">
        <stop offset="0%" stop-color="${opts.accentA}" stop-opacity="0.55"/>
        <stop offset="65%" stop-color="${opts.accentB}" stop-opacity="0.12"/>
        <stop offset="100%" stop-color="#07090D" stop-opacity="0"/>
      </radialGradient>
      <linearGradient id="fade" x1="0" y1="0" x2="0" y2="1">
        <stop offset="0%" stop-color="#07090D" stop-opacity="0.05"/>
        <stop offset="58%" stop-color="#07090D" stop-opacity="0.22"/>
        <stop offset="100%" stop-color="#07090D" stop-opacity="0.96"/>
      </linearGradient>
      <linearGradient id="beam" x1="0.2" y1="0" x2="0.8" y2="1">
        <stop offset="0%" stop-color="${opts.accentA}" stop-opacity="0.24"/>
        <stop offset="100%" stop-color="#000000" stop-opacity="0"/>
      </linearGradient>
    </defs>
    <rect width="300" height="450" fill="url(#bg)"/>
    <rect width="300" height="450" fill="url(#glow)"/>
    ${buildMotif(opts.motif, opts.accentA, opts.accentB)}
    <rect width="300" height="450" fill="url(#fade)"/>
    <rect x="12" y="12" width="276" height="426" rx="10" fill="none" stroke="#ffffff" stroke-opacity="0.09" stroke-width="1"/>
    ${titleSvg}
    ${
      opts.subtitle
        ? `<text x="150" y="394" text-anchor="middle" font-family="Inter, Segoe UI, sans-serif" font-weight="600" font-size="11.5" letter-spacing="0.18em" fill="${opts.accentA}">${escapeXml(opts.subtitle.toUpperCase())}</text>`
        : ''
    }
    ${
      opts.year
        ? `<text x="150" y="420" text-anchor="middle" font-family="Inter, Segoe UI, sans-serif" font-weight="500" font-size="11" letter-spacing="0.12em" fill="#94A3B8">${escapeXml(opts.year)}</text>`
        : ''
    }
  </svg>`;

  return toDataUri(svg);
}

export function makeHero(opts: {
  title: string;
  accentA: string;
  accentB: string;
  bgDark?: string;
}): string {
  const bg = opts.bgDark ?? '#0B0F17';
  const svg = `
  <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 720" width="1280" height="720">
    <defs>
      <linearGradient id="hbg" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0%" stop-color="${bg}"/>
        <stop offset="45%" stop-color="${opts.accentB}" stop-opacity="0.6"/>
        <stop offset="100%" stop-color="#090C12"/>
      </linearGradient>
      <radialGradient id="hglow1" cx="72%" cy="38%" r="45%">
        <stop offset="0%" stop-color="${opts.accentA}" stop-opacity="0.5"/>
        <stop offset="100%" stop-color="${opts.accentA}" stop-opacity="0"/>
      </radialGradient>
      <radialGradient id="hglow2" cx="24%" cy="70%" r="42%">
        <stop offset="0%" stop-color="${opts.accentB}" stop-opacity="0.35"/>
        <stop offset="100%" stop-color="${opts.accentB}" stop-opacity="0"/>
      </radialGradient>
      <pattern id="grid" width="64" height="64" patternUnits="userSpaceOnUse">
        <path d="M 64 0 L 0 0 0 64" fill="none" stroke="#ffffff" stroke-opacity="0.035" stroke-width="1"/>
      </pattern>
    </defs>
    <rect width="1280" height="720" fill="url(#hbg)"/>
    <rect width="1280" height="720" fill="url(#hglow1)"/>
    <rect width="1280" height="720" fill="url(#hglow2)"/>
    <rect width="1280" height="720" fill="url(#grid)"/>
    <circle cx="960" cy="270" r="240" fill="none" stroke="${opts.accentA}" stroke-opacity="0.22" stroke-width="2"/>
    <circle cx="960" cy="270" r="165" fill="none" stroke="#ffffff" stroke-opacity="0.1" stroke-width="1.5"/>
    <path d="M0 540 Q360 440 720 510 T1280 420 L1280 720 L0 720 Z" fill="#0E1015" fill-opacity="0.45"/>
    <path d="M0 610 Q420 520 820 580 T1280 510 L1280 720 L0 720 Z" fill="#0E1015" fill-opacity="0.72"/>
  </svg>`;
  return toDataUri(svg);
}

export function makeClearLogo(text: string, accent: string): string {
  const safe = escapeXml(text.toUpperCase());
  const width = Math.max(420, Math.min(760, text.length * 36 + 60));
  const svg = `
  <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} 96" width="${width}" height="96">
    <text x="4" y="68" font-family="Inter, Segoe UI, sans-serif" font-weight="900" font-size="56" letter-spacing="0.06em" fill="#F8FAFC">${safe}</text>
    <rect x="4" y="79" width="${Math.min(width - 24, text.length * 24)}" height="4" rx="2" fill="${accent}"/>
  </svg>`;
  return toDataUri(svg);
}

export function makePlatformBanner(label: string, region: string, bg: string, fg = '#FFFFFF', accent = '#06C8C8'): string {
  const svg = `
  <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 360 46" width="360" height="46">
    <defs>
      <linearGradient id="pb" x1="0" y1="0" x2="1" y2="0">
        <stop offset="0%" stop-color="${bg}"/>
        <stop offset="72%" stop-color="${bg}"/>
        <stop offset="100%" stop-color="#0E1015"/>
      </linearGradient>
    </defs>
    <rect width="360" height="46" fill="url(#pb)"/>
    <rect x="0" y="42" width="360" height="4" fill="${accent}"/>
    <text x="16" y="29" font-family="Inter, Segoe UI, sans-serif" font-weight="800" font-size="18" letter-spacing="0.08em" fill="${fg}">${escapeXml(label.toUpperCase())}</text>
    <rect x="304" y="12" width="42" height="20" rx="4" fill="#000000" fill-opacity="0.35" stroke="#ffffff" stroke-opacity="0.22"/>
    <text x="325" y="26" text-anchor="middle" font-family="Inter, Segoe UI, sans-serif" font-weight="700" font-size="10" letter-spacing="0.08em" fill="#F1F5F9">${escapeXml(region)}</text>
  </svg>`;
  return toDataUri(svg);
}

function wrapTitle(title: string, maxChars: number): string[] {
  const words = title.split(/\s+/);
  const lines: string[] = [];
  let current = '';
  for (const w of words) {
    if (!current) {
      current = w;
    } else if ((current + ' ' + w).length <= maxChars) {
      current += ' ' + w;
    } else {
      lines.push(current);
      current = w;
    }
  }
  if (current) lines.push(current);
  return lines.slice(0, 3);
}
