// SPDX-License-Identifier: GPL-3.0-or-later

// Applies the stored theme before the first paint, so a dark-theme user never sees a light flash.
// A separate classic script (not inline: the server applies a strict content security policy).
// It reads the browser copy of the preferences ("swr.uiPreferences", src/shared/preferences/) and,
// without one, the older key "swr.theme"; "system" follows the colour scheme of the browser.
// The keys and the rule match src/app/theme.ts and src/shared/preferences/browserCopy.ts.
(function () {
  var theme = 'light';
  try {
    var choice = null;
    try {
      var copy = window.localStorage.getItem('swr.uiPreferences');
      if (copy !== null) {
        var effective = JSON.parse(copy).effective;
        if (effective && typeof effective.theme === 'string') {
          choice = effective.theme;
        }
      }
    } catch (error) {
      // A damaged copy is ignored: the older key below applies.
    }
    if (choice === null) {
      choice = window.localStorage.getItem('swr.theme');
    }
    if (choice === 'system') {
      theme = window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
    } else if (choice === 'dark') {
      theme = 'dark';
    }
  } catch (error) {
    // Storage blocked or a damaged copy: the default theme applies.
  }
  document.documentElement.setAttribute('data-theme', theme);
})();
