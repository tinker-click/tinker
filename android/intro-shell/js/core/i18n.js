// Stands in for ui/js/core/i18n.js on Android, which would set the language from the system's: intro.html sets it,
// with the form of address.
export const L = (key, params) => window.i18n.t(key, params);
