// Adapted from KScript.Docs. Search stays within the selected edition.
(function () {
  'use strict';
  const indexUrl = new URL('search.json', document.currentScript.src);
  function esc(text) {
    return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  }

  var menu = document.querySelector('.menu-toggle');
  if (menu) menu.addEventListener('click', function () {
    var open = document.body.classList.toggle('nav-open');
    menu.setAttribute('aria-expanded', open ? 'true' : 'false');
  });
  document.addEventListener('click', function (e) {
    if (document.body.classList.contains('nav-open') && !e.target.closest('.sidebar') && !e.target.closest('.menu-toggle'))
      document.body.classList.remove('nav-open');
  });

  function copy(text, button) {
    // A toolbar button keeps its icon: only its label says Copied, and shows while it does even where labels are hidden.
    var label = button.querySelector('.label') || button;
    var done = function () { var t = label.textContent; label.textContent = 'Copied'; button.classList.add('copied'); setTimeout(function () { label.textContent = t; button.classList.remove('copied'); }, 1200); };
    if (navigator.clipboard && window.isSecureContext !== false) navigator.clipboard.writeText(text).then(done, function () { });
    else {
      var area = document.createElement('textarea');
      area.value = text; document.body.appendChild(area); area.select();
      try { document.execCommand('copy'); done(); } catch (e) { }
      area.remove();
    }
  }
  document.addEventListener('click', function (e) {
    var button = e.target.closest('button.copy');
    if (button) {
      var block = button.closest('.code');
      copy(block.querySelector('code').textContent, button);
      return;
    }
  });

  var input = document.getElementById('search');
  var results = document.getElementById('search-results');
  var index = null, loading = null, active = -1, shown = [];
  function loadIndex() {
    if (index) return Promise.resolve(index);
    if (!loading) loading = fetch(indexUrl).then(function (response) {
      if (!response.ok) throw new Error('Could not load search index');
      return response.json();
    }).then(function (data) {
      index = data.map(function (entry) {
        var title = entry.heading.toLowerCase();
        return {
          t: title,
          all: (title + ' ' + entry.label + ' ' + entry.title + ' ' + entry.text).toLowerCase(),
          e: {t: entry.heading, s: entry.title, u: entry.url, d: entry.text.slice(0, 120),
              k: entry.level === 'h1' ? 'page' : 'heading'}
        };
      });
      return index;
    }).catch(function () {
      loading = null;
      results.textContent = 'Could not load search. Try again.';
      results.hidden = false;
    });
    return loading;
  }

  function search(q) {
    q = q.trim().toLowerCase();
    const words = q.split(/\s+/);
    const scored = [];
    for (const entry of index) {
      if (!words.every(word => entry.all.includes(word))) continue;
      const score = entry.t === q ? 100 : entry.t.startsWith(q) ? 80 : entry.t.includes(q) ? 60 : 30;
      scored.push({ entry, score: score + (entry.e.k === 'page' ? 6 : 0) });
    }
    scored.sort((a, b) => b.score - a.score || a.entry.t.length - b.entry.t.length);
    return scored.slice(0, 14).map(item => item.entry.e);
  }

  function mark(text, q) {
    var h = esc(text);
    var w = q.trim().replace(/^(->|@|<|\$)/, '');
    if (!w) return h;
    var i = text.toLowerCase().indexOf(w.toLowerCase());
    if (i < 0) return h;
    return esc(text.slice(0, i)) + '<mark>' + esc(text.slice(i, i + w.length)) + '</mark>' + esc(text.slice(i + w.length));
  }

  function showResults() {
    var q = input.value;
    if (!q.trim()) { active = -1; results.hidden = true; return; }
    loadIndex().then(function () {
      if (!index || q !== input.value || document.activeElement !== input) return;
      shown = search(q);
      active = shown.length ? 0 : -1;
      if (!shown.length) {
        results.innerHTML = '<div class="results-empty">Nothing matches “' + esc(q) + '”.</div>';
      } else {
        results.innerHTML = shown.map(function (e, i) {
          var title = '<span class="result-name">' + mark(e.t, q) + '</span>';
          return '<a class="result' + (i === active ? ' active' : '') + '" role="option" href="' + esc(e.u) + '">' +
            '<div class="result-title"><span class="result-kind">' + esc(e.k) + '</span>' + title + '<span class="result-section">' + esc(e.s || '') + '</span></div>' +
            (e.d ? '<div class="result-text">' + esc(e.d) + '</div>' : '') + '</a>';
        }).join('');
      }
      results.hidden = false;
    });
  }

  function move(by) {
    var items = results.querySelectorAll('.result');
    if (!items.length) return;
    active = (active + by + items.length) % items.length;
    items.forEach(function (el, i) { el.classList.toggle('active', i === active); });
    items[active].scrollIntoView({ block: 'nearest' });
  }

  if (input) {
    input.addEventListener('focus', function () { loadIndex(); if (input.value) showResults(); });
    input.addEventListener('input', showResults);
    input.addEventListener('keydown', function (e) {
      if (e.key === 'ArrowDown') { e.preventDefault(); move(1); }
      else if (e.key === 'ArrowUp') { e.preventDefault(); move(-1); }
      else if (e.key === 'Enter' && active >= 0 && shown[active]) { e.preventDefault(); location.href = shown[active].u; results.hidden = true; }
      else if (e.key === 'Escape') { e.preventDefault(); results.hidden = true; input.blur(); }
    });
    document.addEventListener('keydown', function (e) {
      var typing = /INPUT|TEXTAREA|SELECT/.test((document.activeElement || {}).tagName || '');
      if ((e.key === '/' && !typing) || (e.key === 'k' && (e.ctrlKey || e.metaKey))) { e.preventDefault(); input.focus(); input.select(); }
    });
    document.addEventListener('click', function (e) { if (!e.target.closest('.search')) results.hidden = true; });
    var q = new URLSearchParams(location.search).get('q');
    if (q) { input.value = q; input.focus(); showResults(); }
  }

  // ---------- On this page ----------
  var tocLinks = Array.prototype.slice.call(document.querySelectorAll('.toc a'));
  if (tocLinks.length && 'IntersectionObserver' in window) {
    var byId = {};
    tocLinks.forEach(function (a) { byId[decodeURIComponent(a.getAttribute('href').slice(1))] = a; });
    var visible = {};
    var observer = new IntersectionObserver(function (entries) {
      entries.forEach(function (en) { visible[en.target.id] = en.isIntersecting; });
      var first = tocLinks.find(function (a) { return visible[decodeURIComponent(a.getAttribute('href').slice(1))]; });
      if (first) tocLinks.forEach(function (a) { a.classList.toggle('active', a === first); });
    }, { rootMargin: '-60px 0px -60% 0px' });
    Object.keys(byId).forEach(function (id) { var el = document.getElementById(id); if (el) observer.observe(el); });
  }

  document.addEventListener('keydown', function (event) {
    if (event.key === 'Escape') {
      document.body.classList.remove('nav-open');
      menu.setAttribute('aria-expanded', 'false');
      document.querySelector('.lang-menu').open = false;
    }
  });
})();
