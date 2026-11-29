// Eve AI 에이전트의 페이지 도구. 앱이 이 글 뒤에 `__eveAgent.read()` 같은 부를 식을 붙여 실행하고,
// 마지막 값(JSON 글)을 결과로 받는다. 여러 번 넣어도 한 번만 설치된다.
if (!window.__eveAgent) {
  (function () {
    var SEL = 'a[href],button,input,textarea,select,summary,[role=button],[role=link],[role=tab],[role=menuitem],' +
      '[role=checkbox],[role=switch],[contenteditable=""],[contenteditable=true],[onclick]';
    var MAX_TEXT = 12000, MAX_ELEMENTS = 150;

    function visible(el) {
      var r = el.getBoundingClientRect();
      if (r.width < 2 || r.height < 2) return false;
      var cs = getComputedStyle(el);
      return cs.visibility !== 'hidden' && cs.display !== 'none' && cs.opacity !== '0';
    }
    function clean(s, n) {
      s = (s || '').replace(/\s+/g, ' ').trim();
      return s.length > n ? s.slice(0, n) + '…' : s;
    }
    function label(el) {
      var t = el.getAttribute('aria-label') || '';
      if (!t && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT')) {
        if (el.id) {
          var l = document.querySelector('label[for="' + (window.CSS && CSS.escape ? CSS.escape(el.id) : el.id) + '"]');
          if (l) t = l.innerText;
        }
        t = t || el.placeholder || el.name || el.title || '';
      }
      if (!t) t = el.innerText || el.value || el.title || el.alt || '';
      if (!t) {
        var img = el.querySelector && el.querySelector('img[alt]');
        if (img) t = img.alt;
      }
      return clean(t, 80);
    }
    var PAY = /card|cc-|cvc|cvv|expir|카드|유효기간|account|계좌|iban/i;
    var PERSONAL = /email|e-mail|phone|tel|mobile|address|addr|zip|postal|birth|bday|ssn|name|이메일|전화|휴대|연락처|주소|우편|생년|생일|주민|이름|성명/i;
    function hintOf(el) {
      var parts = [el.name, el.id, el.placeholder, el.getAttribute('aria-label')];
      if (el.labels && el.labels.length) parts.push(el.labels[0].innerText);
      return clean(parts.filter(Boolean).join(' '), 120);
    }
    function fieldKind(el) {
      if (el.tagName !== 'INPUT' && el.tagName !== 'TEXTAREA' && el.tagName !== 'SELECT') return '';
      var ac = (el.getAttribute('autocomplete') || '').toLowerCase(), h = hintOf(el), t = (el.type || '').toLowerCase();
      if (t === 'password' || ac.indexOf('password') >= 0) return 'password';
      if (ac.indexOf('cc-') === 0 || PAY.test(h)) return 'payment';
      if (t === 'email' || t === 'tel' || /^(name|given-name|family-name|email|tel|street-address|address|postal-code|bday)/.test(ac) || PERSONAL.test(h)) return 'personal';
      return '';
    }
    function formKinds(el) {
      var f = el.form || (el.closest && el.closest('form')), out = { password: false, payment: false, personal: false };
      if (!f) return out;
      var fields = f.querySelectorAll('input,textarea,select');
      for (var k = 0; k < fields.length; k++) {
        var kind = fieldKind(fields[k]);
        if (kind) out[kind] = true;
      }
      return out;
    }
    function find(i) {
      return document.querySelector('[data-eve-i="' + i + '"]');
    }
    function submits(el) {
      var tag = el.tagName, type = (el.getAttribute('type') || '').toLowerCase();
      if (tag === 'INPUT') return type === 'submit' || type === 'image';
      if (tag === 'BUTTON') return !!el.form && (type === '' || type === 'submit');
      return false;
    }
    function read() {
      var old = document.querySelectorAll('[data-eve-i]');
      for (var k = 0; k < old.length; k++) old[k].removeAttribute('data-eve-i');
      var all = document.querySelectorAll(SEL), els = [], n = 0;
      for (var j = 0; j < all.length && n < MAX_ELEMENTS; j++) {
        var el = all[j];
        if (el.disabled || (el.tagName === 'INPUT' && el.type === 'hidden') || !visible(el)) continue;
        el.setAttribute('data-eve-i', String(n));
        var e = { i: n, tag: el.tagName.toLowerCase(), text: label(el) };
        var role = el.getAttribute('role');
        if (role) e.role = role;
        if (el.tagName === 'INPUT') e.type = (el.type || 'text').toLowerCase();
        if (el.tagName === 'A') e.href = clean(el.getAttribute('href'), 120);
        // 민감한 칸(비밀번호·카드·개인정보)의 값은 AI에게 보내지 않는다
        var fk = fieldKind(el);
        if (fk) e.field = fk;
        if ((el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') && !fk && el.value) e.value = clean(el.value, 60);
        if (el.type === 'checkbox' || el.type === 'radio') e.checked = !!el.checked;
        var r = el.getBoundingClientRect();
        if (r.bottom < 0 || r.top > innerHeight) e.offscreen = true;
        els.push(e);
        n++;
      }
      var text = clean(document.body ? document.body.innerText : '', MAX_TEXT);
      return JSON.stringify({
        title: document.title, url: location.href, text: text,
        truncated: (document.body && document.body.innerText.length > MAX_TEXT) || all.length > MAX_ELEMENTS,
        scroll: { y: Math.round(scrollY), height: document.documentElement.scrollHeight, viewport: innerHeight },
        elements: els
      });
    }
    function describe(i) {
      var el = find(i);
      if (!el) return JSON.stringify({ error: 'not found' });
      var fk = formKinds(el);
      return JSON.stringify({
        tag: el.tagName.toLowerCase(), type: (el.getAttribute('type') || '').toLowerCase(), text: label(el),
        submits: submits(el), password: el.tagName === 'INPUT' && el.type === 'password',
        autocomplete: el.getAttribute('autocomplete') || '', hint: hintOf(el),
        formPassword: fk.password, formPayment: fk.payment, formPersonal: fk.personal
      });
    }
    function click(i) {
      var el = find(i);
      if (!el) return 'error: element ' + i + ' not found. Call read_page again.';
      el.scrollIntoView({ block: 'center' });
      if (el.focus) el.focus();
      el.click();
      return 'clicked ' + el.tagName.toLowerCase() + ' "' + label(el) + '"';
    }
    function setValue(el, v) {
      var proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
      var d = Object.getOwnPropertyDescriptor(proto, 'value');
      if (d && d.set) d.set.call(el, v); else el.value = v;
      el.dispatchEvent(new Event('input', { bubbles: true }));
      el.dispatchEvent(new Event('change', { bubbles: true }));
    }
    function type(i, text, submit) {
      var el = find(i);
      if (!el) return 'error: element ' + i + ' not found. Call read_page again.';
      el.scrollIntoView({ block: 'center' });
      if (el.focus) el.focus();
      if (el.isContentEditable) {
        el.textContent = text;
        el.dispatchEvent(new Event('input', { bubbles: true }));
      } else if (el.tagName === 'SELECT') {
        for (var k = 0; k < el.options.length; k++) {
          if (el.options[k].text.trim() === text || el.options[k].value === text) el.selectedIndex = k;
        }
        el.dispatchEvent(new Event('change', { bubbles: true }));
      } else {
        setValue(el, text);
      }
      if (submit) {
        var opts = { key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true };
        el.dispatchEvent(new KeyboardEvent('keydown', opts));
        el.dispatchEvent(new KeyboardEvent('keyup', opts));
        if (el.form) {
          if (el.form.requestSubmit) el.form.requestSubmit(); else el.form.submit();
        }
        return 'typed and submitted';
      }
      return 'typed';
    }
    function scroll(dir) {
      window.scrollBy(0, (dir === 'up' ? -1 : 1) * Math.round(innerHeight * 0.85));
      return JSON.stringify({ y: Math.round(scrollY), height: document.documentElement.scrollHeight, viewport: innerHeight });
    }
    window.__eveAgent = { read: read, describe: describe, click: click, type: type, scroll: scroll };
  })();
}
