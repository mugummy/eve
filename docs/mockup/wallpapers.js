// Eve 기본 배경 그림 — 모두 코드로 직접 그린 원본 (저작권 걱정 없음).
// 실제 브라우저에서는 같은 장면을 고해상도 이미지로 만들어 함께 배포한다.
// draw(ctx, w, h): 어떤 크기로 그려도 같은 구도가 나오도록 비율 좌표만 쓴다.
(function (root) {
  'use strict';
  function rng(seed) { return function () { seed |= 0; seed = seed + 0x6D2B79F5 | 0; let t = Math.imul(seed ^ seed >>> 15, 1 | seed); t = t + Math.imul(t ^ t >>> 7, 61 | t) ^ t; return ((t ^ t >>> 14) >>> 0) / 4294967296; }; }
  function grad(g, w, h, stops, x0, y0, x1, y1) {
    const gr = g.createLinearGradient(x0 * w, y0 * h, x1 * w, y1 * h);
    stops.forEach(([p, c]) => gr.addColorStop(p, c)); g.fillStyle = gr; g.fillRect(0, 0, w, h);
  }
  function glow(g, x, y, r, c0, c1) {
    const gr = g.createRadialGradient(x, y, 0, x, y, r); gr.addColorStop(0, c0); gr.addColorStop(1, c1);
    g.fillStyle = gr; g.fillRect(x - r, y - r, r * 2, r * 2);
  }
  // 능선: base(높이 비율) 근처에서 출렁이는 산
  function ridge(g, w, h, R, base, amp, rough, color, stroke) {
    g.beginPath(); g.moveTo(0, h);
    let y = base, v = 0;
    for (let x = 0; x <= 1.0001; x += 0.01) {
      v += (R() - 0.5) * rough; v *= 0.86; y = base - amp * (0.5 + 0.5 * Math.sin(x * 6.3 + base * 20)) * 0.6 + v * amp;
      g.lineTo(x * w, y * h);
    }
    g.lineTo(w, h); g.closePath(); g.fillStyle = color; g.fill();
    if (stroke) { g.strokeStyle = stroke; g.lineWidth = Math.max(1, w / 900); g.stroke(); }
  }
  function mist(g, w, h, y, hh, a, color) {
    const gr = g.createLinearGradient(0, (y - hh) * h, 0, (y + hh) * h);
    gr.addColorStop(0, 'rgba(' + color + ',0)'); gr.addColorStop(0.5, 'rgba(' + color + ',' + a + ')'); gr.addColorStop(1, 'rgba(' + color + ',0)');
    g.fillStyle = gr; g.fillRect(0, (y - hh) * h, w, hh * 2 * h);
  }
  function stars(g, w, h, R, n, maxY) {
    for (let i = 0; i < n; i++) { g.fillStyle = 'rgba(255,255,255,' + (0.25 + R() * 0.7) + ')'; const s = Math.max(1, w / 1600 * (R() < 0.1 ? 2.2 : 1.2)); g.fillRect(R() * w, R() * h * maxY, s, s); }
  }

  const W = {
    // 먹: 달밤의 수묵 산. 흑백 대비와 푸른 달빛
    ink(g, w, h) {
      const R = rng(7);
      grad(g, w, h, [[0, '#05070D'], [0.55, '#0E1626'], [1, '#1A2436']], 0, 0, 0, 1);
      stars(g, w, h, R, 260, 0.55);
      glow(g, 0.74 * w, 0.24 * h, 0.34 * w, 'rgba(70,130,255,0.45)', 'rgba(70,130,255,0)');
      glow(g, 0.74 * w, 0.24 * h, 0.075 * w, '#F2F7FF', 'rgba(210,228,255,0)');
      g.fillStyle = '#EEF4FF'; g.beginPath(); g.arc(0.74 * w, 0.24 * h, 0.052 * w, 0, 7); g.fill();
      const layers = [[0.5, 0.16, '#C9D2E0', 'rgba(90,150,255,0.9)'], [0.6, 0.18, '#7D889C', 'rgba(90,150,255,0.6)'], [0.7, 0.16, '#3B4457', null], [0.8, 0.14, '#161C29', null], [0.9, 0.1, '#06080E', null]];
      layers.forEach(([b, a, c, s], i) => { ridge(g, w, h, R, b, a, 0.22, c, s); mist(g, w, h, b + 0.03, 0.05, 0.35 - i * 0.05, '200,215,240'); });
    },
    // 저녁: 노을빛 겹산
    dusk(g, w, h) {
      const R = rng(11);
      grad(g, w, h, [[0, '#1B1640'], [0.4, '#4D2A69'], [0.62, '#C8606B'], [0.78, '#F2A15F'], [1, '#F7CC86']], 0, 0, 0, 1);
      stars(g, w, h, R, 140, 0.35);
      glow(g, 0.64 * w, 0.72 * h, 0.4 * w, 'rgba(255,214,150,0.65)', 'rgba(255,214,150,0)');
      g.fillStyle = '#FFE6B0'; g.beginPath(); g.arc(0.64 * w, 0.72 * h, 0.045 * w, 0, 7); g.fill();
      [[0.66, 0.14, '#7B3E6E'], [0.74, 0.12, '#55305E'], [0.83, 0.1, '#33204A'], [0.92, 0.08, '#1A1230']].forEach(([b, a, c]) => ridge(g, w, h, R, b, a, 0.25, c));
    },
    // 새벽: 옅은 하늘과 구름 (밝은 테마)
    dawn(g, w, h) {
      const R = rng(5);
      grad(g, w, h, [[0, '#CFDDF3'], [0.5, '#EEDDE6'], [1, '#FBEADF']], 0, 0, 0, 1);
      glow(g, 0.3 * w, 0.78 * h, 0.5 * w, 'rgba(255,236,214,0.9)', 'rgba(255,236,214,0)');
      for (let i = 0; i < 26; i++) { const x = R() * w, y = (0.12 + R() * 0.45) * h, r = (0.04 + R() * 0.08) * w; glow(g, x, y, r, 'rgba(255,255,255,0.55)', 'rgba(255,255,255,0)'); }
      [[0.78, 0.08, '#C7CFE6'], [0.86, 0.07, '#B3BCDB'], [0.94, 0.05, '#9EA8CC']].forEach(([b, a, c]) => ridge(g, w, h, R, b, a, 0.3, c));
    },
    // 이끼: 안개 낀 침엽수림
    moss(g, w, h) {
      const R = rng(3);
      grad(g, w, h, [[0, '#D5E1D2'], [0.6, '#A8BFA6'], [1, '#5F7C64']], 0, 0, 0, 1);
      glow(g, 0.22 * w, 0.18 * h, 0.3 * w, 'rgba(255,250,225,0.7)', 'rgba(255,250,225,0)');
      const rows = [[0.62, '#8FA990', 0.06], [0.72, '#6C8A70', 0.08], [0.83, '#46644D', 0.1], [0.97, '#24382A', 0.13]];
      rows.forEach(([base, c, size], ri) => {
        g.fillStyle = c;
        for (let x = -0.03; x < 1.05; x += size * (0.45 + R() * 0.3)) {
          const th = size * (1.6 + R() * 1.4), tw = size * 0.55, bx = x * w, by = (base + R() * 0.02) * h;
          for (let k = 0; k < 4; k++) { const t = k / 4; g.beginPath(); g.moveTo(bx, by - th * h * (1 - t * 0.75) - 0); g.lineTo(bx - tw * w * (0.35 + t * 0.65), by - th * h * (0.25 - t * 0.25) * 1 + 0); g.lineTo(bx + tw * w * (0.35 + t * 0.65), by - th * h * (0.25 - t * 0.25)); g.fill(); }
          g.fillRect(bx - w * 0.002, by - th * h * 0.25, w * 0.004, th * h * 0.25 + 0.1 * h);
        }
        g.fillRect(0, (base + 0.01) * h, w, h);
        mist(g, w, h, base + 0.02, 0.05, 0.45 - ri * 0.08, '230,238,228');
      });
    },
    // 도시: 네온 야경과 물에 비친 불빛
    city(g, w, h) {
      const R = rng(21);
      grad(g, w, h, [[0, '#050818'], [0.45, '#141A45'], [0.7, '#33195A'], [1, '#0A0716']], 0, 0, 0, 1);
      stars(g, w, h, R, 90, 0.3);
      glow(g, 0.5 * w, 0.66 * h, 0.55 * w, 'rgba(255,70,160,0.28)', 'rgba(255,70,160,0)');
      const horizon = 0.7, neon = ['#FFD27A', '#5AD1FF', '#FF5FA2', '#B7F0FF'];
      const blds = [];
      for (let layer = 0; layer < 2; layer++) {
        for (let x = -0.02; x < 1.02;) {
          const bw = 0.025 + R() * 0.05, bh = (layer ? 0.12 : 0.22) + R() * (layer ? 0.22 : 0.3);
          blds.push([x, bw, bh, layer]); x += bw + R() * 0.006;
        }
      }
      blds.sort((a, b) => a[3] - b[3]);
      blds.forEach(([x, bw, bh, layer]) => {
        const top = horizon - bh * (layer ? 1 : 0.8);
        g.fillStyle = layer ? '#0B0E24' : '#1A1D3F'; g.fillRect(x * w, top * h, bw * w, (horizon - top) * h);
        const cs = 0.006, rs = 0.012;
        for (let wy = top + 0.015; wy < horizon - 0.01; wy += rs) for (let wx = x + 0.004; wx < x + bw - 0.004; wx += cs * 1.6) {
          if (R() < (layer ? 0.32 : 0.18)) { g.fillStyle = neon[Math.floor(R() * neon.length)]; g.globalAlpha = layer ? 0.9 : 0.5; g.fillRect(wx * w, wy * h, cs * w * 0.7, rs * h * 0.45); }
        }
        g.globalAlpha = 1;
      });
      grad2(g, w, h);
      function grad2(g, w, h) { const gr = g.createLinearGradient(0, horizon * h, 0, h); gr.addColorStop(0, '#0C0B24'); gr.addColorStop(1, '#03030A'); g.fillStyle = gr; g.fillRect(0, horizon * h, w, h); }
      for (let i = 0; i < 260; i++) { const x = R(), y = horizon + R() * 0.3; g.fillStyle = neon[Math.floor(R() * neon.length)]; g.globalAlpha = 0.15 + R() * 0.35 * (1 - (y - horizon) / 0.3); g.fillRect(x * w, y * h, (0.004 + R() * 0.02) * w, Math.max(1, h / 700)); }
      g.globalAlpha = 1;
    },
    // 종이: 차분한 도형 구성 (밝은 테마)
    paper(g, w, h) {
      const R = rng(9);
      grad(g, w, h, [[0, '#EEF0F3'], [1, '#E3E6EB']], 0, 0, 1, 1);
      for (let i = 0; i < 1800; i++) { g.fillStyle = 'rgba(60,70,90,' + (R() * 0.05) + ')'; g.fillRect(R() * w, R() * h, 1, 1); }
      const s = Math.min(w, h);
      g.fillStyle = '#2F4A7A'; g.beginPath(); g.arc(0.7 * w, 0.42 * h, 0.26 * s, 0, 7); g.fill();
      g.fillStyle = '#A9BFA8'; g.beginPath(); g.arc(0.82 * w, 0.68 * h, 0.2 * s, 0, 7); g.fill();
      g.fillStyle = '#D9B45A'; g.fillRect(0.12 * w, 0.62 * h, 0.22 * w, 0.06 * h);
      g.strokeStyle = '#2F4A7A'; g.lineWidth = Math.max(1, s / 260); g.beginPath(); g.moveTo(0.08 * w, 0.3 * h); g.lineTo(0.5 * w, 0.3 * h); g.stroke();
      g.fillStyle = 'rgba(47,74,122,0.12)'; g.beginPath(); g.arc(0.18 * w, 0.2 * h, 0.09 * s, 0, 7); g.fill();
    },
  };

  root.EveWallpapers = {
    list: [
      { id: 'ink', name: '먹' }, { id: 'dusk', name: '저녁' }, { id: 'city', name: '도시' },
      { id: 'moss', name: '이끼' }, { id: 'dawn', name: '새벽' }, { id: 'paper', name: '종이' }],
    draw(id, ctx, w, h) { (W[id] || W.ink)(ctx, w, h); },
    // 색 하나로 만든 부드러운 배경 ("내 색" 테마)
    fromColor(ctx, w, h, hexColor, dark) {
      const base = dark ? '#0B0D14' : '#F1F3F7';
      ctx.fillStyle = base; ctx.fillRect(0, 0, w, h);
      glow(ctx, 0.25 * w, 0.3 * h, 0.7 * w, hexColor + (dark ? 'AA' : '88'), hexColor + '00');
      glow(ctx, 0.85 * w, 0.85 * h, 0.6 * w, hexColor + (dark ? '66' : '55'), hexColor + '00');
    },
  };
})(typeof window !== 'undefined' ? window : globalThis);
