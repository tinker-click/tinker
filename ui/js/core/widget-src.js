// Where an app's frame loads from. Each page gets a host of its own
// (`widget://<id>.localhost/<id>`, or `http://widget.<id>.localhost/<id>` where
// Tauri maps custom schemes to http), so every app is its own origin: one app
// cannot reach into another's frame, storage or bridge grants. widgets.rs only
// serves a page on its own host.

const { convertFileSrc } = window.__TAURI__.core;

export function widgetSrc(id) {
  const url = convertFileSrc(id, "widget");
  return url
    .replace("://widget.localhost/", `://widget.${id}.localhost/`)
    .replace("widget://localhost/", `widget://${id}.localhost/`);
}
