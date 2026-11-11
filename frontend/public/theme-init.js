// SPDX-License-Identifier: GPL-3.0-or-later

// Applies the stored theme before the first paint, so a dark-theme user never sees a light flash.
// A separate classic script (not inline: the server applies a strict content security policy).
// The key and the rule match src/app/theme.ts: anything but "dark" means light.
(function () {
  var theme = 'light';
  try {
    if (window.localStorage.getItem('swr.theme') === 'dark') {
      theme = 'dark';
    }
  } catch (error) {
    // Storage blocked: the default theme applies.
  }
  document.documentElement.setAttribute('data-theme', theme);
})();
