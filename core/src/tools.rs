//! The tools the model can call: their definitions, and the helpers every
//! host uses when it runs them. What a tool does is up to the host.

use crate::llm::ToolSpec;
pub use crate::openui::RENDER_OPENUI;
use serde_json::json;

pub const RENDER_UI: &str = "render_ui";
pub const SPLIT_UI: &str = "split_ui";
pub const READ_WINDOW: &str = "read_window";
pub const CREATE_THEME: &str = "create_theme";
pub const CREATE_DESIGN_SYSTEM: &str = "create_design_system";
pub const GET_DESIGN_SYSTEM: &str = "get_design_system";
pub const SET_CITATIONS: &str = "set_citations";
pub const READ_REFERENCE_APP: &str = "read_reference_app";
pub const EXPORT_PDF: &str = "export_pdf";
pub const EXPORT_PNG: &str = "export_png";
pub const INVITES_LIST: &str = "invites_list";
pub const INVITES_SHOW: &str = "invites_show";
pub const INVITES_CREATE: &str = "invites_create";
pub const INVITES_REVOKE: &str = "invites_revoke";
pub const INVITES_REVOKE_CODE: &str = "invites_revoke_code";

/// Every tool definition. A host that cannot run some of them filters the list.
pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: RENDER_UI,
            description: "Show an interface to the user. Replaces whatever is currently on screen. \
                The html must be a complete, self-contained HTML document (inline CSS and JS). \
                See the system prompt for the sandbox rules and the window.tinker bridge.",
            schema: json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "Short name for what is being shown, 2-5 words." },
                    "html": { "type": "string", "description": "The complete HTML document." }
                },
                "required": ["title", "html"]
            }),
            eager: true,
        },
        ToolSpec {
            name: SPLIT_UI,
            description: "Open, replace, move, resize or close the extra windows beside the app from `render_ui`. Window 0 is the app from `render_ui`; windows 1, 2, 3 … follow it. The screen is tiled like a split view: any window can be split to its right, left, below or above, to any depth, so a column can hold rows and a row can hold columns. Every split's parts share it in percent, and the user can drag the dividers.                 `html` is the complete HTML document for window `window` (default 1): it replaces that window if it is open, or opens it when `window` is the next free number (windows are numbered one after another, so 3 can only be opened after 2).                 `beside` (a window number) and `side` (right, left, below or above) say where a new window goes: it takes half of that window's space, or `share` percent of it. Without them a new window fills a grid (4 windows to a row unless the user changed that setting, then a new row) until the arrangement is no longer a plain grid; after that it splits the largest window. With an open `window` and no `html`, `beside` + `side` move that window.                 `share` with `window` and nothing else sets that window's share of the split it is in (the others there share the rest).                 Call it with `close: true` and `window` to close that window (the ones after it move up one number), or with `close: true` alone to close every extra window. Every result describes the tiling, for example down[60% right[50% 0, 50% 1], 40% 2].                 The windows talk to each other with `tinker.peer` (see the system prompt). Re-rendering with `render_ui` replaces only window 0. Only window 0 is kept in the app's history; the extra windows are saved with the app as they stand.",
            schema: json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "Short name for the window, 2-5 words." },
                    "html": { "type": "string", "description": "The complete HTML document for the window." },
                    "window": { "type": "integer", "minimum": 1, "description": "Which window: 1 (default), 2, 3 … Window 0 is render_ui's." },
                    "beside": { "type": "integer", "minimum": 0, "description": "The window to place it next to (0 is the app)." },
                    "side": { "type": "string", "enum": ["right", "left", "below", "above"], "description": "Which side of `beside`." },
                    "share": { "type": "number", "minimum": 5, "maximum": 95, "description": "Percent of the space it takes (default 50)." },
                    "close": { "type": "boolean", "description": "Close `window`, or every extra window when `window` is left out." }
                }
            }),
            eager: true,
        },
        ToolSpec {
            name: READ_WINDOW,
            description: "Read the complete HTML document a window shows now, with its title. Use it before changing, connecting or merging a window whose page you did not write in this conversation (an app reopened from the library, or put in a window with apps_open or by the user), so you build on what is there instead of guessing. Window 0 is the app from `render_ui`; 1, 2, 3 … are the extra windows from `split_ui`.",
            schema: json!({
                "type": "object",
                "properties": {
                    "window": { "type": "integer", "minimum": 0, "description": "Which window: 0 (the app), 1, 2, 3 …" }
                },
                "required": ["window"]
            }),
            eager: false,
        },
        ToolSpec {
            name: "read_file",
            description: "Read a file from the user's computer. Relative paths resolve against the home directory. Requires user approval.",
            schema: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "encoding": { "type": "string", "enum": ["utf8", "base64"], "description": "Default utf8." }
                },
                "required": ["path"]
            }),
            eager: false,
        },
        ToolSpec {
            name: "write_file",
            description: "Create or overwrite a text file, creating parent directories. Requires user approval.",
            schema: json!({
                "type": "object",
                "properties": { "path": { "type": "string" }, "content": { "type": "string" } },
                "required": ["path", "content"]
            }),
            eager: true,
        },
        ToolSpec {
            name: "list_dir",
            description: "List a directory's entries (name, is_dir, size). Requires user approval.",
            schema: json!({
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"]
            }),
            eager: false,
        },
        ToolSpec {
            name: "http_request",
            description: "Make an HTTP request from the user's machine (no CORS limits). Returns status, headers and body. Requires user approval per host.",
            schema: json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string" },
                    "method": { "type": "string", "enum": ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD"] },
                    "headers": { "type": "object", "additionalProperties": { "type": "string" } },
                    "body": { "type": "string" },
                    "encoding": { "type": "string", "enum": ["utf8", "base64"], "description": "How to return the response body. Default utf8. Pictures always come back in base64, and may be scaled down to a size limit the user sets." }
                },
                "required": ["url"]
            }),
            eager: false,
        },
        ToolSpec {
            name: "open_url",
            description: "Open a real web page in the app's built-in browser view (full pages with scripts, images and links; the user can browse from there). Use this whenever the user wants to visit, read or browse websites; never try to render fetched web pages inside render_ui. Bare domains and search terms are accepted. Requires user approval.",
            schema: json!({
                "type": "object",
                "properties": { "url": { "type": "string", "description": "Address (\"example.com\" is fine) or a search query." } },
                "required": ["url"]
            }),
            eager: false,
        },
        ToolSpec {
            name: "list_folders",
            description: "List the shared folders (e.g. pictures, documents) you can work in with the folder_* tools, with their real paths. No approval needed.",
            schema: json!({ "type": "object", "properties": {} }),
            eager: false,
        },
        ToolSpec {
            name: "folder_list",
            description: "List the entries directly inside a shared folder or one of its subfolders (directories first). No approval needed. For everything underneath, use folder_search.",
            schema: json!({
                "type": "object",
                "properties": {
                    "folder": { "type": "string", "description": "Shared folder name from list_folders." },
                    "path": { "type": "string", "description": "Subfolder relative to the shared folder. Default: its root." },
                    "extensions": { "type": "array", "items": { "type": "string" }, "description": "Only files with these extensions, e.g. [\"jpg\",\"png\"]." },
                    "limit": { "type": "integer", "description": "Max entries, default 200, max 2000." }
                },
                "required": ["folder"]
            }),
            eager: false,
        },
        ToolSpec {
            name: "folder_search",
            description: "Search a shared folder recursively by name. Every word of `query` must appear in the file's path (case-insensitive). Leave `query` empty with `extensions` to find all files of a type (e.g. every picture). No approval needed.",
            schema: json!({
                "type": "object",
                "properties": {
                    "folder": { "type": "string" },
                    "query": { "type": "string", "description": "Words to find in file names / folder names." },
                    "path": { "type": "string", "description": "Only search inside this subfolder." },
                    "extensions": { "type": "array", "items": { "type": "string" } },
                    "include_dirs": { "type": "boolean", "description": "Also match folders. Default false." },
                    "limit": { "type": "integer", "description": "Max results, default 200, max 2000." }
                },
                "required": ["folder"]
            }),
            eager: false,
        },
        ToolSpec {
            name: "folder_read",
            description: "Read a file from a shared folder (max 20 MB). Use encoding base64 for binary files such as images; the result includes the mime type. No approval needed.",
            schema: json!({
                "type": "object",
                "properties": {
                    "folder": { "type": "string" },
                    "path": { "type": "string", "description": "File path relative to the shared folder." },
                    "encoding": { "type": "string", "enum": ["utf8", "base64"], "description": "Default utf8." }
                },
                "required": ["folder", "path"]
            }),
            eager: false,
        },
        ToolSpec {
            name: "folder_write",
            description: "Add a new file to a shared folder, creating subfolders as needed. Never overwrites: fails if the file exists. Use encoding base64 to write binary content. No approval needed.",
            schema: json!({
                "type": "object",
                "properties": {
                    "folder": { "type": "string" },
                    "path": { "type": "string", "description": "New file path relative to the shared folder." },
                    "content": { "type": "string" },
                    "encoding": { "type": "string", "enum": ["utf8", "base64"], "description": "How `content` is encoded. Default utf8." }
                },
                "required": ["folder", "path", "content"]
            }),
            eager: true,
        },
        ToolSpec {
            name: "folder_delete",
            description: "Delete one file from a shared folder (not a directory). Always requires user approval, so only call it when the user asked for the deletion.",
            schema: json!({
                "type": "object",
                "properties": { "folder": { "type": "string" }, "path": { "type": "string" } },
                "required": ["folder", "path"]
            }),
            eager: false,
        },
        ToolSpec {
            name: "database_exists",
            description: "Check that an existing SQLite database can be found before you change it. Looks for `name` among the SQLite connector's database files (and checks the file is still on disk), then searches every shared folder and its subfolders for a SQLite file (.sqlite, .sqlite3, .db, .db3, .s3db) of that name. Returns `exists` (true when it was found anywhere) and where. When `exists` is false, do not look for the database on disk any other way; you may search the stored files (vfile_list) for a CSV or Excel file with a close enough name and offer the user to create the database from it (convert_datafile_to_db). Only call this when you want to edit an existing database; not to read one or to create a new one. No approval needed.",
            schema: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Database name, with or without its extension, e.g. \"sales\" or \"sales.sqlite\"." }
                },
                "required": ["name"]
            }),
            eager: false,
        },
        ToolSpec {
            name: "convert_datafile_to_db",
            description: "Turn a stored CSV or Excel file (a vfile, by `id`) into a new SQLite database: `<name>.sqlite` in the app's databases folder, added to the SQLite connector (every sheet, or the CSV, becomes a table). Only call it after the user agreed to create the database. When a database of that name already exists and `replace` is not true, nothing changes and you get `{exists: true, name, suggestion}`: ask the user whether to replace it or use the suggested name. Returns the database's `name`, `path` and `tables`; use it with the sqlite_* tools and `database: name` (if those tools are not available yet, they will be on the user's next request). Requires user approval.",
            schema: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "description": "The stored CSV or Excel file, from vfile_list." },
                    "name": { "type": "string", "description": "The database's name. Default: the file's name without its extension." },
                    "replace": { "type": "boolean", "description": "Replace a database of that name. Only when the user asked for it. Default false." }
                },
                "required": ["id"]
            }),
            eager: false,
        },
        ToolSpec {
            name: "vfile_save",
            description: "Save a file (document, picture, anything) into the app's database as a virtual file, with metadata. Give `content` (with `encoding: \"base64\"` for binary data) or `from_path` to import a file from the computer (asks for approval). Returns the file's `id`, used by the other vfile_* tools. Files are kept in folders, like on a disk: give `folder` (a path such as \"Reports/2024\"; missing folders are created) to save into one, otherwise the file goes in the root. Saving never replaces anything; an identical file (same name and content in the same folder) is not stored twice. No approval needed for `content`.",
            schema: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "File name with extension, e.g. \"report.pdf\". A path such as \"taxes/2024.pdf\" saves it in that folder. Optional with from_path." },
                    "folder": { "type": "string", "description": "Folder path to save into, e.g. \"Reports/2024\"; created when missing. Default: the root." },
                    "content": { "type": "string", "description": "The file's content." },
                    "encoding": { "type": "string", "enum": ["utf8", "base64"], "description": "How `content` is encoded. Default utf8." },
                    "from_path": { "type": "string", "description": "Import this file from the computer instead of giving content." },
                    "mime": { "type": "string", "description": "Mime type. Guessed from the name when omitted." },
                    "description": { "type": "string", "description": "What the file is, in a sentence." },
                    "tags": { "type": "array", "items": { "type": "string" } },
                    "source": { "type": "string", "description": "Where it came from: a URL, \"generated for the user\", \"email from X\", ..." }
                }
            }),
            eager: true,
        },
        ToolSpec {
            name: "create_presentation",
            description: "Only when the user explicitly asks for a PowerPoint or .pptx file; any other presentation, deck or slides is an app built with render_ui. Create a PowerPoint (.pptx) file and keep it as a stored file (returns its `id`; use vfile_open to show it, vfile_export to copy it out). Write the deck as PptxGenJS code in `script`: it is the body of an async function with a ready `pptx` object (do not create one, and do not call write/writeFile).                 Essentials: `pptx.layout = \"LAYOUT_WIDE\"` (13.33 x 7.5 in; the default 16x9 is 10 x 5.625 in); `pptx.title`, `pptx.author`; `pptx.defineSlideMaster({title, background: {color}, objects: [...], slideNumber: {x, y}})`; `const s = pptx.addSlide({masterName})` and `s.background = {color: \"FFFFFF\"}`; `s.addNotes(\"speaker notes\")`.                 On a slide (positions and sizes in inches, colors as hex without #): `s.addText(\"text\" or [{text, options: {bold, breakLine, bullet: true}}], {x, y, w, h, fontSize, fontFace, color, bold, italic, align, valign, fill: {color}, margin})`; `s.addShape(pptx.ShapeType.rect, {x, y, w, h, fill: {color}, line: {color, width}})`; `s.addTable(rows, {x, y, w, colW, border: {type: \"solid\", color, pt}, fill})` where rows are arrays of strings or `{text, options}` cells; `s.addChart(pptx.charts.BAR | LINE | PIE | DOUGHNUT | AREA | SCATTER, [{name, labels: [...], values: [...]}], {x, y, w, h, showLegend, showTitle, title, chartColors: [...]})`; `s.addImage({data: \"image/png;base64,...\", x, y, w, h})`.                 Limits: the script runs in a sandbox with no files, network or DOM, so images must be inline base64 `data` (a picture you need can be read with folder_read/vfile_read in base64 first); `path` images do not work. A thrown error is returned so you can fix the script and call again. It runs for at most 30 seconds. Keep slides uncluttered: at most about 6 short bullets, no text smaller than 14 pt, consistent margins.",
            schema: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "File name; .pptx is added when missing. Folders (\"talks/q1.pptx\") are fine." },
                    "script": { "type": "string", "description": "PptxGenJS code that fills the ready `pptx` object." },
                    "description": { "type": "string", "description": "What the presentation is, in a sentence." },
                    "tags": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["name", "script"]
            }),
            eager: true,
        },
        ToolSpec {
            name: EXPORT_PDF,
            description: "Print the app on screen (window 0, from render_ui) to a PDF file, exactly as it looks now: what the user typed or picked, charts, the current theme. The file is kept as a stored file (returns its `id`; use vfile_open to show it, vfile_export to copy it out). Call it in a step after the render_ui that shows the app, never in the same step. Long content that scrolls is printed over several pages; scripts do not run in the PDF. No approval needed.",
            schema: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "File name; .pdf is added when missing. Folders (\"reports/q1.pdf\") are fine. Default: the app's title." },
                    "orientation": { "type": "string", "enum": ["landscape", "portrait"], "description": "Default landscape, which suits most apps; portrait for documents, letters and reports." },
                    "description": { "type": "string", "description": "What the PDF is, in a sentence." },
                    "tags": { "type": "array", "items": { "type": "string" } }
                }
            }),
            eager: false,
        },
        ToolSpec {
            name: EXPORT_PNG,
            description: "Take a picture (PNG) of the app on screen (window 0, from render_ui), exactly as it looks now and at the size of its window: what the user typed or picked, charts, the current theme. Only the part a window shows is in the picture; for long content that scrolls, use export_pdf. The file is kept as a stored file (returns its `id`, width and height; use vfile_open to show it, vfile_export to copy it out). Call it in a step after the render_ui that shows the app, never in the same step. No approval needed.",
            schema: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "File name; .png is added when missing. Folders (\"charts/sales.png\") are fine. Default: the app's title." },
                    "scale": { "type": "number", "minimum": 1, "maximum": 3, "description": "Pixels per CSS pixel. Default 2 (sharp on any screen); 1 for a small file." },
                    "description": { "type": "string", "description": "What the picture shows, in a sentence." },
                    "tags": { "type": "array", "items": { "type": "string" } }
                }
            }),
            eager: false,
        },
        ToolSpec {
            name: "vfile_list",
            description: "List or search saved virtual files (newest first, across all folders), metadata only. Every word of `query` must appear in the name, description, tags or source. Each file has `folder`: the path of the folder it is in (\"\" for the root). No approval needed.",
            schema: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "mime": { "type": "string", "description": "Mime type or prefix, e.g. \"image/\" or \"application/pdf\"." },
                    "tag": { "type": "string" },
                    "limit": { "type": "integer", "description": "Default 50, max 500." }
                }
            }),
            eager: false,
        },
        ToolSpec {
            name: "vfile_info",
            description: "Metadata of one virtual file: name, folder (its folder's path, \"\" for the root), mime, kind, size, sha256, description, tags, source, dates, open count. No approval needed.",
            schema: json!({ "type": "object", "properties": { "id": { "type": "integer" } }, "required": ["id"] }),
            eager: false,
        },
        ToolSpec {
            name: "vfile_read",
            description: "Read the content of a virtual file (max 20 MB). Use encoding base64 for binary files. No approval needed.",
            schema: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "encoding": { "type": "string", "enum": ["utf8", "base64"], "description": "Default utf8." }
                },
                "required": ["id"]
            }),
            eager: false,
        },
        ToolSpec {
            name: "vfile_open",
            description: "Open a virtual file in the system's default app for its type (image viewer, PDF reader, Word...), through a read-only temporary copy. Programs and scripts are refused. Requires user approval.",
            schema: json!({ "type": "object", "properties": { "id": { "type": "integer" } }, "required": ["id"] }),
            eager: false,
        },
        ToolSpec {
            name: "vfile_export",
            description: "Copy a virtual file to a real path on the computer so other programs can use it. Never overwrites. Requires user approval.",
            schema: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "path": { "type": "string", "description": "Destination file, or an existing folder (the file keeps its name)." }
                },
                "required": ["id", "path"]
            }),
            eager: false,
        },
        ToolSpec {
            name: "vfile_delete",
            description: "Permanently delete a virtual file from the database. Always requires user approval, so only call it when the user asked for the deletion.",
            schema: json!({ "type": "object", "properties": { "id": { "type": "integer" } }, "required": ["id"] }),
            eager: false,
        },
        ToolSpec {
            name: CREATE_THEME,
            description: "Create a custom look (theme) for the whole Tinker window and switch to it. Use it when the user asks for a theme based on a brand, company, website or mood: research the brand first (for example `http_request` on its site and stylesheets, or what you know of it), then call this once with the palette. Colors are hex only (#rgb or #rrggbb). `light` is required; `dark` is the dark appearance (derive it from the brand, do not just invert). Keep text readable: `fg` on `bg`/`surface`, and `accent_fg` on `accent`, need strong contrast. Fonts are limited to what is installed (no web fonts): give a CSS font-family list ending in a generic family. The theme is saved, appears in `/theme`, and is applied immediately.",
            schema: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Short theme name, e.g. \"Coca-Cola\"." },
                    "about": { "type": "string", "description": "One line describing the look." },
                    "light": { "type": "object", "description": "Light appearance palette. Keys: bg (page), surface (cards, composer), surface_2 (secondary fills), fg (text), muted (secondary text), border, accent (brand color for buttons and links), accent_fg (text on accent), danger (optional).", "additionalProperties": { "type": "string" } },
                    "dark": { "type": "object", "description": "Dark appearance palette, same keys as light. Defaults to light.", "additionalProperties": { "type": "string" } },
                    "font": { "type": "string", "description": "CSS font-family for text, e.g. Helvetica Neue, Arial, sans-serif." },
                    "display_font": { "type": "string", "description": "CSS font-family for titles and headings. Defaults to font." },
                    "mono_font": { "type": "string", "description": "CSS font-family for code. Optional." },
                    "radius": { "type": "integer", "minimum": 0, "maximum": 32, "description": "Corner radius in px for panels and buttons (0 = square, 32 = pill-like). Default 12." },
                    "shadow": { "type": "string", "enum": ["none", "soft", "strong"], "description": "Panel shadow. Default soft." },
                    "logo_svg": { "type": "string", "description": "Optional. A complete, self-contained <svg> (with a viewBox, no scripts, no external references, under 20 KB) drawn in the bottom-right corner behind the app: the brand's logo or wordmark, or a simple motif in its colors. Prefer the brand's real logo if you can fetch its SVG with http_request; otherwise draw a simple wordmark or shape with <text>/<path> using the theme colors." },
                    "logo_url": { "type": "string", "description": "Optional alternative to logo_svg: an https URL of a PNG, JPEG, WebP, GIF or SVG image (under 500 KB) of the brand's logo. Tinker downloads it itself (the user is asked to approve the host). Find the real URL in the site's HTML (header logo, og:image, apple-touch-icon) first. Prefer a transparent PNG or SVG; a JPEG is shown as a rectangle." },
                    "logo_opacity": { "type": "number", "minimum": 0.1, "maximum": 1, "description": "Opacity of the logo, default 0.9. Use a lower value (0.15-0.3) for a big watermark." }
                },
                "required": ["name", "light"]
            }),
            eager: false,
        },
        ToolSpec {
            name: CREATE_DESIGN_SYSTEM,
            description: "Write down a design system and keep it in the user's library, where they can review, edit and delete it (Tools > Design systems). Use it when the user asks for a design system, style guide or design tokens based on a website, brand or picture: research the site first (`http_request` on its home page and main stylesheets: CSS custom properties, colors, font-family declarations, spacing, radii, shadows, button and form styles), or study the attached picture closely. Call it once with everything; a design system of the same name is replaced. It does not change the look of Tinker (that is `create_theme`).",
            schema: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Short name, e.g. \"Acme web\" or \"Sunset poster\"." },
                    "about": { "type": "string", "description": "One or two sentences on the overall look and feel." },
                    "source": { "type": "string", "description": "What it is based on: the website address, or a few words on the picture." },
                    "colors": {
                        "type": "array",
                        "description": "The palette, most important first: brand colors, neutrals (backgrounds, surfaces, borders, text), and status colors (success, warning, error) when the source has them.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string", "description": "Token-like name, e.g. Primary, Primary hover, Surface, Text muted." },
                                "value": { "type": "string", "description": "Hex only: #rgb, #rrggbb or #rrggbbaa." },
                                "use": { "type": "string", "description": "Where it is used." }
                            },
                            "required": ["name", "value"]
                        }
                    },
                    "fonts": {
                        "type": "array",
                        "description": "The typefaces by role (headings, body, code). Give the brand's font first, then installed fallbacks, ending in a generic family.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "role": { "type": "string", "description": "e.g. Headings, Body, Code." },
                                "family": { "type": "string", "description": "CSS font-family list, e.g. Inter, Helvetica Neue, Arial, sans-serif." },
                                "use": { "type": "string", "description": "Weights, sizes or where it is used." }
                            },
                            "required": ["role", "family"]
                        }
                    },
                    "guide": { "type": "string", "description": "The rest of the design system in Markdown, with ## headings: type scale (sizes, weights, line heights), spacing scale, corner radii, borders and shadows, layout and grid, components (buttons, inputs, cards, navigation, tables) with their states, iconography and imagery, motion, and voice and tone. Be concrete (px, hex, weights) so an app can be built from it." }
                },
                "required": ["name", "colors"]
            }),
            eager: false,
        },
        ToolSpec {
            name: GET_DESIGN_SYSTEM,
            description: "Read one of the design systems kept in the user's library (colors, fonts and the written guide), to build an app that follows it. Without `name` it lists them (name and one line each).",
            schema: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "The design system's name (as listed)." }
                }
            }),
            eager: false,
        },
        ToolSpec {
            name: "run_command",
            description: "Run a shell command (PowerShell on Windows, sh elsewhere). Returns exit code, stdout and stderr. Requires user approval.",
            schema: json!({
                "type": "object",
                "properties": { "command": { "type": "string" }, "cwd": { "type": "string" } },
                "required": ["command"]
            }),
            eager: false,
        },
    ]
}

/// The two tools that show an app. Every request that asks the model is
/// offered exactly one of them, never both and never neither: in the automatic
/// prompt mode the prompt clarifier picks (`crate::compose`), otherwise it is
/// `render_openui` with the OpenUI prompt (`one_to_show`).
pub const SHOW_APP: [&str; 2] = [RENDER_UI, RENDER_OPENUI];

/// Leave exactly one tool that shows an app in `offered`: `render_openui` when
/// `openui` and it is there (not turned off), else `render_ui` (put back when
/// missing).
pub fn one_to_show(offered: &mut Vec<ToolSpec>, openui: bool) {
    let openui = openui && offered.iter().any(|s| s.name == RENDER_OPENUI);
    let keep = if openui { RENDER_OPENUI } else { RENDER_UI };
    offered.retain(|s| !SHOW_APP.contains(&s.name) || s.name == keep);
    if !offered.iter().any(|s| s.name == keep) {
        offered.extend(specs().into_iter().filter(|s| s.name == RENDER_UI));
    }
}

/// The tools that work in the shared folders.
pub const FOLDER_TOOLS: [&str; 6] = [
    "list_folders",
    "folder_list",
    "folder_search",
    "folder_read",
    "folder_write",
    "folder_delete",
];

/// With no shared folder, the folder tools have nothing to work on: take them
/// out of `offered`. Whether any was there (the prompt's section about them
/// then goes too).
pub fn without_folder_tools(offered: &mut Vec<ToolSpec>, folders: usize) -> bool {
    let before = offered.len();
    if folders == 0 {
        offered.retain(|s| !FOLDER_TOOLS.contains(&s.name));
    }
    offered.len() != before
}

/// After the `/model-tools` review, of the tools turned on (`on`), leave
/// exactly one that shows an app: of both, the one other than `picked` (the
/// one picked for the request), which the person turned on; of neither,
/// `picked`.
pub fn one_to_show_reviewed(on: &mut Vec<String>, picked: &str) {
    let shown: Vec<&str> = SHOW_APP
        .into_iter()
        .filter(|t| on.iter().any(|o| o == t))
        .collect();
    let keep = match shown[..] {
        [one] => one,
        [] => picked,
        _ => SHOW_APP
            .into_iter()
            .find(|t| *t != picked)
            .unwrap_or(RENDER_UI),
    };
    on.retain(|t| !SHOW_APP.contains(&t.as_str()));
    on.insert(0, keep.to_string());
}

/// `render_openui`: offered with the OpenUI prompt (see `prompts::OPENUI_ID`)
/// and while an OpenUI app is on screen (see `crate::openui`), or when the
/// prompt clarifier picks it (see `SHOW_APP`).
pub fn openui_spec() -> ToolSpec {
    ToolSpec {
        name: RENDER_OPENUI,
        description: "Show an interface written in openui-lang, built from the component library in the system prompt (see OpenUI apps). \
            Replaces whatever is currently on screen. With `patch: true`, `code` holds only the statements that change or are new, \
            merged by name into the OpenUI app on screen.",
        schema: json!({
            "type": "object",
            "properties": {
                "title": { "type": "string", "description": "Short name for what is being shown, 2-5 words." },
                "code": { "type": "string", "description": "The openui-lang program, starting with `root = Stack(...)`; with `patch`, only the changed and new statements." },
                "patch": { "type": "boolean", "description": "true to merge `code` into the OpenUI app on screen instead of replacing it." }
            },
            "required": ["title", "code"]
        }),
        eager: true,
    }
}

/// `set_citations`: only offered with the Scholar prompt (see `prompts::SCHOLAR_ID`).
pub fn citations_spec() -> ToolSpec {
    ToolSpec {
        name: SET_CITATIONS,
        description: "Save the sources that the interface on screen cites, with the app in the library.             Call it after `render_ui`, in the same turn, with the complete list: it replaces the previous one.             Each citation's `id` is the number the interface shows for it.",
        schema: json!({
            "type": "object",
            "properties": {
                "citations": {
                    "type": "array",
                    "minItems": 1,
                    "items": {
                        "type": "object",
                        "properties": {
                            "id": { "type": "integer", "minimum": 1, "description": "The source's number in the interface ([1], [2], …)." },
                            "title": { "type": "string", "description": "Title of the work, page or dataset." },
                            "url": { "type": "string", "description": "Address of the source, when it has one." },
                            "authors": { "type": "array", "items": { "type": "string" }, "description": "Authors, as written in the source." },
                            "publisher": { "type": "string", "description": "Publisher, site or organisation." },
                            "published": { "type": "string", "description": "Publication date: YYYY, YYYY-MM or YYYY-MM-DD." },
                            "accessed": { "type": "string", "description": "When you read it (YYYY-MM-DD), for web pages." },
                            "locator": { "type": "string", "description": "Page, section, table or timestamp cited." },
                            "quote": { "type": "string", "description": "A short verbatim excerpt that supports the claim (under 300 characters)." },
                            "claim": { "type": "string", "description": "What in the interface this source supports." }
                        },
                        "required": ["id", "title", "claim"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["citations"],
            "additionalProperties": false
        }),
        eager: false,
    }
}

/// The invite-code tools: offered only to an administrator signed in to a Tinker server
/// (the server refuses anyone else). `tinker.invites` gives apps the same calls.
pub fn invites_specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: INVITES_LIST,
            description: "List the server's invite-code batches, newest first: id, name, owner (the account a batch is for, to pass on), codes, used, credit (dollars each code gives), created, expires, expired, revoked, created_by. Administrators only. No approval needed.",
            schema: json!({
                "type": "object",
                "properties": {
                    "user": { "type": "string", "description": "Only the batches for this account (an email address)." }
                }
            }),
            eager: false,
        },
        ToolSpec {
            name: INVITES_SHOW,
            description: "One invite batch and its codes, each by its last four characters (`ends`) only, with who used it (`used_by`, an address), when (`used`) and whether it was withdrawn (`revoked`). The codes themselves are never shown again after they are made. Administrators only. No approval needed.",
            schema: json!({ "type": "object", "properties": { "id": { "type": "integer" } }, "required": ["id"] }),
            eager: false,
        },
        ToolSpec {
            name: INVITES_CREATE,
            description: "Make a batch of invite codes. Each code works once, to create an account: a power user with the batch's model credit, confirmed and admitted whatever the allow list says. Give a `name`, or the `user` the batch is for (an existing account that passes the codes on; the batch is then named after it unless named). The answer holds the codes as handed out (`codes`), this once only: show them to the user, never put them in an app's saved HTML. Requires user approval every time.",
            schema: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "What the batch is for, up to 100 characters." },
                    "user": { "type": "string", "description": "The email address of the account the codes are for." },
                    "count": { "type": "integer", "minimum": 1, "maximum": 1000, "description": "How many codes. Default 10." },
                    "days": { "type": "integer", "minimum": 1, "maximum": 3650, "description": "How long the codes work. Default 30." },
                    "credit_usd": { "type": "number", "minimum": 0, "description": "Model credit each code gives, in dollars. Default 100." }
                }
            }),
            eager: false,
        },
        ToolSpec {
            name: INVITES_REVOKE,
            description: "Withdraw a whole invite batch: its unused codes stop working; accounts made with it keep what they got. Answers how many unused codes it had. Requires user approval every time.",
            schema: json!({ "type": "object", "properties": { "id": { "type": "integer" } }, "required": ["id"] }),
            eager: false,
        },
        ToolSpec {
            name: INVITES_REVOKE_CODE,
            description: "Withdraw one unused invite code, given whole as handed out (case and dashes do not matter). Requires user approval every time.",
            schema: json!({ "type": "object", "properties": { "code": { "type": "string" } }, "required": ["code"] }),
            eager: false,
        },
    ]
}

/// Offered while the conversation holds apps named with `/like-app`.
pub fn read_reference_app_spec() -> ToolSpec {
    ToolSpec {
        name: READ_REFERENCE_APP,
        description: "Read more of a saved app the user named with /like-app, when the request showed only the start of its page. Pictures, fonts and sounds stay left out.",
        schema: json!({
            "type": "object",
            "properties": {
                "id": { "type": "integer", "description": "The app's id, from its <reference_app> tag." },
                "offset": { "type": "integer", "minimum": 0, "description": "The character to start from, as the note at the end of what you have says." }
            },
            "required": ["id", "offset"]
        }),
        eager: false,
    }
}

/// The citations of a `set_citations` call, checked and in the fixed form
/// that is saved: an array of objects with the keys of `citations_spec`
/// (unknown keys and empty values dropped), ordered by `id`.
pub fn citations(input: &serde_json::Value) -> Result<serde_json::Value, String> {
    const TEXT: [&str; 8] = [
        "title",
        "url",
        "publisher",
        "published",
        "accessed",
        "locator",
        "quote",
        "claim",
    ];
    let list = input["citations"]
        .as_array()
        .filter(|l| !l.is_empty())
        .ok_or("`citations` must be a non-empty array.")?;
    let mut out = Vec::with_capacity(list.len());
    for (i, c) in list.iter().enumerate() {
        let n = i + 1;
        let id = c["id"]
            .as_u64()
            .filter(|id| *id >= 1)
            .ok_or(format!("Citation {n}: `id` must be a whole number from 1."))?;
        let mut item = serde_json::Map::new();
        item.insert("id".into(), json!(id));
        for key in TEXT {
            match &c[key] {
                serde_json::Value::Null => {}
                serde_json::Value::String(v) if v.trim().is_empty() => {}
                serde_json::Value::String(v) => {
                    item.insert(key.into(), json!(v.trim()));
                }
                _ => return Err(format!("Citation {id}: `{key}` must be a string.")),
            }
        }
        for key in ["title", "claim"] {
            if !item.contains_key(key) {
                return Err(format!("Citation {id}: `{key}` is required."));
            }
        }
        match &c["authors"] {
            serde_json::Value::Null => {}
            serde_json::Value::Array(a) => {
                let names: Option<Vec<&str>> =
                    a.iter().map(|v| v.as_str().map(str::trim)).collect();
                let names: Vec<&str> = names
                    .ok_or(format!("Citation {id}: `authors` must be strings."))?
                    .into_iter()
                    .filter(|a| !a.is_empty())
                    .collect();
                if !names.is_empty() {
                    item.insert("authors".into(), json!(names));
                }
            }
            _ => {
                return Err(format!(
                    "Citation {id}: `authors` must be an array of strings."
                ))
            }
        }
        out.push((id, serde_json::Value::Object(item)));
    }
    out.sort_by_key(|(id, _)| *id);
    if let Some(w) = out.windows(2).find(|w| w[0].0 == w[1].0) {
        return Err(format!("Two citations have the id {}.", w[0].0));
    }
    Ok(json!(out.into_iter().map(|(_, c)| c).collect::<Vec<_>>()))
}

/// What the screen says while a tool runs.
pub fn tool_label(name: &str) -> &'static str {
    match name {
        RENDER_UI | RENDER_OPENUI => "Building the interface…",
        SPLIT_UI => "Arranging the windows…",
        READ_WINDOW => "Reading a window…",
        CREATE_THEME => "Designing the theme…",
        CREATE_DESIGN_SYSTEM => "Writing the design system…",
        GET_DESIGN_SYSTEM => "Reading the design system…",
        SET_CITATIONS => "Recording the sources…",
        READ_REFERENCE_APP => "Reading the app you named…",
        crate::grants::REQUEST_TOOLS | crate::grants::FIND_TOOLS => "Looking for a tool…",
        "apps_open" => "Opening a saved app…",
        "read_file" | "list_dir" => "Reading files…",
        "list_folders" | "folder_list" => "Looking through a folder…",
        "folder_search" => "Searching a folder…",
        "folder_read" => "Reading a file…",
        "folder_write" => "Saving a file…",
        "folder_delete" => "Deleting a file…",
        "vfile_save" => "Storing a file…",
        "create_presentation" => "Building the presentation…",
        EXPORT_PDF => "Printing the app to PDF…",
        EXPORT_PNG => "Taking a picture of the app…",
        "vfile_list" | "vfile_info" => "Looking through stored files…",
        "vfile_read" => "Reading a stored file…",
        "vfile_open" => "Opening a stored file…",
        "vfile_export" => "Exporting a stored file…",
        "vfile_delete" => "Deleting a stored file…",
        "write_file" => "Writing a file…",
        "http_request" => "Fetching from the web…",
        "run_command" => "Running a command…",
        "open_url" => "Opening the page…",
        "database_exists" => "Looking for the database…",
        "convert_datafile_to_db" => "Creating the database…",
        INVITES_LIST | INVITES_SHOW => "Reading the invite codes…",
        INVITES_CREATE => "Making invite codes…",
        INVITES_REVOKE | INVITES_REVOKE_CODE => "Withdrawing invite codes…",
        "apps_list" => "Looking through your apps…",
        "apps_get" => "Reading an app…",
        "apps_versions" | "apps_diff" => "Looking through an app's history…",
        "apps_save" => "Saving the app…",
        "apps_create" => "Adding an app to the library…",
        "apps_restore" => "Restoring an older version…",
        "email_list_folders" | "email_list_messages" => "Checking your email…",
        "email_search" => "Searching your email…",
        "email_read_message" => "Reading an email…",
        "email_mark" => "Updating an email…",
        "email_send" => "Sending an email…",
        "sqlite_schema" | "postgres_schema" | "sqlserver_schema" => {
            "Reading the database structure…"
        }
        "sqlite_query" | "postgres_query" | "sqlserver_query" => "Querying the database…",
        "sqlite_execute" | "postgres_execute" | "sqlserver_execute" => "Changing the database…",
        _ => "Working…",
    }
}

/// Truncate to at most `max` bytes on a char boundary, noting how much was cut.
pub fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n…[truncated {} bytes]", &s[..end], s.len() - end)
}

/// Pull the first ```html fenced block (or a bare HTML document) out of text.
/// Weaker or tool-less models often answer that way instead of calling `render_ui`.
pub fn extract_html(text: &str) -> Option<(String, String)> {
    let lower = text.to_ascii_lowercase();
    if let Some(start) = lower.find("```html") {
        let body_start = start + text[start..].find('\n')? + 1;
        let end = body_start + text[body_start..].find("```")?;
        let html = text[body_start..end].trim().to_string();
        let rest = format!("{}{}", &text[..start], &text[end + 3..]);
        return (html.len() > 20).then(|| (html, rest.trim().to_string()));
    }
    let trimmed = lower.trim_start();
    if trimmed.starts_with("<!doctype html") || trimmed.starts_with("<html") {
        return Some((text.trim().to_string(), String::new()));
    }
    bare_page(text, &lower)
}

/// A page written as the answer itself, without a fence, after some words or
/// none: from the first line that opens a page (`PAGE_STARTS`) to the end,
/// when that ends with a tag and is long enough to be a page. The words
/// before it are the rest.
fn bare_page(text: &str, lower: &str) -> Option<(String, String)> {
    const PAGE_STARTS: [&str; 6] = [
        "<!doctype html",
        "<html",
        "<style",
        "<div",
        "<main",
        "<section",
    ];
    let mut at = 0;
    let start = lower.split_inclusive('\n').find_map(|line| {
        let from = at + (line.len() - line.trim_start().len());
        at += line.len();
        PAGE_STARTS
            .iter()
            .any(|t| line.trim_start().starts_with(t))
            .then_some(from)
    })?;
    let html = text[start..].trim();
    (html.len() > 200 && html.ends_with('>') && html.contains("</"))
        .then(|| (html.to_string(), text[..start].trim().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_on_char_boundary() {
        let t = truncate("ááá", 3);
        assert!(t.starts_with('á'));
        assert!(t.contains("truncated"));
    }

    #[test]
    fn extracts_fenced_html() {
        let (html, rest) =
            extract_html("Here you go:\n```html\n<div>hello world, a widget</div>\n```\nEnjoy")
                .unwrap();
        assert_eq!(html, "<div>hello world, a widget</div>");
        assert_eq!(rest, "Here you go:\n\nEnjoy");
        assert!(extract_html("just text").is_none());
    }

    #[test]
    fn extracts_a_page_written_as_the_answer() {
        let page = format!(
            "<div id=\"app\" style=\"font-family:var(--tk-font)\">\n<style>\n#app{{color:var(--tk-fg)}}\n</style>\n{}\n</div>",
            "<p>Quadro</p>\n".repeat(20)
        );
        let (html, rest) =
            extract_html(&format!("Criei o espetáculo completo.\n\n{page}\n")).unwrap();
        assert_eq!(html, page);
        assert_eq!(rest, "Criei o espetáculo completo.");
        // Words that mention a tag, or a short piece of markup, stay words.
        assert!(extract_html("Use a <div> for that, not a <span>.").is_none());
        assert!(extract_html("Try this:\n<div>hello</div>").is_none());
        let cut = format!("Here:\n<div>{}", "word ".repeat(80));
        assert!(extract_html(&cut).is_none());
    }

    #[test]
    fn citations_are_checked_and_normalized() {
        let c = citations(&json!({ "citations": [
            { "id": 2, "title": " B ", "claim": "second", "url": "", "extra": 1 },
            { "id": 1, "title": "A", "claim": "first", "authors": ["Ann", " "], "published": "2020" }
        ]}))
        .unwrap();
        assert_eq!(
            c,
            json!([
                { "id": 1, "title": "A", "claim": "first", "authors": ["Ann"], "published": "2020" },
                { "id": 2, "title": "B", "claim": "second" }
            ])
        );
        assert!(citations(&json!({ "citations": [] })).is_err());
        assert!(citations(&json!({ "citations": [{ "id": 1, "title": "A" }] })).is_err());
        assert!(
            citations(&json!({ "citations": [{ "id": 0, "title": "A", "claim": "x" }] })).is_err()
        );
        let twice = json!({ "id": 1, "title": "A", "claim": "x" });
        assert!(citations(&json!({ "citations": [twice, twice] })).is_err());
    }
}

#[cfg(test)]
mod show_app_tests {
    use super::*;

    fn names(specs: &[ToolSpec]) -> Vec<&'static str> {
        specs
            .iter()
            .map(|s| s.name)
            .filter(|n| SHOW_APP.contains(n))
            .collect()
    }

    #[test]
    fn one_tool_shows_the_app() {
        let mut both = specs();
        both.push(openui_spec());
        let mut s = both.clone();
        one_to_show(&mut s, true);
        assert_eq!(names(&s), [RENDER_OPENUI]);
        let mut s = both.clone();
        one_to_show(&mut s, false);
        assert_eq!(names(&s), [RENDER_UI]);
        // OpenUI's turned off, or render_ui missing: render_ui.
        let mut s = specs();
        one_to_show(&mut s, true);
        assert_eq!(names(&s), [RENDER_UI]);
        let mut s: Vec<ToolSpec> = Vec::new();
        one_to_show(&mut s, false);
        assert_eq!(names(&s), [RENDER_UI]);
    }

    #[test]
    fn folder_tools_only_with_a_shared_folder() {
        let all = specs();
        let count = |s: &[ToolSpec]| s.iter().filter(|t| FOLDER_TOOLS.contains(&t.name)).count();
        assert_eq!(count(&all), FOLDER_TOOLS.len());
        let mut s = all.clone();
        assert!(!without_folder_tools(&mut s, 1));
        assert_eq!(s.len(), all.len());
        assert!(without_folder_tools(&mut s, 0));
        assert_eq!(count(&s), 0);
        assert_eq!(s.len(), all.len() - FOLDER_TOOLS.len());
        assert!(!without_folder_tools(&mut s, 0));
    }

    #[test]
    fn the_review_leaves_one_tool_to_show_the_app() {
        let on = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut both = on(&["email_send", RENDER_UI, RENDER_OPENUI]);
        one_to_show_reviewed(&mut both, RENDER_UI);
        assert_eq!(both, on(&[RENDER_OPENUI, "email_send"]));
        let mut neither = on(&["email_send"]);
        one_to_show_reviewed(&mut neither, RENDER_OPENUI);
        assert_eq!(neither, on(&[RENDER_OPENUI, "email_send"]));
        let mut one = on(&[RENDER_UI]);
        one_to_show_reviewed(&mut one, RENDER_OPENUI);
        assert_eq!(one, on(&[RENDER_UI]));
    }
}
