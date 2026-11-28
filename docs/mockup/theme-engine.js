// Eve 테마 엔진 (시안용 JS 버전 — 실제 구현은 Rust eve-theme 크레이트에서 같은 알고리즘을 사용)
// 1) 색 변환: sRGB <-> OKLab/OKLCH
// 2) 테마 생성: 중립 색상(바탕) + 강조 색상 → 역할별 토큰, 대비 자동 보정
// 3) 미디어 분석: 픽셀 샘플 → OKLab k-means → 대표색·바탕색·밝기 모드 선택
// 4) 배경 위 가독성: 배경의 가장 나쁜 영역 기준으로 UI 면의 불투명도 계산
(function (root) {
  'use strict';
  const clamp = (x, a, b) => Math.min(b, Math.max(a, x));
  const toLin = c => (c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4));
  const toGam = c => (c <= 0.0031308 ? 12.92 * c : 1.055 * Math.pow(c, 1 / 2.4) - 0.055);

  function rgbToOklab(r, g, b) { // r,g,b: 0..255
    const R = toLin(r / 255), G = toLin(g / 255), B = toLin(b / 255);
    const l = Math.cbrt(0.4122214708 * R + 0.5363421583 * G + 0.0514359808 * B);
    const m = Math.cbrt(0.2119034982 * R + 0.6806995451 * G + 0.1073969566 * B);
    const s = Math.cbrt(0.0883024619 * R + 0.2817188376 * G + 0.6299787005 * B);
    return [0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
      1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
      0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s];
  }
  function oklabToLinear(L, a, b) {
    const l = Math.pow(L + 0.3963377774 * a + 0.2158037573 * b, 3);
    const m = Math.pow(L - 0.1055613458 * a - 0.0638541728 * b, 3);
    const s = Math.pow(L - 0.0894841775 * a - 1.2914855480 * b, 3);
    return [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
      -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
      -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s];
  }
  const inGamut = v => v.every(x => x >= -1e-4 && x <= 1 + 1e-4);
  // OKLCH → sRGB [0..255], 색역 밖이면 채도를 줄여서 맞춤
  function oklch(L, C, h) {
    L = clamp(L, 0, 1);
    const hr = h * Math.PI / 180;
    let lo = 0, hi = Math.max(C, 0), lin = oklabToLinear(L, hi * Math.cos(hr), hi * Math.sin(hr));
    if (!inGamut(lin)) {
      for (let i = 0; i < 24; i++) {
        const mid = (lo + hi) / 2, t = oklabToLinear(L, mid * Math.cos(hr), mid * Math.sin(hr));
        if (inGamut(t)) lo = mid; else hi = mid;
      }
      lin = oklabToLinear(L, lo * Math.cos(hr), lo * Math.sin(hr));
    }
    return lin.map(x => Math.round(clamp(toGam(clamp(x, 0, 1)), 0, 1) * 255));
  }
  const hex = c => '#' + c.map(x => x.toString(16).padStart(2, '0')).join('').toUpperCase();
  function parseHex(h) { h = h.replace('#', ''); return [0, 2, 4].map(i => parseInt(h.slice(i, i + 2), 16)); }
  function luminance(c) { const [r, g, b] = c.map(x => toLin(x / 255)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; }
  function contrast(a, b) { const x = luminance(a), y = luminance(b); return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05); }
  function toLch(c) { const [L, a, b] = rgbToOklab(c[0], c[1], c[2]); return { L, C: Math.hypot(a, b), h: (Math.atan2(b, a) * 180 / Math.PI + 360) % 360 }; }
  function mix(a, b, t) { return a.map((x, i) => Math.round(x * t + b[i] * (1 - t))); } // t = a의 비율

  // 글자가 바탕 대비 target 이상이 되도록 밝기 L을 조정
  function ensure(L, C, h, bg, target, dir) {
    let c = oklch(L, C, h);
    for (let i = 0; i < 60 && contrast(c, bg) < target; i++) { L = clamp(L + dir * 0.01, 0, 1); c = oklch(L, C, h); }
    return c;
  }

  // spec: { mode:'dark'|'light', nh: 중립 색상각, nc: 중립 채도, ah: 강조 색상각, ac: 강조 채도 }
  function generate(spec) {
    const dark = spec.mode === 'dark', dir = dark ? 1 : -1;
    const nh = spec.nh, nc = clamp(spec.nc, 0, dark ? 0.04 : 0.02);
    const ah = spec.ah, ac = clamp(spec.ac, 0, 0.17);
    const bg = dark ? oklch(0.19, nc, nh) : oklch(0.965, nc * 0.6, nh);
    const surface = dark ? oklch(0.225, nc, nh) : oklch(0.995, nc * 0.3, nh);
    const float = dark ? oklch(0.265, nc * 1.1, nh) : oklch(1, 0, nh);
    const worst = dark ? float : bg; // 글자가 놓일 가장 불리한 면
    const tn = Math.min(nc, 0.02);
    const t = {
      bg, surface, float,
      text: ensure(dark ? 0.93 : 0.27, tn, nh, worst, 7, dir),
      textDim: ensure(dark ? 0.77 : 0.42, tn, nh, worst, 5.5, dir),
      textFaint: ensure(dark ? 0.66 : 0.52, tn, nh, worst, 4.5, dir),
      accent: ensure(dark ? 0.72 : 0.52, ac, ah, worst, 4.5, dir),
      mode: spec.mode,
    };
    t.onAccent = contrast([0, 0, 0], t.accent) >= contrast([255, 255, 255], t.accent) ? [16, 17, 22] : [255, 255, 255];
    t.edge = dark ? 'rgba(255,255,255,0.07)' : 'rgba(20,24,40,0.08)';
    t.edgeStrong = dark ? 'rgba(255,255,255,0.13)' : 'rgba(20,24,40,0.16)';
    return t;
  }

  // 픽셀(Uint8ClampedArray RGBA, 여러 프레임을 이어 붙여도 됨) → 색 군집
  function analyze(pixels, k) {
    k = k || 6;
    const pts = [];
    for (let i = 0; i < pixels.length; i += 4) {
      if (pixels[i + 3] < 128) continue;
      pts.push(rgbToOklab(pixels[i], pixels[i + 1], pixels[i + 2]));
    }
    if (!pts.length) return null;
    // k-means++ (결정적: 가장 먼 점을 차례로 선택)
    const cent = [pts[Math.floor(pts.length / 2)].slice()];
    const d2 = (p, q) => (p[0] - q[0]) ** 2 + (p[1] - q[1]) ** 2 + (p[2] - q[2]) ** 2;
    while (cent.length < k) {
      let best = 0, bi = 0;
      for (let i = 0; i < pts.length; i++) {
        let m = Infinity; for (const c of cent) m = Math.min(m, d2(pts[i], c));
        if (m > best) { best = m; bi = i; }
      }
      if (best === 0) break;
      cent.push(pts[bi].slice());
    }
    const asg = new Int32Array(pts.length);
    for (let it = 0; it < 12; it++) {
      const sum = cent.map(() => [0, 0, 0, 0]);
      for (let i = 0; i < pts.length; i++) {
        let m = Infinity, mi = 0;
        for (let j = 0; j < cent.length; j++) { const d = d2(pts[i], cent[j]); if (d < m) { m = d; mi = j; } }
        asg[i] = mi; const s = sum[mi]; s[0] += pts[i][0]; s[1] += pts[i][1]; s[2] += pts[i][2]; s[3]++;
      }
      cent.forEach((c, j) => { const s = sum[j]; if (s[3]) { c[0] = s[0] / s[3]; c[1] = s[1] / s[3]; c[2] = s[2] / s[3]; } });
    }
    const count = new Array(cent.length).fill(0); for (let i = 0; i < pts.length; i++) count[asg[i]]++;
    const clusters = cent.map((c, j) => {
      const C = Math.hypot(c[1], c[2]), h = (Math.atan2(c[2], c[1]) * 180 / Math.PI + 360) % 360;
      return { L: c[0], C, h, share: count[j] / pts.length, rgb: oklch(c[0], C, h) };
    }).filter(c => c.share > 0).sort((a, b) => b.share - a.share);
    // 평균 밝기와 밝은/어두운 끝값(가독성 계산용)
    const Ls = pts.map(p => p[0]).sort((a, b) => a - b);
    const meanL = Ls.reduce((a, b) => a + b, 0) / Ls.length;
    const pick = q => Ls[Math.min(Ls.length - 1, Math.floor(q * Ls.length))];
    return { clusters, meanL, lowL: pick(0.08), highL: pick(0.92) };
  }

  // 분석 결과 → 테마 스펙. accentIndex로 사용자가 다른 대표색을 고를 수 있다
  function specFromMedia(a, opts) {
    opts = opts || {};
    const mode = opts.mode && opts.mode !== 'auto' ? opts.mode : (a.meanL > 0.62 ? 'light' : 'dark');
    const cl = a.clusters;
    // 바탕: 가장 넓은 면적의 색 / 강조: 면적과 채도를 함께 본 점수가 가장 높은 색
    const base = cl[0];
    const score = c => Math.sqrt(c.share) * (c.C + 0.015) * (c.C < 0.03 ? 0.2 : 1);
    let accent = cl.slice().sort((x, y) => score(y) - score(x))[0];
    if (opts.accentIndex != null && cl[opts.accentIndex]) accent = cl[opts.accentIndex];
    const grey = accent.C < 0.03;
    return { mode, nh: base.h, nc: base.C * 0.35, ah: grey ? base.h : accent.h, ac: grey ? 0.02 : Math.max(accent.C * 1.4, 0.12) };
  }

  // 배경 위 UI 면(바탕색, 불투명도 α)에서 글자 대비가 target 이상이 되는 최소 α
  function overlayAlpha(theme, a, target) {
    return alphaFor(theme, theme.mode === 'dark' ? a.highL : a.lowL, target, 0.35);
  }
  // 특정 영역의 가장 불리한 밝기(worstL) 위에서 글자 대비를 지키는 최소 불투명도
  function alphaFor(theme, worstL, target, min) {
    target = target || 4.5; min = min == null ? 0.3 : min;
    const worst = oklch(worstL, 0, 0);
    for (let al = min; al <= 0.96; al += 0.02) {
      const s = mix(theme.bg, worst, al);
      if (contrast(theme.textFaint, s) >= target && contrast(theme.text, s) >= 7) return Math.round(al * 100) / 100;
    }
    return 0.96;
  }
  // 픽셀 → 밝기 격자 (영역별 계산용). 여러 프레임이면 칸마다 가장 불리한 값을 남긴다
  function lumaGrid(pixels, w, h, frames) {
    frames = frames || 1;
    const lo = new Float32Array(w * h).fill(1), hi = new Float32Array(w * h).fill(0);
    for (let f = 0; f < frames; f++) for (let i = 0; i < w * h; i++) {
      const o = (f * w * h + i) * 4, L = rgbToOklab(pixels[o], pixels[o + 1], pixels[o + 2])[0];
      if (L < lo[i]) lo[i] = L; if (L > hi[i]) hi[i] = L;
    }
    return { w, h, lo, hi };
  }
  // 격자에서 사각형 영역(0~1 비율 좌표)의 가장 불리한 밝기 (어두운 테마: 밝은 쪽 92%, 밝은 테마: 어두운 쪽 8%)
  function regionWorst(grid, rect, mode) {
    const x0 = clamp(Math.floor(rect.x * grid.w), 0, grid.w - 1), x1 = clamp(Math.ceil((rect.x + rect.w) * grid.w), x0 + 1, grid.w);
    const y0 = clamp(Math.floor(rect.y * grid.h), 0, grid.h - 1), y1 = clamp(Math.ceil((rect.y + rect.h) * grid.h), y0 + 1, grid.h);
    const v = [];
    for (let y = y0; y < y1; y++) for (let x = x0; x < x1; x++) v.push(mode === 'dark' ? grid.hi[y * grid.w + x] : grid.lo[y * grid.w + x]);
    v.sort((a, b) => a - b);
    return mode === 'dark' ? v[Math.min(v.length - 1, Math.floor(v.length * 0.92))] : v[Math.floor(v.length * 0.08)];
  }

  root.EveTheme = { oklch, hex, parseHex, contrast, toLch, generate, analyze, specFromMedia, overlayAlpha, alphaFor, lumaGrid, regionWorst, mix };
})(typeof window !== 'undefined' ? window : globalThis);
