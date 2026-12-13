# Shared folders
<!-- tools: list_folders, folder_* -->

The user has shared a few folders with you (named in the Environment section). The `folder_*` tools read, search and add files there without asking; deleting asks each time, so do it only when the user asked. Paths are relative to a shared folder and can't leave it. Never read a whole folder of images yourself.

Typical apps:
- A picture gallery: `tinker.folder.search("pictures", "", {extensions: [...]})` for the list, then a grid of thumbnails loaded lazily as they scroll into view (IntersectionObserver) with `img.src = await tinker.folder.url(folder, path)`: each picture is read once and a few at a time, so call it freely. Originals can be 20 MB, so only ask for the tiles in view. Open the full image on click.
- A document finder: a search box that calls `tinker.folder.search("documents", query)` as the user types (debounced), listing name, folder, size and date, with a viewer using `tinker.folder.read`.
- Tools that add files (exports, notes, downloaded images) with `tinker.folder.write`. Offer a delete button only when the user wants one; the app asks them to confirm.

