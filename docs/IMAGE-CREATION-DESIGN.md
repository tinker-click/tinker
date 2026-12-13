# Design: creating images

Status: design, not implemented (2026-11-09).

## 1. Goal

Let a request make pictures: a picture on its own ("a logo for my bakery", "a watercolour of Lisbon"),
pictures inside an app ("a memory game with animal pictures", "a recipe app with photos"), and later
pictures an app makes while it runs (a sticker maker, a storybook).

Today none of this exists. The widget CSP allows only `data:` and `blob:` pictures, the prompt tells
the model remote images are blocked, and no provider we use for the main model (Anthropic by default)
generates images.

## 2. The key idea: a tool, with the clarifier as a shortcut

Image generation is a **model tool**, `create_image`. The clarifier never decides on its own whether a
person gets pictures; it only makes the common cases cheaper and better aimed, in the two ways it
already works:

1. **A tool section.** A new block, `core/prompts/blocks/images.md`, marked
   `<!-- tools: create_image -->`, is picked up by `clarify::tool_sections`. `pick_tools` (manual mode)
   and `compose` (automatic mode) then offer the tool only to requests that need it. This covers apps
   that need pictures, which will be the most common case. Without a clarifier, or without an answer in
   1.2 s, the fallback offers every tool, so the model can still call it.
2. **A route, `Route::Image`**, for requests where the picture is the whole point. It gets a small
   Image prompt (like Chat): only `create_image` and the stored-file tools, and the result is shown in a
   built-in viewer (§7) instead of HTML the model writes.

The main model stays in charge of the image model: it rewrites the prompt, picks the aspect and
whether the background is see-through, works in the person's language, and turns refinements ("make
the sky darker") into a new call with `from: [last id]`. Its cost is small next to the picture's.

### Routing

```
Route::Image  "A picture to make or change: an illustration, a photo, a logo, an icon, a drawing,
               a poster, a wallpaper. The picture itself is what is wanted, not an app"
Route::App    (unchanged, plus) "... including apps that show pictures"
```

- `Routing::Image` behaves like `Routing::Chat`: Jev is asked again on each request, so "now turn it
  into a poster app" can move the conversation to `App`.
- Its own threshold, `IMAGE_SURE = 0.6`, above `ROUTE_SURE`: a wrong Image route spends money. Below
  it the request goes to `App`, where the tool is still offered when its section scores.
- `/image` forces the route, as `/scholar` and `/open-ui` do, and joins `Decided`.
- An image already on screen (the viewer) keeps the route for refinements, as `openui_on_screen` does.

The decisions go to the `/debug` feed's `routing` and `tools` events as today.

## 3. The image client (`core/src/images/`)

Image generation does not fit `llm::Client`: it is not streamed (or streams only partial pictures), the
answer is bytes, and it is priced per picture. It gets its own small module next to `llm/`, behind
the `llm` feature so iOS and Android get it through `tinker-ffi`:

```rust
pub struct ImageRequest {
    pub prompt: String,
    pub aspect: Aspect,            // Square, Portrait, Landscape, Wide
    pub quality: Quality,          // Draft, Standard, High
    pub transparent: bool,
    pub count: u8,                 // 1..=4
    pub inputs: Vec<Picture>,      // edits and references
    pub mask: Option<Picture>,
}
pub struct ImageResult {
    pub images: Vec<Generated>,    // bytes, mime, width, height
    pub revised_prompt: Option<String>,
    pub usage: ImageUsage,         // pictures, size, quality; tokens where the provider counts them
}
#[async_trait]
pub trait ImageBackend {
    async fn create(&self, req: &ImageRequest, cancel: &Cancel) -> Result<ImageResult, ImageError>;
}
pub enum ImageError { Refused(String), RateLimited, Account, Rejected, Network, Timeout, Bad }
```

Backends, one file each:

| Backend | API | Notes |
|---|---|---|
| `openai.rs` | OpenAI images API (generations, edits) | strong at edits and text in pictures |
| `gemini.rs` | Gemini image output | conversational edits |
| `openrouter.rs` | chat completions with image output | one key for several image models |
| `local.rs` (later) | ComfyUI or stable-diffusion.cpp | no cost, slow without a GPU |

The exact request shapes are to be checked against each provider's current docs before writing them.
`Aspect` and `Quality` map to each provider's sizes, so the model and the tool never name pixel sizes.

## 4. The image login

Built like the clarifier login (`docs/CLARIFIER-DESIGN.md` §5), so it has the same lifecycle:

- **Server**: an `image_logins` table (`name`, `provider`, `endpoint`, `api_key` sealed, `model`,
  `enabled`, `is_default`), `users.image_login_id`, `GET /v1/image-login` (404 when there is none, it is
  off, or the person's plan gives no images), and `tinker-cli image-login add|update|remove|default|assign|enable|disable|test`,
  with a matching tab in `tinker-tui`.
- **Desktop**: Model > Image Login… (`/image-login`, `/image-logout`) for a local library or for people
  who bring their own key; the key in the OS keychain, the rest in `config.toml`. It wins over the
  server's for whoever may change the model.
- **Client**: `ImageLogin` in `store/src/api.rs` (a `Debug` that never prints the key), held in
  `AppState` in memory, filled where `model_login` is filled and emptied on sign-out.
- A separate login, not a field of the model login: the image model's provider is usually not the main
  model's, and either can be turned off alone.
- With no image login, `create_image` is not offered and `Route::Image` is not asked about.

## 5. Proxy and metering

The largest new piece. `llm_proxy::route` today refuses everything but chat calls, and
`model_prices` knows only token prices.

- **Routes**: `route()` learns the image paths of the supported providers. `user` accounts reach them
  through the proxy as for chat (`llm_proxy::charged`); the others are handed the key, or a temporary
  key once ACCOUNT-LIMITS-DESIGN is built.
- **Prices per picture**:
  ```sql
  CREATE TABLE IF NOT EXISTS image_prices (
      model   TEXT NOT NULL,
      since   INTEGER NOT NULL,
      size    TEXT NOT NULL,       -- square | portrait | landscape | wide
      quality TEXT NOT NULL,       -- draft | standard | high
      price   INTEGER NOT NULL,    -- millionths of a dollar per picture
      PRIMARY KEY (model, since, size, quality)
  );
  ```
  For providers that price picture tokens, the administrator enters the per-picture price their docs
  give for each size and quality; an edit's input pictures are added at the token price if needed.
- **Usage**: `model_usage` gets `kind TEXT NOT NULL DEFAULT 'text'` and `images INTEGER NOT NULL DEFAULT 0`.
  `model_recent` keeps the prompt as it does for chat.
- **Checked before, not estimated after.** A picture costs from about a cent to about 25¢, so the proxy
  refuses (`402`, kind `credit`) when the balance is under the worst-case price of the call
  (`count` × price) before forwarding, and charges the real count when the answer comes back. A call
  that gets no pictures costs nothing.
- **Limits**: `images_per_day` in `limit_profiles` (ACCOUNT-LIMITS-DESIGN), counted from `model_usage`.
- `/stats` and the Billing tab show pictures apart from tokens.

## 6. Storing pictures: stored files

`export_png` already stores what it makes in the stored files, and so does `create_image`. It returns
`{id, name, mime, width, height}` for each picture, never the bytes, so a picture costs the main
model a few tokens. From the stored files we get, with no new code:

- folders (`Images/` by default, or the `folder` the model gives), search, `/files`;
- `description` = the prompt as sent, `tags`, `source = "generated:<provider>/<model>"`;
- syncing with the server through `ApiStore`, and `/export-all`;
- apps load pictures with `tinker.files.read(id, {encoding: "base64"})`, so `publish::referenced_ids`
  finds them and `publish::embed` carries them into published pages.

New:

- **WebP by default** (quality about 85, transparency kept). The `new` trust level has 10 MB of storage,
  which is about five PNGs. Converting happens where the bytes arrive (the Rust side of each app, so
  the shared code in core).
- **Where a picture came from**: `parent_id` (the picture it was edited from) and `generator` (model,
  aspect, quality, revised prompt) in a JSON column on `vfiles`, shown in `/files` info.
- Storage quotas are checked before calling the provider, so no one pays for a picture that cannot be
  kept.

## 7. The tool, approvals and showing the result

### `create_image`

```jsonc
{
  "prompt": "string",                         // in English, written by the model
  "aspect": "square|portrait|landscape|wide", // default square
  "quality": "draft|standard|high",           // default standard
  "transparent": false,                       // icons, sprites, logos
  "count": 1,                                 // 1..4
  "from": [47],                               // stored-file ids to edit or follow
  "folder": "Images/Bakery",
  "name": "logo"
}
```

Spec in `core/src/tools.rs`, parsing and approval wording in `src-tauri/src/tools/sysop.rs`
(`SysOp::CreateImage`), the work in `src-tauri/src/tools/exec/images.rs`, a row in
`docs/Model-Tools.md` and a switch in `/model-tools`.

- **Approval**: asked once per session, naming the image provider and the price per picture (or
  "free" for an own key or a local backend). Every call shows its count and price in the chatter box.
- **Time**: 10 to 60 s a picture. The tool emits `agent://image` progress events (started, partial
  picture where the provider streams them, done), Esc cancels the call, and several pictures run in
  parallel.
- **Refusals**: a provider's safety refusal comes back as text in the tool result (`ImageError::Refused`),
  so the model explains it instead of retrying.
- The main model does not see the picture by default. An option `look: true` adds a small thumbnail as
  an image block to the tool result, for the cases where checking the result matters (sprites that must
  line up); it costs about 1,500 input tokens.

### The viewer (`Route::Image`)

A fixed page provided by the host, built and served like the OpenUI renderer, not written by the
model. The model ends its turn with `show_images { ids: [...] }`, and the page shows the pictures, the
prompt, and buttons for variations, Save as (`vfile_export`) and Make an app with it (a follow-up
request on the App route that names the ids).

It is saved to the library as an ordinary app whose HTML points at the pictures' ids, so versions (each
refinement is one), the gallery picture, sharing, sending and publishing work unchanged.

### The prompt block

`core/prompts/blocks/images.md`, in every recipe that offers tools:

- when to make a picture and when to draw it in code (charts, simple shapes and icons stay SVG or
  canvas: free and instant);
- writing the image prompt: subject, style, composition, light, text to render in quotes;
- one `create_image` call with `count` for a set of matching pictures, `transparent` for sprites and
  logos, reusing ids instead of making the same picture twice;
- how an app shows a picture (`tinker.files.read`), already in `stored-files.md`.

## 8. Apps that make pictures (`tinker.images`)

`tinker.images.create({prompt, aspect, transparent, count})` in `widget_runtime.js` becomes a bridge
call, then the same `SysOp::CreateImage`, with the same approval and metering. It returns the ids.
`publish.rs`'s check lists it among the parts of `window.tinker` that do not work on the web: a
visitor would spend the owner's credit. iOS and Android answer it through `tinker-ffi`.

## 9. Mobile

The client, the tool, the prompt block and the routing are in core, so iOS and Android need only:
fetching the image login next to `modelLogin()`, the progress events, the viewer (a native view or the
same page in a web view), and Save to Photos.

## 10. Privacy, safety and policy

- Prompts, and the pictures sent for edits, go to one more third party. The terms and privacy policy
  must name the image provider before a login is switched on; a server without an image login sends
  nothing new.
- Providers apply their own moderation; we add none, but count refusals in `/debug` and error reports.
- Pictures people drop on the message box and then ask to edit are sent to the image provider; the
  approval says so.
- Publishing: `publish::clean` strips picture metadata, which also removes the provenance (C2PA)
  some providers attach. Open question 2.

## 11. Phases

1. **Pictures in apps.** The core client with one backend, the image login (server, CLI, desktop),
   proxy routes and per-picture metering, `create_image` and its prompt block, stored files with WebP
   and where each came from. Apps with pictures work, and so does publishing them.
2. **Pictures on their own.** `Route::Image`, `/image`, the viewer and `show_images`, saving to the
   library, edits and variations.
3. **More.** `tinker.images` for apps, mobile, a coach rule for vague picture requests ("a logo":
   style, aspect, mood), partial pictures while they stream, the local backend, an eval set of picture
   and not-picture requests for the route (`eval/`).

## Open questions

1. Which provider is the default image login?
2. Keep provenance metadata on generated pictures when publishing, or strip it as for every picture?
3. Charge the provider's price as it is, or with a margin?
4. Should published apps and gallery entries with generated pictures go to review at every trust level?
5. Should `Route::Image` be asked about only on the first request and while it holds (as Chat), or on
   every request of a conversation with an app on screen too ("add a picture of a cat to this")? As
   designed, the second case is left to the tool section on the App route.
