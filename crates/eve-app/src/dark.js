// Eve 다크 엔진: 페이지의 실제 색을 읽어 어둡게 다시 칠한다 (Dark Reader의 "동적" 방식과 같은 생각).
// - 사이트가 스스로 어두우면(다크 모드 지원) 아무것도 하지 않는다
// - 바탕은 짙은 회색으로, 글자는 밝게, 테두리는 은은하게. 색조(hue)는 살린다
// - 사진·영상·그림은 건드리지 않는다
// - 나중에 생기는 요소도 칠한다 (MutationObserver). 끄면 원래 색으로 바로 되돌린다
(function () {
  if (window.__eveDark) return;
  var STYLE_ID = 'eve-dark-base';
  var active = false, observer = null, queue = [], timer = 0;

  function parse(c) {
    var m = c && c.match(/rgba?\(([^)]+)\)/);
    if (!m) return null;
    var p = m[1].split(/[\s,\/]+/).filter(Boolean).map(parseFloat);
    return { r: p[0], g: p[1], b: p[2], a: p.length > 3 ? p[3] : 1 };
  }
  function hsl(c) {
    var r = c.r / 255, g = c.g / 255, b = c.b / 255;
    var mx = Math.max(r, g, b), mn = Math.min(r, g, b), l = (mx + mn) / 2, h = 0, s = 0, d = mx - mn;
    if (d) {
      s = l > 0.5 ? d / (2 - mx - mn) : d / (mx + mn);
      h = mx === r ? (g - b) / d + (g < b ? 6 : 0) : mx === g ? (b - r) / d + 2 : (r - g) / d + 4;
      h /= 6;
    }
    return [h, s, l];
  }
  function out(h, s, l, a) {
    return 'hsla(' + Math.round(h * 360) + ',' + Math.round(s * 100) + '%,' + Math.round(l * 100) + '%,' + a + ')';
  }
  // 바탕: 밝은 색 → 짙은 회색 쪽으로 (흰색 → 약 10%), 이미 어두운 색은 조금 더 어둡게
  function bg(c) {
    var x = hsl(c), l = x[2];
    var nl = l > 0.5 ? 0.1 + (1 - l) * 0.42 : Math.min(l, 0.3) * 0.75 + 0.05;
    return out(x[0], x[1] * 0.8, nl, c.a);
  }
  // 글자: 어두운 색 → 밝게 (검정 → 약 88%), 이미 밝은 색은 그대로
  function fg(c) {
    var x = hsl(c), l = x[2];
    var nl = l < 0.6 ? 0.88 - l * 0.3 : l;
    return out(x[0], Math.min(x[1], 0.75), nl, c.a);
  }
  function border(c) {
    var x = hsl(c);
    return out(x[0], x[1] * 0.6, 0.2 + (1 - x[2]) * 0.18, c.a);
  }
  var PROPS = [
    ['background-color', bg], ['color', fg],
    ['border-top-color', border], ['border-right-color', border],
    ['border-bottom-color', border], ['border-left-color', border],
    ['outline-color', border], ['caret-color', fg]
  ];
  var SKIP = { IMG: 1, VIDEO: 1, CANVAS: 1, PICTURE: 1, SVG: 1, IFRAME: 1, EMBED: 1, OBJECT: 1, SCRIPT: 1, STYLE: 1, LINK: 1, META: 1, HEAD: 1, TITLE: 1 };

  // 읽기와 쓰기를 나눈다: 먼저 모든 요소의 색을 읽고, 그다음 한꺼번에 칠한다 (스타일 재계산을 한 번으로)
  function plan(el) {
    if (!el || el.nodeType !== 1 || el.__eveDk || SKIP[el.tagName.toUpperCase()]) return null;
    var cs = getComputedStyle(el), todo = [];
    for (var i = 0; i < PROPS.length; i++) {
      var p = PROPS[i][0];
      var c = parse(cs.getPropertyValue(p));
      if (!c || c.a === 0) continue;
      if (p.indexOf('border') === 0 && parseFloat(cs.getPropertyValue(p.replace('-color', '-width'))) === 0) continue;
      todo.push([p, PROPS[i][1](c)]);
    }
    // 그라데이션 바탕: 안에 든 색들을 바탕 규칙으로 바꾼다
    var bi = cs.getPropertyValue('background-image');
    if (bi && bi.indexOf('gradient(') >= 0) {
      todo.push(['background-image', bi.replace(/rgba?\([^)]+\)/g, function (m) { var c = parse(m); return c ? bg(c) : m; })]);
    }
    return [el, todo];
  }
  function apply(job) {
    var el = job[0], saved = {};
    for (var i = 0; i < job[1].length; i++) {
      var p = job[1][i][0];
      saved[p] = [el.style.getPropertyValue(p), el.style.getPropertyPriority(p)];
      el.style.setProperty(p, job[1][i][1], 'important');
    }
    el.__eveDk = saved;
  }
  function walk(root) {
    var els = [root];
    if (root.querySelectorAll) {
      var all = root.querySelectorAll('*');
      for (var i = 0; i < all.length; i++) els.push(all[i]);
    }
    var jobs = [];
    for (var j = 0; j < els.length; j++) { var job = plan(els[j]); if (job) jobs.push(job); }
    for (var k = 0; k < jobs.length; k++) apply(jobs[k]);
  }
  function restore(el) {
    var s = el.__eveDk;
    if (!s) return;
    for (var p in s) {
      if (s[p][0]) el.style.setProperty(p, s[p][0], s[p][1]); else el.style.removeProperty(p);
    }
    delete el.__eveDk;
  }
  function pageIsDark() {
    var els = [document.body, document.documentElement];
    for (var i = 0; i < els.length; i++) {
      if (!els[i]) continue;
      var c = parse(getComputedStyle(els[i]).backgroundColor);
      if (c && c.a > 0.5) return hsl(c)[2] < 0.35;
    }
    return false;
  }
  function dbg(m) { try { console.log('__eve_dbg__ dark: ' + m); } catch (e) {} }
  function flush() {
    timer = 0;
    var q = queue; queue = [];
    for (var i = 0; i < q.length; i++) walk(q[i]);
  }
  // 이미 켜져 있으면 다시 칠한다: 페이지를 읽는 도중에 켜면 아직 CSS가 안 들어와 바탕이 투명하다가
  // 나중에 밝아지는 요소가 있다 (위키백과 본문). 다 불러온 뒤 한 번 더 부른다
  function refresh() {
    var all = document.querySelectorAll('*');
    restore(document.documentElement);
    for (var i = 0; i < all.length; i++) restore(all[i]);
    walk(document.documentElement);
    dbg('refresh n=' + all.length + ' body=' + (document.body ? getComputedStyle(document.body).backgroundColor : '-'));
  }
  function on() {
    if (active) { refresh(); return; }
    // 사이트가 스스로 어두워도 칠한다: Servo가 사이트의 다크 바탕을 화면에 못 그리는 경우가 있다
    // (위키백과). 이미 어두운 색은 거의 그대로 두는 변환이라 두 번 어두워지지 않는다
    active = true;
    document.documentElement.setAttribute('data-eve-dark', pageIsDark() ? 'native' : 'on');
    var st = document.getElementById(STYLE_ID);
    if (!st) {
      st = document.createElement('style');
      st.id = STYLE_ID;
      (document.head || document.documentElement).appendChild(st);
    }
    st.textContent = 'html{background-color:#17181b!important;color-scheme:dark!important}' +
      '::selection{background:#3b5a8c!important;color:#fff!important}' +
      'img,video,picture{filter:brightness(.94)}';
    walk(document.documentElement);
    dbg('on ready=' + document.readyState + ' body=' + !!document.body + ' html=' + getComputedStyle(document.documentElement).backgroundColor + ' n=' + document.querySelectorAll('*').length);
    observer = new MutationObserver(function (list) {
      for (var i = 0; i < list.length; i++) {
        var m = list[i];
        // 새로 생긴 요소만 칠한다. 클래스 변화까지 따라가면 사이트 스크립트와 서로를 계속 깨워
        // 끝없이 다시 그리게 될 수 있다 (위키백과에서 확인)
        for (var j = 0; j < m.addedNodes.length; j++) if (m.addedNodes[j].nodeType === 1) queue.push(m.addedNodes[j]);
      }
      if (queue.length && !timer) timer = setTimeout(flush, 120);
    });
    observer.observe(document.documentElement, { childList: true, subtree: true });
  }
  function off() {
    document.documentElement.removeAttribute('data-eve-dark');
    if (!active) return;
    active = false;
    if (observer) observer.disconnect();
    observer = null; queue = [];
    var st = document.getElementById(STYLE_ID);
    if (st) st.remove();
    var all = document.querySelectorAll('*');
    restore(document.documentElement);
    for (var i = 0; i < all.length; i++) restore(all[i]);
  }
  window.__eveDark = { on: on, off: off, active: function () { return active; } };
})();
