// Original KScript site interactions, adapted for static delivery.
(function () {
  document.addEventListener('click', function (e) {
    var btn = e.target.closest('[data-copy]');
    if (!btn) return;
    var label = btn.querySelector('.copy-label');
    if (label && !btn.dataset.idle) btn.dataset.idle = label.textContent;
    var idle = btn.dataset.idle || '';
    var copied = btn.dataset.copied || 'Copied';
    var select = btn.dataset.select || 'Select it';
    var done = function (text) {
      if (label) label.textContent = text;
      setTimeout(function () { if (label) label.textContent = idle; }, 1800);
    };
    if (navigator.clipboard) navigator.clipboard.writeText(btn.dataset.copy || '').then(function () { done(copied); }, function () { done(select); });
    else done(select);
  });

  var header = document.querySelector('.site-header');
  var onScroll = function () { if (header) header.classList.toggle('scrolled', scrollY > 8); };
  addEventListener('scroll', onScroll, { passive: true });
  onScroll();

  var play = function (logo) {
    if (logo.classList.contains('is-playing')) return;
    logo.classList.add('is-playing');
    var chev = logo.querySelector('.ks-chev');
    if (chev) chev.addEventListener('animationend', function () { logo.classList.remove('is-playing'); }, { once: true });
  };
  document.querySelectorAll('.ks-logo').forEach(function (logo) {
    var host = logo.closest('a, .ks-logo-host') || logo;
    host.addEventListener('mouseenter', function () { play(logo); });
    host.addEventListener('focus', function () { play(logo); });
    if (logo.hasAttribute('data-autoplay')) setTimeout(function () { play(logo); }, 500);
  });

  // The benchmarks: the bars are drawn full by the server. If the section is still below the
  // fold, they wait at zero, then race out in turn (CSS) as it scrolls into view, while each
  // number counts up to the figure the server wrote. Reduced motion leaves them as drawn.
  var bench = document.querySelector('[data-bench]');
  var still = matchMedia('(prefers-reduced-motion: reduce)').matches;
  if (bench && !still && 'IntersectionObserver' in window && bench.getBoundingClientRect().top > innerHeight * 0.8) {
    bench.classList.add('is-waiting');
    var format = new Intl.NumberFormat(document.documentElement.lang || undefined);
    var countUp = function (el, delay) {
      var to = Number(el.dataset.count), text = el.firstChild, done = text.nodeValue, start = null;
      var step = function (now) {
        if (start === null) start = now + delay;
        var t = Math.min(1, Math.max(0, (now - start) / 1300));
        text.nodeValue = t < 1 ? format.format(Math.round(to * (1 - Math.pow(1 - t, 4)))) : done;
        if (t < 1) requestAnimationFrame(step);
      };
      text.nodeValue = format.format(0);
      requestAnimationFrame(step);
    };
    var seen = new IntersectionObserver(function (entries) {
      if (!entries.some(function (e) { return e.isIntersecting; })) return;
      seen.disconnect();
      bench.classList.remove('is-waiting');
      bench.classList.add('is-run');
      bench.querySelectorAll('[data-count]').forEach(function (el) {
        countUp(el, Number(el.closest('.bench-row').style.getPropertyValue('--i')) * 140);
      });
    }, { threshold: 0.3 });
    seen.observe(bench.querySelector('.bench-grid'));
  }

  // The language: kept in the orimovo_lang cookie that every orimovo.co.uk site shares, so the
  // choice follows the visitor there. It holds the language alone (pt, zh), as the other sites
  // read it. A language picked from the menu sets it, and so does ?lang=, which other Orimovo
  // sites add to their links, when the page has moved to that language; then ?lang= is taken
  // out of the address.
  var remember = function (code) {
    var shared = /(^|\.)orimovo\.co\.uk$/.test(location.hostname) ? '; domain=orimovo.co.uk' : '';
    var secure = location.protocol === 'https:' ? '; Secure' : '';
    document.cookie = 'orimovo_lang=' + code.split('-')[0].toLowerCase() + '; path=/; max-age=31536000; SameSite=Lax' + shared + secure;
  };
  var params = new URLSearchParams(location.search);
  if (params.has('lang')) {
    var asked = params.get('lang').split('-')[0].toLowerCase();
    if (asked === document.documentElement.lang.split('-')[0].toLowerCase()) remember(asked);
    params.delete('lang');
    var rest = params.toString();
    history.replaceState(history.state, '', location.pathname + (rest ? '?' + rest : '') + location.hash);
  }

  // The header's menus (language and, on narrow screens, the links) are details elements:
  // a click outside or Escape closes them, and opening one closes the other.
  var menus = document.querySelectorAll('.lang-menu, .nav-menu');
  menus.forEach(function (m) {
    m.addEventListener('toggle', function () { if (m.open) menus.forEach(function (o) { if (o !== m) o.open = false; }); });
  });
  document.addEventListener('click', function (e) { menus.forEach(function (m) { if (m.open && !m.contains(e.target)) m.open = false; }); });
  document.addEventListener('keydown', function (e) {
    if (e.key !== 'Escape') return;
    menus.forEach(function (m) { if (m.open) { m.open = false; m.querySelector('summary').focus(); } });
  });
  var menu = document.querySelector('.lang-menu');
  if (menu) {
    menu.addEventListener('click', function (e) {
      var choice = e.target.closest('[data-lang]');
      if (choice) remember(choice.dataset.lang);
    });
  }

  // The releases page: an address naming a release (/releases#v0.65.3) opens it, and scrolls to it.
  var openRelease = function () {
    var id = decodeURIComponent(location.hash.slice(1));
    var release = id && document.getElementById(id);
    if (!release || release.tagName !== 'DETAILS') return;
    release.open = true;
    release.scrollIntoView();
  };
  addEventListener('hashchange', openRelease);
  openRelease();
})();

// Static exports have both installation commands and every preview locally.
(function () {
  const install = document.querySelector('.install-cmds');
  if (!install) return;
  const tabs = [...install.querySelectorAll('[role=tab]')];
  const copy = install.querySelector('[data-copy]');
  const unix = copy.dataset.copy;
  const windows = '& ([scriptblock]::Create((Invoke-RestMethod https://raw.githubusercontent.com/orimovo/kscript-lang/main/install.ps1))) -Developer';
  function switchOs(index) {
    for (const [i, tab] of tabs.entries()) tab.setAttribute('aria-selected', i === index);
    install.querySelector('.prompt').textContent = index ? 'PS>' : '$';
    copy.dataset.copy = index ? windows : unix;
    install.querySelector('code').lastChild.textContent = copy.dataset.copy;
  }
  tabs.forEach((tab, index) => {
    tab.addEventListener('click', () => switchOs(index));
    tab.addEventListener('keydown', event => {
      if (event.key === 'ArrowRight' || event.key === 'ArrowLeft') {
        event.preventDefault();
        tabs[1 - index].focus();
        switchOs(1 - index);
      }
    });
  });
  switchOs(/Windows/.test(navigator.userAgent) ? 1 : 0);

  const demo = document.querySelector('.morph');
  const buttons = [...demo.querySelectorAll('.item-head')];
  const views = [...demo.querySelectorAll('.call')].map(call => call.className.replace('call call-', ''));
  const play = demo.querySelector('.tab-play');
  let active = 0;
  let timer;
  function show(index) {
    demo.classList.replace('m-' + views[active], 'm-' + views[index]);
    demo.style.setProperty('--typed', demo.querySelector('.call-' + views[index]).style.getPropertyValue('--typed'));
    buttons.forEach((button, i) => button.setAttribute('aria-selected', i === index));
    active = index;
  }
  function autoplay(on) {
    clearTimeout(timer);
    // The card comes 2.1 s after its call is typed, and then stays for a while.
    const typed = parseInt(demo.querySelector('.call-' + views[active]).style.getPropertyValue('--typed'));
    timer = on ? setTimeout(() => { show((active + 1) % views.length); autoplay(true); }, typed + 4900) : null;
    play.querySelector('span').textContent = on ? 'Pause' : 'Play';
    play.querySelector('svg').innerHTML = on
      ? '<rect x="3" y="2" width="3.5" height="12" rx="1"></rect><rect x="9.5" y="2" width="3.5" height="12" rx="1"></rect>'
      : '<path d="M3 2v12l10-6z"></path>';
  }
  buttons.forEach((button, index) => button.addEventListener('click', () => { autoplay(false); show(index); }));
  play.addEventListener('click', () => autoplay(!timer));
  autoplay(!matchMedia('(prefers-reduced-motion: reduce)').matches);
})();
