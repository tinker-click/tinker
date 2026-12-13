// A computer that has not seen the intro yet: the screen is hidden before its first paint, so the message box and
// the main screen do not show for a moment before the intro covers them. onboarding.js takes the cover away once
// the intro is on screen, or start-up decides there is none. Loaded as a classic script from <head>, like theme.js;
// the app's modules run only after the first paint.
(function () {
  "use strict";
  var seen = true; // no storage: never hide the screen on a guess
  try {
    seen = !!localStorage.getItem("discover.onboard.intro");
  } catch (e) {}
  if (!seen) document.documentElement.classList.add("intro-pending");
})();
