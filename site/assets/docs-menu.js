// The docs header's language menu: a details element that works without script. This closes it on a
// click outside or Escape, and remembers the chosen language in the orimovo_lang cookie that every
// orimovo.co.uk site shares (the language alone: pt, zh), as the original site's site.js did.
(function () {
  'use strict';
  var menu = document.querySelector('.lang-menu');
  if (!menu) return;
  document.addEventListener('click', function (e) {
    if (menu.open && !menu.contains(e.target)) menu.open = false;
  });
  document.addEventListener('keydown', function (e) {
    if (e.key === 'Escape' && menu.open) {
      menu.open = false;
      menu.querySelector('summary').focus();
    }
  });
  menu.addEventListener('click', function (e) {
    var choice = e.target.closest('[data-lang]');
    if (!choice) return;
    var shared = /(^|\.)orimovo\.co\.uk$/.test(location.hostname) ? '; domain=orimovo.co.uk' : '';
    var secure = location.protocol === 'https:' ? '; Secure' : '';
    document.cookie = 'orimovo_lang=' + choice.dataset.lang.split('-')[0].toLowerCase() + '; path=/; max-age=31536000; SameSite=Lax' + shared + secure;
  });
})();
