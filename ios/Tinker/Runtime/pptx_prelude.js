// Runs before PptxGenJS inside the embedded engine, which has no browser or Node
// globals. Timers are queued as microtasks (delays do not matter here).
var self = globalThis;
var __timers = 0, __cleared = {};
globalThis.setTimeout = function (fn) {
  var args = [].slice.call(arguments, 2), id = ++__timers;
  Promise.resolve().then(function () {
    if (!__cleared[id]) fn.apply(null, args);
  });
  return id;
};
globalThis.clearTimeout = function (id) { __cleared[id] = 1; };
globalThis.setImmediate = function (fn) { return setTimeout(fn); };
globalThis.setInterval = function () { return 0; };
globalThis.clearInterval = function () {};
globalThis.console = { log() {}, info() {}, warn() {}, error() {}, debug() {} };
