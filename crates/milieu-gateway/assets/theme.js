/* Synchronous early theme sync (CSP-clean, prevents Warm-Light Paper FOUC). */
(function () {
  'use strict';
  try {
    var t = localStorage.getItem('milieu-theme');
    if (t === 'warm-light' || t === 'dark') {
      document.documentElement.setAttribute('data-theme', t);
    }
  } catch (_) {}
})();
