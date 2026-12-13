// Find and replace in View source's code: every match of a search marked, the current one marked more strongly
// and scrolled into view; replacing one or all of them edits the code as typing does. The desktop card (ui/js/commands/view-source.js), Android's page (android/viewsource,
// copied in by Gradle) and iOS's page (ViewSource.swift, from Runtime/find.js) all use this file as it is;
// iOS inlines it with "export function" made "function", so it exports functions only and imports nothing.
//
// Marks are CSS highlights (`::highlight(find-all)` and `::highlight(find-current)`), which leave the code's
// DOM alone, so it stays editable and its coloring stays. Where they are missing, the current match is
// still scrolled to, unmarked. The matches are static ranges, which the browser does not keep up to date as the
// code is edited (thousands of live ones would slow every keystroke); refresh() finds them again after an edit.

/** A finder over the text in `pre`. `scroller` is what scrolls the code (or the page itself); `keepClear`
 *  is the room on the left the line numbers cover, in pixels (or a function giving it); `type` puts text in
 *  place of the selection as typing does (highlight.js's typeCode, which keeps line breaks as text). */
export function makeFinder(pre, scroller, keepClear = 0, type = (text) => document.execCommand("insertText", false, text)) {
  const marks = typeof Highlight === "function" && typeof CSS !== "undefined" && CSS.highlights;
  const all = marks ? new Highlight() : null;
  const current = marks ? new Highlight() : null;
  if (marks) {
    // Over the code's colors (highlight.js's paintCode).
    all.priority = 1;
    current.priority = 2;
    CSS.highlights.set("find-all", all);
    CSS.highlights.set("find-current", current);
  }
  let query = "";
  let ranges = [];
  // The text as last searched, and where each match is in it ([start, end]), for Replace all.
  let whole = "";
  let spots = [];
  let at = -1;
  const staticRanges = typeof StaticRange === "function";
  // A match as a live range, for what needs one (its box, the selection).
  const live = (r) => {
    if (r instanceof Range) return r;
    const l = document.createRange();
    l.setStart(r.startContainer, r.startOffset);
    l.setEnd(r.endContainer, r.endOffset);
    return l;
  };

  // Every match of `query`, ignoring case, as ranges over the text nodes (a match can cross the coloring's spans).
  function collect() {
    ranges = [];
    spots = [];
    if (!query) return;
    const nodes = [];
    let text = "";
    const walk = document.createTreeWalker(pre, NodeFilter.SHOW_TEXT);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      nodes.push([n, text.length]);
      text += n.data;
    }
    // Lowercased only where that keeps every offset (a few letters grow when lowercased).
    whole = text;
    let hay = text.toLowerCase();
    let needle = query.toLowerCase();
    if (hay.length !== text.length || needle.length !== query.length) [hay, needle] = [text, query];
    let k = 0;
    for (let i = hay.indexOf(needle); i !== -1 && ranges.length < 10000; i = hay.indexOf(needle, i + needle.length)) {
      const end = i + needle.length;
      spots.push([i, end]);
      while (k + 1 < nodes.length && nodes[k + 1][1] <= i) k++;
      let e = k;
      while (e + 1 < nodes.length && nodes[e + 1][1] < end) e++;
      const bounds = { startContainer: nodes[k][0], startOffset: i - nodes[k][1], endContainer: nodes[e][0], endOffset: end - nodes[e][1] };
      ranges.push(staticRanges ? new StaticRange(bounds) : live(bounds));
    }
  }

  function reveal(r) {
    const box = live(r).getBoundingClientRect();
    const page = scroller === document.scrollingElement || scroller === document.documentElement || scroller === document.body;
    const view = page ? { top: 0, left: 0, bottom: innerHeight, right: innerWidth } : scroller.getBoundingClientRect();
    const margin = 40;
    let dy = 0;
    let dx = 0;
    if (box.top < view.top + margin || box.bottom > view.bottom - margin) dy = box.top - (view.top + view.bottom) / 2;
    const clear = typeof keepClear === "function" ? keepClear() : keepClear;
    if (box.left < view.left + clear + 8) dx = box.left - (view.left + clear + margin);
    else if (box.right > view.right - 8) dx = box.right - view.right + margin;
    if (!dx && !dy) return;
    // To a place, not by an amount: a scroll still under way when the next match is asked for is replaced, not added to.
    const [y, x] = page ? [scrollY, scrollX] : [scroller.scrollTop, scroller.scrollLeft];
    (page ? window : scroller).scrollTo({ top: y + dy, left: x + dx, behavior: "smooth" });
  }

  function show(scroll) {
    if (marks) {
      all.clear();
      current.clear();
      for (const r of ranges) all.add(r);
      if (at >= 0) current.add(ranges[at]);
    }
    if (scroll && at >= 0) reveal(ranges[at]);
    return { at, count: ranges.length };
  }

  // `text` in place of what `r` covers, as if typed over it: the selection goes there and the editor puts it in.
  function put(r, text) {
    pre.focus({ preventScroll: true });
    const sel = getSelection();
    sel.removeAllRanges();
    sel.addRange(live(r));
    if (text) type(text);
    else document.execCommand("delete");
    return sel;
  }

  return {
    /** Search for `q` (anew when it changed) and go to its first match. Gives { at, count }, `at` from 0, -1 for none. */
    search(q) {
      query = q;
      collect();
      at = ranges.length ? 0 : -1;
      return show(true);
    },
    /** The next match (`dir` 1) or the one before (-1), wrapping around. */
    step(dir = 1) {
      if (!ranges.length) return show(false);
      at = (at + dir + ranges.length) % ranges.length;
      return show(true);
    },
    /** The code changed: find the same text again, staying near the match that was current. */
    refresh() {
      if (!query) return { at: -1, count: 0 };
      collect();
      at = ranges.length ? Math.min(Math.max(at, 0), ranges.length - 1) : -1;
      return show(false);
    },
    /** Replace the current match with `text` (the code must be editable), then go to the first match after it.
     *  Gives { at, count, replaced }. Done as typing is, so the editor's undo takes it back and `input` fires. */
    replace(text) {
      if (at < 0) return { ...show(false), replaced: 0 };
      const sel = put(ranges[at], text);
      // The caret is after what went in: the next match is the first from there (so a replacement that
      // itself contains the search is not found again), or the first of all past the end.
      const caret = sel.rangeCount ? sel.getRangeAt(0).cloneRange() : null;
      collect();
      at = !ranges.length ? -1 : Math.max(0, caret ? ranges.findIndex((r) => caret.comparePoint(r.startContainer, r.startOffset) >= 0) : 0);
      return { ...show(true), replaced: 1 };
    },
    /** Replace every match with `text`: one edit, from the first match to the end of the last, so it is quick
     *  however many there are and one undo takes it all back. */
    replaceAll(text) {
      // Found afresh, as the code may have changed since the last search.
      collect();
      const n = ranges.length;
      if (n) {
        const from = spots[0][0];
        let middle = "";
        let was = from;
        for (const [i, end] of spots) {
          middle += whole.slice(was, i) + text;
          was = end;
        }
        const span = live({ startContainer: ranges[0].startContainer, startOffset: ranges[0].startOffset,
          endContainer: ranges[n - 1].endContainer, endOffset: ranges[n - 1].endOffset });
        put(span, middle);
      }
      collect();
      at = ranges.length ? 0 : -1;
      return { ...show(false), replaced: n };
    },
    /** The search as it stands, without moving. */
    get state() {
      return { at, count: ranges.length, query };
    },
    /** No search: the marks go. */
    clear() {
      query = "";
      ranges = [];
      at = -1;
      show(false);
    },
    /** The card closes: its marks are taken off the page. */
    dispose() {
      if (!marks) return;
      if (CSS.highlights.get("find-all") === all) CSS.highlights.delete("find-all");
      if (CSS.highlights.get("find-current") === current) CSS.highlights.delete("find-current");
    },
  };
}
