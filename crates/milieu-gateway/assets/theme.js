/* Synchronous early theme sync (CSP-clean, prevents Warm-Light Paper FOUC). */
(function () {
  'use strict';
  try {
    var t = localStorage.getItem('milieu-theme');
    if (t === 'warm-light' || t === 'dark') {
      document.documentElement.setAttribute('data-theme', t);
    }
    document.cookie = 'milieu_tz=' + new Date().getTimezoneOffset() + '; Path=/; Max-Age=2592000; SameSite=Lax';
  } catch (_) {}
})();
