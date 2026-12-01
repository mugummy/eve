// Eve 대시보드 — 새 탭에서 위젯을 추가·이동·크기 조절·꾸미기
// 격자: 12열 × 8행. 위젯 = { id, type, x, y, w, h, style: 'glass'|'solid'|'clear', opt: {...} }
(function (root) {
  'use strict';
  const COLS = 12, ROWS = 8, GAP = 12, KEY = 'eve-dash1';
  const RM = () => root.matchMedia && root.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const EASE = 'cubic-bezier(.23,1,.32,1)', SPRING = 'cubic-bezier(.34,1.4,.64,1)';
  const esc = s => String(s).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const FAV_COLORS = ['#E5484D', '#D9473B', '#24292F', '#3A3A3A', '#A259FF', '#1DB954', '#03C75A', '#3B82F6', '#F59E0B', '#0EA5E9', '#EC4899', '#14B8A6'];
  const DEFAULT_FAVS = [['YouTube', '#E5484D'], ['Gmail', '#D9473B'], ['GitHub', '#24292F'], ['Notion', '#3A3A3A'], ['Figma', '#A259FF'], ['Spotify', '#1DB954'], ['네이버', '#03C75A'], ['지도', '#3B82F6'], ['날씨', '#F59E0B']];

  // 위젯 종류: 이름, 설명, 아이콘, 크기 [기본, 최소, 최대] (열×행), 종류별 옵션
  const TYPES = {
    search: { name: '검색', desc: '인사말과 검색창. 누르면 커맨드 팔레트가 열립니다', icon: 'search', size: [[7, 2], [4, 1], [12, 2]], opts: [['greet', 'switch', '인사말 표시'], ['name', 'text', '부를 이름']] },
    date: { name: '날짜', desc: '요일, 날짜, 시각', icon: 'calendar', size: [[3, 2], [2, 2], [4, 3]], opts: [['time', 'switch', '시각 표시']] },
    clock: { name: '시계', desc: '디지털 또는 아날로그 시계', icon: 'clock', size: [[3, 2], [2, 2], [4, 4]], opts: [['face', 'seg', '표시 방식', [['digital', '디지털'], ['analog', '아날로그']]], ['sec', 'switch', '초 표시']] },
    fav: { name: '즐겨찾기', desc: '자주 가는 사이트 바로가기', icon: 'star', size: [[3, 3], [3, 2], [6, 4]], opts: [['favs', 'favs', '사이트']] },
    notes: { name: '메모', desc: '간단한 메모. 자동 저장됩니다', icon: 'note', size: [[3, 3], [2, 2], [6, 6]], opts: [] },
    todo: { name: '할 일', desc: '체크리스트. 자동 저장됩니다', icon: 'check', size: [[3, 3], [3, 2], [6, 6]], opts: [['hideDone', 'switch', '끝난 일 숨기기']] },
    calendar: { name: '달력', desc: '이번 달 달력', icon: 'calendar', size: [[3, 3], [3, 3], [4, 4]], opts: [['monday', 'switch', '월요일부터 시작']] },
    timer: { name: '타이머', desc: '집중 시간을 재는 타이머', icon: 'timer', size: [[2, 2], [2, 2], [3, 3]], opts: [['mins', 'seg', '시간', [['5', '5분'], ['25', '25분'], ['50', '50분']]]] },
    memory: { name: '메모리', desc: 'Eve와 탭별 메모리 사용량', icon: 'chip', size: [[3, 2], [3, 2], [4, 4]], opts: [] },
    recent: { name: '이어 보기', desc: '열려 있는 탭과 잠든 탭 목록', icon: 'history', size: [[4, 3], [3, 2], [6, 5]], opts: [] },
    photo: { name: '사진', desc: '좋아하는 사진 한 장', icon: 'photo', size: [[3, 3], [2, 2], [8, 6]], opts: [['fit', 'seg', '맞춤', [['cover', '채우기'], ['contain', '전체 보기']]], ['pick', 'photo', '사진']] },
    weather: { name: '날씨', desc: '현재 날씨 (시안에서는 예시 데이터)', icon: 'cloud', size: [[3, 2], [2, 2], [4, 3]], opts: [['unit', 'seg', '단위', [['c', '°C'], ['f', '°F']]]] },
  };
  const DEFAULT_OPT = { search: { greet: true, name: '' }, date: { time: true }, clock: { face: 'digital', sec: false }, fav: { favs: DEFAULT_FAVS }, notes: { text: '' }, todo: { items: [], hideDone: false }, calendar: { monday: false }, timer: { mins: '25' }, memory: {}, recent: {}, photo: { fit: 'cover', src: '' }, weather: { unit: 'c' } };
  const DEFAULT_LAYOUT = () => [
    { id: 'w1', type: 'date', x: 0, y: 0, w: 3, h: 2, style: 'glass', opt: { time: true } },
    { id: 'w2', type: 'search', x: 0, y: 6, w: 7, h: 2, style: 'glass', opt: { greet: true, name: '' } },
    { id: 'w3', type: 'fav', x: 9, y: 5, w: 3, h: 3, style: 'glass', opt: { favs: DEFAULT_FAVS.map(f => f.slice()) } },
  ];

  function init(h) {
    // h: { dash, tools, gallery, win, icons(root), onLayout(), contrastAt(el), openPalette(), tabs(), openTab(i), sleepAll(), memTotal() }
    let layout, editing = false, timers = {}, ticker = null, pop = null, seq = 1;
    try { layout = JSON.parse(localStorage.getItem(KEY) || 'null'); } catch (e) { layout = null; }
    if (!Array.isArray(layout) || !layout.every(w => TYPES[w.type])) layout = DEFAULT_LAYOUT();
    layout.forEach(w => { w.opt = Object.assign({}, DEFAULT_OPT[w.type], w.opt); const n = +String(w.id).replace(/\D/g, ''); if (n >= seq) seq = n + 1; });
    const save = () => { try { localStorage.setItem(KEY, JSON.stringify(layout)); } catch (e) { /* 저장소를 못 쓰면 이번 세션에만 유지 */ } };
    const byId = id => layout.find(w => w.id === id);
    const overlaps = (a, b) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
    const fits = (r, ignore) => r.x >= 0 && r.y >= 0 && r.x + r.w <= COLS && r.y + r.h <= ROWS && !layout.some(o => o.id !== ignore && overlaps(r, o));
    function findFree(w, hh) { for (let y = 0; y <= ROWS - hh; y++) for (let x = 0; x <= COLS - w; x++) if (fits({ x, y, w, h: hh })) return { x, y }; return null; }
    function metrics() { const r = h.dash.getBoundingClientRect(); return { r, cw: (r.width - GAP * (COLS - 1)) / COLS, ch: (r.height - GAP * (ROWS - 1)) / ROWS }; }

    /* ---------- 위젯 내용 ---------- */
    const pad2 = n => String(n).padStart(2, '0');
    const DAYS = ['일', '월', '화', '수', '목', '금', '토'];
    function digital(d, sec) { return pad2(d.getHours()) + (sec ? ':' : '<span class="colon">:</span>') + pad2(d.getMinutes()) + (sec ? `<small>:${pad2(d.getSeconds())}</small>` : ''); }
    function greeting(name) { const hr = new Date().getHours(); const g = hr >= 5 && hr < 12 ? '좋은 아침이에요' : hr >= 12 && hr < 18 ? '좋은 오후예요' : '좋은 저녁이에요'; return name ? `${g}, ${esc(name)}님` : g; }
    function body(w) {
      const o = w.opt, d = new Date();
      switch (w.type) {
        case 'search': return `<div class="wb-search">${o.greet && w.h > 1 ? `<div class="greet"><b>${greeting(o.name)}</b></div>` : ''}<button class="sbox" data-act="palette"><span class="ic" data-icon="search"></span><span class="grow">검색하거나 주소를 입력하세요</span><kbd>⌘K</kbd></button></div>`;
        case 'date': return `<div class="wb-date"><div class="wd">${DAYS[d.getDay()]}요일</div><div class="dd" style="font-size:${Math.min(w.h * 26, w.w * 22)}px">${d.getDate()}</div><div class="mm">${d.getMonth() + 1}월${o.time ? ` · <span data-live="hm">${pad2(d.getHours())}:${pad2(d.getMinutes())}</span>` : ''}</div></div>`;
        case 'clock': {
          if (o.face === 'analog') {
            const ticks = Array.from({ length: 12 }, (_, i) => `<line x1="50" y1="${i % 3 ? 8 : 6}" x2="50" y2="${i % 3 ? 12 : 15}" transform="rotate(${i * 30} 50 50)"/>`).join('');
            const sd = d.getHours() * 3600 + d.getMinutes() * 60 + d.getSeconds();
            return `<div class="wb-clock analog"><svg viewBox="0 0 100 100" aria-label="아날로그 시계" role="img"><circle cx="50" cy="50" r="46" class="face"/>${ticks}<line class="hh" x1="50" y1="50" x2="50" y2="28" data-live="hh" style="transform:rotate(${sd / 120}deg)"/><line class="mh" x1="50" y1="50" x2="50" y2="16" data-live="mh" style="transform:rotate(${sd / 10}deg)"/>${o.sec ? `<line class="sh" x1="50" y1="56" x2="50" y2="12" data-live="sh" style="transform:rotate(${sd * 6}deg)"/>` : ''}<circle cx="50" cy="50" r="2.5" class="hub"/></svg></div>`;
          }
          return `<div class="wb-clock digital"><div class="t" data-live="clock" style="font-size:${Math.min(w.h * 30, w.w * 18)}px">${digital(d, o.sec)}</div><div class="sub">${d.getMonth() + 1}월 ${d.getDate()}일 ${DAYS[d.getDay()]}요일</div></div>`;
        }
        case 'fav': return `<div class="wb-fav"><h3>즐겨찾기</h3><div class="favs2">${o.favs.map(([n, c]) => `<button class="fav" style="background:${c}" aria-label="${esc(n)}" title="${esc(n)}">${esc([...n][0].toUpperCase())}</button>`).join('')}</div></div>`;
        case 'notes': return `<div class="wb-notes"><h3>메모</h3><textarea data-notes aria-label="메모" placeholder="메모를 적어 두세요">${esc(o.text || '')}</textarea></div>`;
        case 'todo': {
          const items = o.items.filter(it => !(o.hideDone && it.done));
          return `<div class="wb-todo"><h3>할 일 <span class="cnt">${o.items.filter(i => !i.done).length}</span></h3><ul>${items.map(it => `<li class="${it.done ? 'done' : ''}"><button class="chk" role="checkbox" aria-checked="${it.done}" data-todo="${it.id}" aria-label="${esc(it.t)}"></button><span>${esc(it.t)}</span><button class="del" data-tdel="${it.id}" aria-label="삭제">×</button></li>`).join('') || '<li class="emptyli">할 일이 없습니다. 아래에 적어 보세요</li>'}</ul><form data-tadd><input class="tin" placeholder="할 일 추가" aria-label="할 일 추가" maxlength="80"></form></div>`;
        }
        case 'calendar': {
          const y = d.getFullYear(), m = d.getMonth(), first = new Date(y, m, 1).getDay(), days = new Date(y, m + 1, 0).getDate();
          const off = o.monday ? (first + 6) % 7 : first, names = o.monday ? ['월', '화', '수', '목', '금', '토', '일'] : DAYS;
          let cells = names.map(n => `<span class="dn">${n}</span>`).join('') + '<span></span>'.repeat(off);
          for (let i = 1; i <= days; i++) cells += `<span class="${i === d.getDate() ? 'today' : ''}">${i}</span>`;
          return `<div class="wb-cal"><h3>${y}년 ${m + 1}월</h3><div class="cgrid">${cells}</div></div>`;
        }
        case 'timer': {
          const t = timers[w.id] || { left: +o.mins * 60, run: false };
          return `<div class="wb-timer"><div class="tt" data-live="timer">${pad2(Math.floor(t.left / 60))}:${pad2(t.left % 60)}</div><div class="tbar"><i style="width:${100 - t.left / (+o.mins * 60) * 100}%"></i></div><div class="tbtns"><button class="mini-btn primary" data-timer="toggle">${t.run ? '일시정지' : t.left === 0 ? '끝' : '시작'}</button><button class="mini-btn" data-timer="reset">처음부터</button></div></div>`;
        }
        case 'memory': {
          const tabs = h.tabs();
          return `<div class="wb-mem"><h3>메모리</h3><div class="big">${h.memTotal()}</div><ul>${tabs.map(t => `<li><span class="lamp ${t.s}"></span><span class="n">${esc(t.t)}</span><span class="v">${t.m}</span></li>`).join('')}</ul><button class="mini-btn" data-act="sleep">안 쓰는 탭 재우기</button></div>`;
        }
        case 'recent': {
          const label = { '': '보는 중', bg: '백그라운드', frozen: '동결', asleep: '수면' };
          return `<div class="wb-recent"><h3>이어 보기</h3><ul>${h.tabs().map((t, i) => `<li><button data-open-tab="${i}"><span class="lamp ${t.s}"></span><span class="n">${esc(t.t)}</span><span class="v">${label[t.s] || ''}</span></button></li>`).join('')}</ul></div>`;
        }
        case 'photo': return o.src ? `<img class="wb-photo" src="${o.src}" alt="" style="object-fit:${o.fit}">` : `<div class="wb-photo-empty"><label class="mini-btn" for="pf-${w.id}">사진 고르기</label><input type="file" accept="image/*" id="pf-${w.id}" data-photo hidden><small>사진은 이 기기에만 저장됩니다</small></div>`;
        case 'weather': {
          const tc = v => o.unit === 'f' ? Math.round(v * 9 / 5 + 32) + '°' : v + '°';
          return `<div class="wb-weather"><div class="row1"><span class="ic big" data-icon="sun"></span><span class="temp">${tc(3)}</span></div><div class="place">서울 · 맑음</div><div class="hilo">최고 ${tc(7)} · 최저 ${tc(-2)}</div><span class="sample">예시 데이터</span></div>`;
        }
      }
      return '';
    }

    /* ---------- 그리기 ---------- */
    function render(anim) {
      const cells = editing ? Array.from({ length: COLS * ROWS }, (_, i) => `<div class="cg" style="grid-column:${i % COLS + 1};grid-row:${Math.floor(i / COLS) + 1};--r:${Math.floor(i / COLS) + (i % COLS) * 0.35}"></div>`).join('') : '';
      h.dash.innerHTML = cells + layout.map(w => `<section class="widget ${w.style === 'glass' ? 'glass' : w.style === 'solid' ? 'wsolid' : 'wclear'}" data-wid="${w.id}" data-type="${w.type}" style="grid-column:${w.x + 1}/span ${w.w};grid-row:${w.y + 1}/span ${w.h}" aria-label="${TYPES[w.type].name} 위젯"${editing ? ' tabindex="0" aria-describedby="dash-help"' : ''}>
        <div class="wbody">${body(w)}</div>
        <div class="wctl"><button data-wopt="${w.id}" aria-label="${TYPES[w.type].name} 꾸미기" data-icon="more"></button><button data-wdel="${w.id}" aria-label="${TYPES[w.type].name} 삭제" data-icon="trash"></button></div>
        <div class="rz" data-rz="${w.id}" aria-hidden="true"></div></section>`).join('');
      h.dash.classList.toggle('editing', editing);
      h.icons(h.dash);
      fitFavs();
      renderTools();
      updateLive();
      ensureTicker();
      h.onLayout();
      if (anim && !RM()) animate(anim);
      layout.filter(w => w.style === 'clear').forEach(w => { const el = h.dash.querySelector(`[data-wid="${w.id}"]`); const c = h.contrastAt(el); el.classList.toggle('lowc', c < 4.5); });
    }
    // 즐겨찾기 아이콘: 위젯 크기 안에 모두 들어가는 가장 큰 크기와 열 수를 계산 (최대 52px)
    function fitFavs() {
      h.dash.querySelectorAll('.favs2').forEach(el => {
        const n = el.children.length; if (!n) return;
        const W = el.clientWidth, H = el.clientHeight, g = 10; let best = { s: 0, c: 1 };
        for (let c = 1; c <= n; c++) { const r = Math.ceil(n / c), sz = Math.min((W - (c - 1) * g) / c, (H - (r - 1) * g) / r); if (sz > best.s) best = { s: sz, c }; }
        const sz = Math.max(24, Math.min(52, Math.floor(best.s)));
        el.style.gridTemplateColumns = `repeat(${best.c},${sz}px)`; el.style.gridAutoRows = sz + 'px';
        el.querySelectorAll('.fav').forEach(f => { f.style.fontSize = Math.round(sz * 0.34) + 'px'; f.style.borderRadius = Math.round(sz * 0.25) + 'px'; });
      });
    }
    // 등장: 하나씩 차례로 / 추가: 살짝 튀어나옴 / 끌어놓기: 놓은 자리에서 칸으로 미끄러져 들어감
    function animate(a) {
      const els = [...h.dash.querySelectorAll('.widget')];
      if (a.enter) els.forEach((el, i) => el.animate([{ opacity: 0, transform: 'translateY(10px) scale(.985)' }, { opacity: 1, transform: 'none' }], { duration: 340, delay: i * 45, easing: EASE, fill: 'backwards' }));
      if (a.pop) { const el = h.dash.querySelector(`[data-wid="${a.pop}"]`); if (el) el.animate([{ opacity: 0, transform: 'scale(.9)' }, { opacity: 1, transform: 'scale(1)' }], { duration: 260, easing: SPRING }); }
      if (a.flip) {
        const el = h.dash.querySelector(`[data-wid="${a.flip.id}"]`); if (!el) return;
        const o = a.flip.rect, n = el.getBoundingClientRect(); if (!n.width || !n.height) return;
        el.animate([{ transformOrigin: '0 0', transform: `translate(${o.left - n.left}px,${o.top - n.top}px) scale(${o.width / n.width},${o.height / n.height})` }, { transformOrigin: '0 0', transform: 'none' }], { duration: 260, easing: EASE });
      }
    }
    function renderTools() {
      h.tools.innerHTML = editing
        ? `<button class="tbtn glass" data-dash="add"><span class="ic" data-icon="plus"></span>위젯 추가</button><button class="tbtn glass" data-dash="reset">기본 배치로</button><button class="tbtn glass primary" data-dash="done">완료</button>`
        : `<button class="tbtn glass icon-only" data-dash="edit" aria-label="대시보드 편집" title="대시보드 편집"><span class="ic" data-icon="edit"></span></button>`;
      h.icons(h.tools);
    }
    function updateLive() {
      const d = new Date();
      h.dash.querySelectorAll('[data-live]').forEach(el => {
        const k = el.dataset.live, wEl = el.closest('[data-wid]'), w = wEl && byId(wEl.dataset.wid);
        if (k === 'hm') el.textContent = pad2(d.getHours()) + ':' + pad2(d.getMinutes());
        else if (k === 'clock') el.innerHTML = digital(d, w && w.opt.sec);
        else if (k === 'hh' || k === 'mh' || k === 'sh') { const sd = d.getHours() * 3600 + d.getMinutes() * 60 + d.getSeconds(); el.style.transform = `rotate(${k === 'hh' ? sd / 120 : k === 'mh' ? sd / 10 : sd * 6}deg)`; }
        else if (k === 'timer' && w) { const t = timers[w.id] || { left: +w.opt.mins * 60 }; el.textContent = pad2(Math.floor(t.left / 60)) + ':' + pad2(t.left % 60); const bar = wEl.querySelector('.tbar i'); if (bar) bar.style.width = (100 - t.left / (+w.opt.mins * 60) * 100) + '%'; }
      });
    }
    // 1초 갱신은 시계(초)·아날로그·타이머가 있을 때만 돈다. 없으면 30초마다
    function ensureTicker() {
      clearInterval(ticker);
      const fast = layout.some(w => (w.type === 'clock' && (w.opt.sec || w.opt.face === 'analog')) || (w.type === 'timer' && timers[w.id] && timers[w.id].run));
      ticker = setInterval(() => {
        Object.keys(timers).forEach(id => { const t = timers[id]; if (t.run) { t.left = Math.max(0, t.left - 1); if (t.left === 0) { t.run = false; render(); } } });
        updateLive();
      }, fast ? 1000 : 30000);
    }

    /* ---------- 편집: 이동·크기 조절 ---------- */
    let drag = null;
    h.dash.addEventListener('pointerdown', e => {
      if (!editing || e.button !== 0) return;
      const rz = e.target.closest('[data-rz]'), wEl = e.target.closest('[data-wid]');
      if (!wEl || e.target.closest('.wctl')) return;
      const w = byId(wEl.dataset.wid), m = metrics();
      drag = { w, el: wEl, mode: rz ? 'resize' : 'move', sx: e.clientX, sy: e.clientY, ox: w.x, oy: w.y, ow: w.w, oh: w.h, m, next: { x: w.x, y: w.y, w: w.w, h: w.h } };
      const ghost = document.createElement('div'); ghost.className = 'ghost'; ghost.style.gridColumn = `${w.x + 1}/span ${w.w}`; ghost.style.gridRow = `${w.y + 1}/span ${w.h}`;
      h.dash.appendChild(ghost); drag.ghost = ghost; wEl.classList.add('dragging'); wEl.setPointerCapture(e.pointerId); e.preventDefault();
    });
    h.dash.addEventListener('pointermove', e => {
      if (!drag) return;
      const { m, w } = drag, dx = e.clientX - drag.sx, dy = e.clientY - drag.sy, sx = m.cw + GAP, sy = m.ch + GAP, sz = TYPES[w.type].size;
      let n;
      if (drag.mode === 'move') {
        drag.el.style.transform = `translate(${dx}px,${dy}px) scale(1.02)`;
        n = { x: Math.max(0, Math.min(COLS - w.w, drag.ox + Math.round(dx / sx))), y: Math.max(0, Math.min(ROWS - w.h, drag.oy + Math.round(dy / sy))), w: w.w, h: w.h };
      } else {
        n = { x: w.x, y: w.y, w: Math.max(sz[1][0], Math.min(sz[2][0], COLS - w.x, drag.ow + Math.round(dx / sx))), h: Math.max(sz[1][1], Math.min(sz[2][1], ROWS - w.y, drag.oh + Math.round(dy / sy))) };
        drag.el.style.gridColumn = `${n.x + 1}/span ${n.w}`; drag.el.style.gridRow = `${n.y + 1}/span ${n.h}`;
      }
      drag.next = n; drag.ok = fits(n, w.id);
      drag.ghost.style.gridColumn = `${n.x + 1}/span ${n.w}`; drag.ghost.style.gridRow = `${n.y + 1}/span ${n.h}`; drag.ghost.classList.toggle('bad', !drag.ok);
    });
    function endDrag() {
      if (!drag) return;
      const { w, next, ok, el } = drag; drag = null;
      const rect = el.getBoundingClientRect();
      if (ok) { Object.assign(w, next); save(); }
      render({ flip: { id: w.id, rect } });
    }
    h.dash.addEventListener('pointerup', endDrag);
    h.dash.addEventListener('pointercancel', endDrag);
    // 키보드: 방향키 = 이동, Shift+방향키 = 크기, Delete = 삭제
    h.dash.addEventListener('keydown', e => {
      if (!editing) return; const wEl = e.target.closest('[data-wid]'); if (!wEl || e.target !== wEl) return;
      const w = byId(wEl.dataset.wid), sz = TYPES[w.type].size, dir = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
      if (e.key === 'Delete' || e.key === 'Backspace') { remove(w.id); e.preventDefault(); return; }
      if (!dir) return; e.preventDefault();
      const n = e.shiftKey ? { x: w.x, y: w.y, w: Math.max(sz[1][0], Math.min(sz[2][0], w.w + dir[0])), h: Math.max(sz[1][1], Math.min(sz[2][1], w.h + dir[1])) } : { x: w.x + dir[0], y: w.y + dir[1], w: w.w, h: w.h };
      if (fits(n, w.id)) { Object.assign(w, n); save(); render(); const el = h.dash.querySelector(`[data-wid="${w.id}"]`); if (el) el.focus(); }
    });

    /* ---------- 추가·삭제·초기화 ---------- */
    function add(type) {
      const [dw, dh] = TYPES[type].size[0], [mw, mh] = TYPES[type].size[1];
      let spot = findFree(dw, dh), w = dw, hh = dh;
      if (!spot) { spot = findFree(mw, mh); w = mw; hh = mh; }
      if (!spot) return false;
      const nid = 'w' + (seq++);
      layout.push({ id: nid, type, x: spot.x, y: spot.y, w, h: hh, style: 'glass', opt: JSON.parse(JSON.stringify(DEFAULT_OPT[type])) });
      save(); render({ pop: nid }); return true;
    }
    function remove(id) {
      closePop();
      const go = () => { layout = layout.filter(w => w.id !== id); delete timers[id]; save(); render(); };
      const el = h.dash.querySelector(`[data-wid="${id}"]`);
      if (!el || RM()) { go(); return; }
      el.style.pointerEvents = 'none';
      el.animate([{ opacity: 1, transform: 'scale(1)' }, { opacity: 0, transform: 'scale(.9)' }], { duration: 170, easing: 'ease-in', fill: 'forwards' }).onfinish = go;
    }
    function reset() { closePop(); layout = DEFAULT_LAYOUT(); timers = {}; save(); render({ enter: true }); }

    /* ---------- 위젯 갤러리 ---------- */
    function openGallery() {
      closePop();
      h.gallery.innerHTML = `<div class="dhead"><h3>위젯 추가</h3><button class="ibtn" data-gal="close" aria-label="닫기" data-icon="close"></button></div>
        <div class="dbody"><p class="galhint">누르면 빈 자리에 추가됩니다. 추가한 뒤 끌어서 옮기고, 오른쪽 아래 모서리를 끌어 크기를 바꾸세요.</p><div class="galgrid">${Object.entries(TYPES).map(([k, t], i) => `<button class="galcard" data-gal-add="${k}" style="--i:${i}"><span class="gi" data-icon="${t.icon}"></span><b>${t.name}</b><small>${t.desc}</small><em>${t.size[0][0]}×${t.size[0][1]}</em></button>`).join('')}</div><div class="msg" id="galmsg" role="status"></div></div>`;
      h.icons(h.gallery); h.gallery.classList.add('open'); h.gallery.setAttribute('aria-hidden', 'false');
    }
    function closeGallery() { h.gallery.classList.remove('open'); h.gallery.setAttribute('aria-hidden', 'true'); }
    h.gallery.addEventListener('click', e => {
      if (e.target.closest('[data-gal="close"]')) { closeGallery(); return; }
      const a = e.target.closest('[data-gal-add]'); if (!a) return;
      const ok = add(a.dataset.galAdd), msg = h.gallery.querySelector('#galmsg');
      if (msg) msg.textContent = ok ? `${TYPES[a.dataset.galAdd].name} 위젯을 추가했습니다.` : '빈 자리가 없습니다. 다른 위젯을 줄이거나 지운 뒤 다시 추가하세요.';
    });

    /* ---------- 위젯 꾸미기 팝오버 ---------- */
    function closePop() { if (pop) { pop.remove(); pop = null; } }
    function openPop(id, anim = true) {
      closePop();
      const w = byId(id), t = TYPES[w.type], el = h.dash.querySelector(`[data-wid="${id}"]`), wr = h.win.getBoundingClientRect(), r = el.getBoundingClientRect();
      const sizeNow = t.size.findIndex(s => s[0] === w.w && s[1] === w.h);
      const seg = (key, opts, cur) => `<div class="mseg" role="group">${opts.map(([v, l]) => `<button data-po="${key}" data-v="${v}" aria-pressed="${String(v) === String(cur)}">${l}</button>`).join('')}</div>`;
      const rows = [
        `<div class="prow2"><span>크기</span>${seg('size', [['1', '작게'], ['0', '보통'], ['2', '크게']], sizeNow)}</div>`,
        `<div class="prow2"><span>카드 재질</span>${seg('style', [['glass', '유리'], ['solid', '단색'], ['clear', '투명']], w.style)}</div>`,
        el.classList.contains('lowc') ? '<p class="warn">이 위치에서는 글자가 배경에 묻혀 잘 안 보일 수 있습니다. 유리나 단색을 권합니다.</p>' : '',
      ];
      t.opts.forEach(([k, kind, label, opts]) => {
        if (kind === 'switch') rows.push(`<div class="prow2"><span id="po-${k}">${label}</span><button class="switch" role="switch" aria-checked="${!!w.opt[k]}" aria-labelledby="po-${k}" data-po="${k}" data-v="toggle"></button></div>`);
        else if (kind === 'seg') rows.push(`<div class="prow2"><span>${label}</span>${seg(k, opts, w.opt[k])}</div>`);
        else if (kind === 'text') rows.push(`<label class="prow2"><span>${label}</span><input class="tin" data-po-text="${k}" value="${esc(w.opt[k] || '')}" maxlength="12" placeholder="없음"></label>`);
        else if (kind === 'favs') rows.push(`<div class="pfav"><span>${label}</span><ul>${w.opt.favs.map(([n, c], i) => `<li><i style="background:${c}"></i>${esc(n)}<button data-fdel="${i}" aria-label="${esc(n)} 빼기">×</button></li>`).join('')}</ul><form data-fadd class="row" style="flex-wrap:nowrap"><input class="tin" placeholder="사이트 이름" aria-label="추가할 사이트 이름" maxlength="16"><button class="mini-btn">추가</button></form></div>`);
        else if (kind === 'photo' && w.opt.src) rows.push(`<div class="prow2"><span>${label}</span><button class="mini-btn" data-po="photo" data-v="clear">사진 빼기</button></div>`);
      });
      rows.push(`<button class="mini-btn danger" data-wdel="${id}">위젯 삭제</button>`);
      pop = document.createElement('div'); pop.className = 'wpop'; pop.setAttribute('role', 'dialog'); pop.setAttribute('aria-label', `${t.name} 꾸미기`);
      pop.innerHTML = `<h4>${t.name}</h4>${rows.join('')}`;
      h.win.appendChild(pop);
      const pw = 268, left = r.right - wr.left + 8 + pw > wr.width ? r.left - wr.left - 8 - pw : r.right - wr.left + 8;
      pop.style.left = Math.max(8, left) + 'px';
      pop.style.top = Math.max(8, Math.min(r.top - wr.top, wr.height - pop.offsetHeight - 8)) + 'px';
      if (anim && !RM()) { pop.style.transformOrigin = left > r.left - wr.left ? 'left top' : 'right top'; pop.animate([{ opacity: 0, transform: 'scale(.95)' }, { opacity: 1, transform: 'none' }], { duration: 170, easing: EASE }); }
      pop.dataset.for = id;
      pop.addEventListener('click', onPopClick); pop.addEventListener('submit', onPopSubmit); pop.addEventListener('input', onPopInput);
      const first = pop.querySelector('button'); if (first) first.focus();
    }
    function onPopClick(e) {
      const w = byId(pop.dataset.for); if (!w) return;
      const del = e.target.closest('[data-wdel]'); if (del) { remove(w.id); return; }
      const fd = e.target.closest('[data-fdel]'); if (fd) { w.opt.favs.splice(+fd.dataset.fdel, 1); save(); render(); openPop(w.id, false); return; }
      const b = e.target.closest('[data-po]'); if (!b) return;
      const k = b.dataset.po, v = b.dataset.v, t = TYPES[w.type];
      if (k === 'size') { const s = t.size[+v], n = { x: Math.min(w.x, COLS - s[0]), y: Math.min(w.y, ROWS - s[1]), w: s[0], h: s[1] }; if (!fits(n, w.id)) { flash('그 크기로 바꿀 자리가 없습니다. 주변 위젯을 옮겨 주세요.'); return; } Object.assign(w, n); }
      else if (k === 'style') w.style = v;
      else if (k === 'photo') w.opt.src = '';
      else if (v === 'toggle') w.opt[k] = !w.opt[k];
      else { w.opt[k] = v; if (k === 'mins') delete timers[w.id]; }
      save(); render(); openPop(w.id, false);
    }
    function flash(text) { if (!pop) return; let p = pop.querySelector('.warn.tmp'); if (!p) { p = document.createElement('p'); p.className = 'warn tmp'; pop.appendChild(p); } p.textContent = text; }
    function onPopSubmit(e) {
      e.preventDefault(); const w = byId(pop.dataset.for), inp = e.target.querySelector('input'), name = inp.value.trim();
      if (!name) return; if (w.opt.favs.length >= 12) { flash('즐겨찾기는 12개까지 넣을 수 있습니다.'); return; }
      w.opt.favs.push([name, FAV_COLORS[w.opt.favs.length % FAV_COLORS.length]]); save(); render(); openPop(w.id, false);
    }
    function onPopInput(e) { const t = e.target.closest('[data-po-text]'); if (!t) return; const w = byId(pop.dataset.for); w.opt[t.dataset.poText] = t.value; save(); const g = h.dash.querySelector(`[data-wid="${w.id}"] .greet b`); if (g) g.innerHTML = greeting(t.value); }

    /* ---------- 위젯 안의 동작 ---------- */
    h.dash.addEventListener('click', e => {
      const opt = e.target.closest('[data-wopt]'); if (opt) { openPop(opt.dataset.wopt); return; }
      const del = e.target.closest('[data-wdel]'); if (del) { remove(del.dataset.wdel); return; }
      if (editing) return;
      const wEl = e.target.closest('[data-wid]'); if (!wEl) return; const w = byId(wEl.dataset.wid);
      if (e.target.closest('[data-act="palette"]')) { h.openPalette(); return; }
      if (e.target.closest('[data-act="sleep"]')) { h.sleepAll(); render(); return; }
      const ot = e.target.closest('[data-open-tab]'); if (ot) { h.openTab(+ot.dataset.openTab); return; }
      const ck = e.target.closest('[data-todo]'); if (ck) { const it = w.opt.items.find(i => i.id === ck.dataset.todo); if (it) it.done = !it.done; save(); render(); return; }
      const td = e.target.closest('[data-tdel]'); if (td) { w.opt.items = w.opt.items.filter(i => i.id !== td.dataset.tdel); save(); render(); return; }
      const tm = e.target.closest('[data-timer]'); if (tm) {
        const t = timers[w.id] || (timers[w.id] = { left: +w.opt.mins * 60, run: false });
        if (tm.dataset.timer === 'reset') { t.left = +w.opt.mins * 60; t.run = false; } else if (t.left > 0) t.run = !t.run;
        render(); return;
      }
    });
    h.dash.addEventListener('submit', e => {
      const f = e.target.closest('[data-tadd]'); if (!f) return; e.preventDefault();
      const w = byId(f.closest('[data-wid]').dataset.wid), inp = f.querySelector('input'), t = inp.value.trim(); if (!t) return;
      w.opt.items.push({ id: 't' + Date.now().toString(36), t, done: false }); save(); render();
      const again = h.dash.querySelector(`[data-wid="${w.id}"] [data-tadd] input`); if (again) again.focus();
    });
    let noteTimer;
    h.dash.addEventListener('input', e => {
      const ta = e.target.closest('[data-notes]'); if (!ta) return; const w = byId(ta.closest('[data-wid]').dataset.wid); w.opt.text = ta.value;
      clearTimeout(noteTimer); noteTimer = setTimeout(save, 400);
    });
    h.dash.addEventListener('change', e => {
      const f = e.target.closest('[data-photo]'); if (!f || !f.files[0]) return; const w = byId(f.closest('[data-wid]').dataset.wid);
      const img = new Image(), url = URL.createObjectURL(f.files[0]);
      img.onload = () => { // 800px로 줄여 저장 (원본은 보관하지 않음)
        const s = Math.min(1, 800 / Math.max(img.naturalWidth, img.naturalHeight)), c = document.createElement('canvas'); c.width = Math.round(img.naturalWidth * s); c.height = Math.round(img.naturalHeight * s);
        c.getContext('2d').drawImage(img, 0, 0, c.width, c.height); w.opt.src = c.toDataURL('image/jpeg', 0.85); URL.revokeObjectURL(url); save(); render();
      };
      img.onerror = () => URL.revokeObjectURL(url);
      img.src = url;
    });

    /* ---------- 도구 막대·바깥 클릭 ---------- */
    h.tools.addEventListener('click', e => {
      const b = e.target.closest('[data-dash]'); if (!b) return; const k = b.dataset.dash;
      if (k === 'edit') setEditing(true); else if (k === 'done') setEditing(false); else if (k === 'add') openGallery(); else if (k === 'reset') reset();
    });
    document.addEventListener('pointerdown', e => { if (pop && !pop.contains(e.target) && !e.target.closest('[data-wopt]')) closePop(); });
    document.addEventListener('keydown', e => { if (e.key === 'Escape') { if (pop) { closePop(); e.stopPropagation(); } else if (h.gallery.classList.contains('open')) closeGallery(); } }, true);
    let enterT;
    function setEditing(v) {
      editing = v; if (!v) { closePop(); closeGallery(); }
      clearTimeout(enterT); h.dash.classList.toggle('edit-enter', v && !RM());
      render();
      if (v) enterT = setTimeout(() => h.dash.classList.remove('edit-enter'), 900);
    }

    render();
    // 창·사이드바 크기가 바뀌면 즐겨찾기 아이콘 크기를 다시 맞춘다
    if (root.ResizeObserver) { let rq; new ResizeObserver(() => { cancelAnimationFrame(rq); rq = requestAnimationFrame(fitFavs); }).observe(h.dash); }
    return { render, animateIn: () => render({ enter: true }), setEditing, isEditing: () => editing, openGallery, reset, count: () => layout.length, closeAll() { closePop(); closeGallery(); } };
  }
  root.EveDash = { init, TYPES };
})(typeof window !== 'undefined' ? window : globalThis);
