import SwiftUI
import WebKit

// View source (the desktop's App menu > View source…, ui/js/commands/view-source.js): the app's HTML,
// laid out one element, rule or statement per line (`prettyHtml` in the ffi), with line numbers and
// colors (the desktop's own highlighter, Runtime/highlight.js), Copy, and Explain, which splits the
// screen: the code on one side, the model's walk through it on the other, streamed in as it is written
// (`explainApp` in the ffi, the desktop's prompt). A "Lines 12–40" in the explanation scrolls the code
// there and marks those lines for a moment. The code can be edited in place; Save, on once it differs,
// makes it a new version of the app and the current one (`Workbench.saveSource`).

@MainActor
@Observable
final class ExplainModel {
    enum State: Equatable { case idle, thinking, streaming(String), done(String), failed(String) }
    var state: State = .idle

    /// Ask once; a failure may be asked again.
    func ask(app: AppSummary, html: String, model: AppModel) {
        switch state {
        case .idle, .failed: break
        default: return
        }
        state = .thinking
        Task {
            do {
                guard case .success(let settings) = model.config.resolve() else {
                    throw APIError.server(String(localized: "The model is not set up. Open Model settings."))
                }
                // The app's request and code may hold personal data: scrubbed and logged when a
                // database's privacy is on and the model is elsewhere; shown with the real values.
                let guarded = model.guards(settings)
                let sent: (String) throws -> String = { guarded ? try model.privacy.scrub(text: $0) : $0 }
                let title = try sent(app.title), prompt = try sent(app.prompt), code = try sent(html)
                if guarded {
                    model.privacy.record(task: 0, kind: "explain", source: "", model: "\(settings.provider)/\(settings.model)",
                                         text: "\(title)\n\(prompt)")
                }
                let listener = ExplainStream { text in
                    guard !text.isEmpty else { return }
                    switch self.state {
                    case .thinking, .streaming: self.state = .streaming(model.revealed(text))
                    default: break
                    }
                }
                let text = try await explainApp(settings: settings, title: title, prompt: prompt, html: code,
                                                language: StageSession.language, listener: listener)
                listener.finish()
                state = .done(model.revealed(text))
            } catch {
                state = .failed(describe(error))
            }
        }
    }
}

/// Hears the explanation as it is written (on the engine's threads) and hands it to the main
/// actor at most every 50 ms; nothing after the answer.
private final class ExplainStream: ExplainListener, @unchecked Sendable {
    private let lock = NSLock()
    private var latest: String?
    private var scheduled = false
    private var finished = false
    private let deliver: @MainActor (String) -> Void

    init(_ deliver: @escaping @MainActor (String) -> Void) { self.deliver = deliver }

    func onText(text: String) {
        lock.lock()
        defer { lock.unlock() }
        guard !finished else { return }
        latest = text
        guard !scheduled else { return }
        scheduled = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [self] in
            lock.lock()
            let text = finished ? nil : latest
            scheduled = false
            lock.unlock()
            if let text { MainActor.assumeIsolated { deliver(text) } }
        }
    }

    func finish() {
        lock.lock()
        finished = true
        lock.unlock()
    }
}

struct ViewSourceView: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @Environment(\.dismiss) private var dismiss
    @Environment(\.horizontalSizeClass) private var sizeClass
    let app: AppSummary

    @State private var html: String?
    @State private var error: String?
    @State private var explaining = false
    @State private var explain = ExplainModel()
    @State private var copied = false
    @State private var code = SourceCode()
    // Save: on once the code differs from the app's; the line count follows the edits.
    @State private var dirty = false
    @State private var editedLines: Int?
    @State private var saving = false
    @State private var discarding = false

    private var editable: Bool { model.config.role.createsApps }

    private var lines: Int {
        if let editedLines { return editedLines }
        guard let html else { return 0 }
        // A final newline shows no line of its own.
        return html.components(separatedBy: "\n").count - (html.hasSuffix("\n") ? 1 : 0)
    }

    var body: some View {
        NavigationStack {
            Group {
                if let html {
                    split(html)
                } else if let error {
                    ContentUnavailableView("Could not load the code", systemImage: "exclamationmark.triangle", description: Text(error))
                } else {
                    ProgressView()
                }
            }
            .navigationTitle(String(localized: "Source of “\(app.title)”"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    // Closing with unsaved edits asks first.
                    Button("Done") { if dirty && !saving { discarding = true } else { dismiss() } }
                        .confirmationDialog("Discard your changes to the code?", isPresented: $discarding, titleVisibility: .visible) {
                            Button("Discard", role: .destructive) { dismiss() }
                            Button("Cancel", role: .cancel) {}
                        }
                }
                if html != nil {
                    ToolbarItemGroup(placement: .bottomBar) {
                        if model.config.isReady {
                            Button {
                                explaining.toggle()
                                if explaining, let html { explain.ask(app: app, html: html, model: model) }
                            } label: {
                                Text(explaining ? "Hide explanation" : "Explain")
                            }
                            .accessibilityIdentifier("source-explain")
                        }
                        Spacer()
                        Text("\(lines) lines").font(.caption).foregroundStyle(.secondary)
                        Spacer()
                        Button {
                            Task {
                                // The code as it now stands, edits and all.
                                UIPasteboard.general.string = await code.text() ?? html
                                copied = true
                                try? await Task.sleep(for: .seconds(1.5))
                                copied = false
                            }
                        } label: {
                            Text(copied ? "Copied" : "Copy")
                        }
                        .accessibilityIdentifier("source-copy")
                        if editable {
                            Button("Save") { save() }
                                .disabled(!dirty || saving)
                                .accessibilityIdentifier("source-save")
                        }
                    }
                }
            }
        }
        // A swipe down would lose the edits.
        .interactiveDismissDisabled(dirty)
        .onAppear {
            code.onEdited = { d, n in
                dirty = d
                editedLines = n
            }
        }
        .task {
            do {
                // Not `model.load`, which counts an opening; offline, the copy kept on the device.
                let found: CachedApp?
                do { found = try await model.call { try await $0.app(id: app.id) } }
                catch APIError.network(let reason) { found = OfflineLibrary.app(app.id); if found == nil { throw APIError.network(reason) } }
                guard let found else { throw APIError.server(String(localized: "That app is no longer in the library.")) }
                // Laid out to read (`prettyHtml`, as on the desktop and Android), off the main actor: a large app
                // takes a few milliseconds. Explain and Copy use this same text, so the explanation's lines match.
                let saved = found.html
                html = await Task.detached(priority: .userInitiated) { prettyHtml(html: saved) }.value
            } catch {
                self.error = describe(error)
            }
        }
    }

    private func save() {
        guard !saving else { return }
        saving = true
        Task {
            defer { saving = false }
            guard let text = await code.text() else { return }
            // Nothing different to save after all.
            guard text != html else { dirty = false; return }
            if await workbench.saveSource(text, of: app.id) { dismiss() }
        }
    }

    @ViewBuilder private func split(_ html: String) -> some View {
        // One layout whichever way it is split, so the code's web view (and its edits) stays when Explain opens or closes.
        let layout = explaining && sizeClass != .compact ? AnyLayout(HStackLayout(spacing: 0)) : AnyLayout(VStackLayout(spacing: 0))
        layout {
            SourceWebView(html: html, editable: editable, code: code).accessibilityIdentifier("source-code")
            if explaining {
                Divider()
                ExplanationView(state: explain.state) { from, to in code.show(from: from, to: to) }
            }
        }
    }
}

/// Talks to the code's web view: scrolls it to lines and marks them, hears its edits, and reads the code back.
@MainActor
final class SourceCode {
    weak var web: WKWebView?
    /// The code was edited: whether it now differs from the app's, and its lines.
    var onEdited: (Bool, Int) -> Void = { _, _ in }

    func show(from: Int, to: Int) {
        web?.evaluateJavaScript("showLines(\(from), \(max(from, to)))")
    }

    /// The code as it now stands, edits and all; nil when the page is not there.
    func text() async -> String? {
        guard let web else { return nil }
        return try? await web.evaluateJavaScript("codeText()") as? String
    }
}

/// The page's `window.webkit.messageHandlers.source`: `{ dirty, lines }` after each edit.
@MainActor
private final class SourceMessages: NSObject, WKScriptMessageHandler {
    let code: SourceCode
    init(_ code: SourceCode) { self.code = code }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let body = message.body as? [String: Any] else { return }
        code.onEdited(body["dirty"] as? Bool ?? false, (body["lines"] as? NSNumber)?.intValue ?? 0)
    }
}

/// The explanation: Markdown paragraphs, with each "**Lines 12–40**" a link that shows those lines.
private struct ExplanationView: View {
    let state: ExplainModel.State
    let show: (Int, Int) -> Void

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    switch state {
                    case .idle, .thinking:
                        HStack { ProgressView(); Text("Reading the code…").foregroundStyle(.secondary) }
                    case .failed(let message):
                        Text(message).foregroundStyle(.red)
                    case .streaming(let text), .done(let text):
                        MarkdownView(text: Self.linked(text))
                            .environment(\.openURL, OpenURLAction { url in
                                guard url.scheme == "tinker-lines" else { return .systemAction }
                                let n = url.absoluteString.dropFirst("tinker-lines:".count).split(separator: "-").compactMap { Int($0) }
                                if let from = n.first { show(from, n.count > 1 ? n[1] : from) }
                                return .handled
                            })
                    }
                    Color.clear.frame(height: 1).id("end")
                }
                .padding()
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .onChange(of: state) { _, now in
                if case .streaming = now { proxy.scrollTo("end", anchor: .bottom) }
            }
        }
        .accessibilityIdentifier("source-explanation")
    }

    /// Each bold part with a line number in it ("**Lines 12–40**", in any language) as a link.
    static func linked(_ text: String) -> String {
        guard let bold = try? NSRegularExpression(pattern: #"\*\*([^*\n]+)\*\*"#),
              let numbers = try? NSRegularExpression(pattern: #"(\d+)(?:\s*[–—-]\s*(\d+))?"#) else { return text }
        let ns = text as NSString
        var out = "", at = 0
        for m in bold.matches(in: text, range: NSRange(location: 0, length: ns.length)) {
            let inner = ns.substring(with: m.range(at: 1))
            let ins = inner as NSString
            out += ns.substring(with: NSRange(location: at, length: m.range.location - at))
            if let n = numbers.firstMatch(in: inner, range: NSRange(location: 0, length: ins.length)) {
                let from = ins.substring(with: n.range(at: 1))
                let to = n.range(at: 2).location == NSNotFound ? from : ins.substring(with: n.range(at: 2))
                out += "[**\(inner)**](tinker-lines:\(from)-\(to))"
            } else {
                out += ns.substring(with: m.range)
            }
            at = m.range.location + m.range.length
        }
        return out + ns.substring(from: at)
    }
}

/// The code with its line numbers, colored by the desktop's highlighter, in a web view (a long page
/// scrolls smoothly both ways there, with the numbers kept in place when it scrolls sideways).
private struct SourceWebView: UIViewRepresentable {
    let html: String
    let editable: Bool
    let code: SourceCode

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.userContentController.add(SourceMessages(code), name: "source")
        let web = WKWebView(frame: .zero, configuration: config)
        web.isOpaque = false
        web.backgroundColor = .clear
        web.scrollView.backgroundColor = .clear
        web.loadHTMLString(Self.page(html, editable: editable, label: String(localized: "App code")), baseURL: nil)
        code.web = web
        return web
    }

    func updateUIView(_ web: WKWebView, context: Context) { code.web = web }

    static func dismantleUIView(_ web: WKWebView, coordinator: ()) {
        web.configuration.userContentController.removeScriptMessageHandler(forName: "source")
    }

    static func page(_ html: String, editable: Bool, label: String) -> String {
        let highlighter = Bundle.main.url(forResource: "highlight", withExtension: "js")
            .flatMap { try? String(contentsOf: $0, encoding: .utf8) }?
            .replacingOccurrences(of: "export function", with: "function") ?? ""
        // As a JSON string, with "/" escaped, so a "</script>" in the app cannot end this script.
        let source = (try? JSONSerialization.data(withJSONObject: [html], options: []))
            .map { String(decoding: $0, as: UTF8.self) } ?? "[\"\"]"
        let named = (try? JSONSerialization.data(withJSONObject: [label], options: []))
            .map { String(decoding: $0, as: UTF8.self) } ?? "[\"\"]"
        // Find (Runtime/find.js, the desktop's own) and its words; the page puts the numbers in for {n} and {total}.
        let finder = Bundle.main.url(forResource: "find", withExtension: "js")
            .flatMap { try? String(contentsOf: $0, encoding: .utf8) }?
            .replacingOccurrences(of: "export function", with: "function") ?? ""
        var match = String(localized: "%lld of %lld")
            .replacingOccurrences(of: "%1$lld", with: "{n}").replacingOccurrences(of: "%2$lld", with: "{total}")
        if let r = match.range(of: "%lld") { match.replaceSubrange(r, with: "{n}") }
        if let r = match.range(of: "%lld") { match.replaceSubrange(r, with: "{total}") }
        let words = (try? JSONSerialization.data(withJSONObject: [
            "placeholder": String(localized: "Find in the code"), "find": String(localized: "Find"),
            "previous": String(localized: "Previous"),
            "replaceWith": String(localized: "Replace with"), "replace": String(localized: "Replace"),
            "replaceAll": String(localized: "Replace all"),
            "replaced": String(localized: "%lld replaced").replacingOccurrences(of: "%lld", with: "{n}"),
            "match": match, "none": String(localized: "No matches"),
        ], options: [])).map { String(decoding: $0, as: UTF8.self) } ?? "{}"
        return """
        <!doctype html><html><head><meta charset="utf-8">
        <meta name="viewport" content="width=device-width, initial-scale=1">
        <style>
        :root { --fg: #1d1d1f; --muted: #8a8a8e; --surface: #f4f4f6; --border: #dcdce0; --accent: #2563eb; color-scheme: light dark; }
        @media (prefers-color-scheme: dark) { :root { --fg: #e9e9ec; --muted: #8d8d93; --surface: #1c1c1e; --border: #38383a; --accent: #60a5fa; } }
        html, body { margin: 0; height: 100%; background: var(--surface); color: var(--fg); -webkit-text-size-adjust: 100%; }
        /* Find stays at the top; the code scrolls below it. */
        body { display: flex; flex-direction: column; font: 15px -apple-system, system-ui, sans-serif; }
        .find { flex: none; display: flex; align-items: center; gap: 8px; padding: 8px 12px; border-bottom: 1px solid var(--border); }
        .find input { flex: 1; min-width: 0; padding: 7px 10px; border: 1px solid var(--border); border-radius: 10px;
                      background: var(--surface); color: var(--fg); font: inherit; outline: none; -webkit-appearance: none; }
        .find input:focus { border-color: var(--accent); }
        .find .count { font-size: 13px; color: var(--muted); white-space: nowrap; font-variant-numeric: tabular-nums; }
        .find .count.none { color: #d93025; }
        .find[hidden] { display: none; }
        .find.replace { border-bottom: 1px solid var(--border); padding-top: 0; }
        .find button { flex: none; padding: 7px 8px; border: 0; background: none; color: var(--accent); font: inherit; font-weight: 600; }
        ::highlight(find-all) { background-color: color-mix(in srgb, var(--accent) 28%, transparent); }
        ::highlight(find-current) { background-color: var(--accent); color: #fff; }
        .scroller { flex: 1; min-height: 0; overflow: auto; -webkit-overflow-scrolling: touch; }
        .source { position: relative; display: flex; align-items: flex-start; min-height: 100%; }
        pre { margin: 0; padding: 12px 14px; white-space: pre; font: 12px/1.5 ui-monospace, Menlo, monospace; }
        .gutter { position: sticky; left: 0; flex: none; padding-right: 10px; z-index: 1; text-align: right; color: var(--muted);
                  background: var(--surface); border-right: 1px solid var(--border); -webkit-user-select: none; user-select: none; }
        .code { flex: 1; padding-left: 12px; }
        .code[contenteditable] { align-self: stretch; outline: none; caret-color: var(--accent); }
        .line-mark { position: absolute; z-index: 2; left: 0; min-width: 100%; pointer-events: none;
                     background: color-mix(in srgb, var(--accent) 22%, transparent); transition: opacity .6s; }
        .line-mark.fading { opacity: 0; }
        .hl-tag { color: color-mix(in srgb, #2563eb 70%, var(--fg)); }
        .hl-attr { color: color-mix(in srgb, #9333ea 65%, var(--fg)); }
        .hl-string { color: color-mix(in srgb, #16a34a 70%, var(--fg)); }
        .hl-number, .hl-literal { color: color-mix(in srgb, #d97706 75%, var(--fg)); }
        .hl-keyword { color: color-mix(in srgb, #db2777 70%, var(--fg)); }
        .hl-fn { color: color-mix(in srgb, #0891b2 70%, var(--fg)); }
        .hl-comment, .hl-meta { color: var(--muted); font-style: italic; }
        .hl-punct { color: var(--muted); }
        /* The same colors as CSS highlights (highlight.js's paintCode), which keep the code fast to edit; no italics there. */
        .code::highlight(hl-tag) { color: color-mix(in srgb, #2563eb 70%, var(--fg)); }
        .code::highlight(hl-attr) { color: color-mix(in srgb, #9333ea 65%, var(--fg)); }
        .code::highlight(hl-string) { color: color-mix(in srgb, #16a34a 70%, var(--fg)); }
        .code::highlight(hl-number), .code::highlight(hl-literal) { color: color-mix(in srgb, #d97706 75%, var(--fg)); }
        .code::highlight(hl-keyword) { color: color-mix(in srgb, #db2777 70%, var(--fg)); }
        .code::highlight(hl-fn) { color: color-mix(in srgb, #0891b2 70%, var(--fg)); }
        .code::highlight(hl-comment), .code::highlight(hl-meta), .code::highlight(hl-punct) { color: var(--muted); }
        </style></head><body>
        <form class="find" role="search"><input type="search" enterkeyhint="search" spellcheck="false" autocomplete="off" autocapitalize="off" autocorrect="off">
        <span class="count" aria-live="polite"></span><button type="button" class="prev"></button><button type="submit" class="go"></button></form>
        <form class="find replace" hidden><input type="text" enterkeyhint="done" spellcheck="false" autocomplete="off" autocapitalize="off" autocorrect="off">
        <button type="submit" class="rep"></button><button type="button" class="all"></button></form>
        <div class="scroller"><div class="source"><pre class="gutter" aria-hidden="true"></pre><pre class="code"></pre></div></div>
        <script>
        \(highlighter)
        \(finder)
        const html = \(source)[0];
        const source = document.querySelector(".source"), pre = document.querySelector(".code");
        const gutter = document.querySelector(".gutter");
        // A final newline shows no line of its own.
        const countLines = (text) => Math.max(1, text.split("\\n").length - (text.endsWith("\\n") ? 1 : 0));
        let shownLines = -1;
        function number(text) {
          const n = countLines(text);
          if (n !== shownLines) {
            shownLines = n;
            gutter.textContent = Array.from({ length: n }, (_, i) => i + 1).join("\\n");
          }
          return n;
        }
        number(html);
        // Colored as CSS highlights over plain text where WebKit has them (iOS 17.2 on), as thousands of colored
        // spans would make each keystroke slow; with spans before that. Very large pages stay plain.
        pre.textContent = html;
        const colorable = html.length <= 2000000 && typeof highlightHtml === "function";
        const painted = colorable && paintCode(pre);
        if (colorable && !painted) pre.innerHTML = highlightHtml(html);
        // Line breaks typed or pasted can arrive as <br> or <div>; innerText reads those as newlines.
        function codeText() { return pre.querySelector("br, div") ? pre.innerText : pre.textContent; }
        if (\(editable ? "true" : "false")) {
          // Plain text only, so a paste brings no markup; typed text takes the color around it.
          pre.contentEditable = "plaintext-only";
          if (pre.contentEditable !== "plaintext-only") pre.contentEditable = "true";
          pre.spellcheck = false;
          pre.setAttribute("autocorrect", "off");
          pre.setAttribute("autocapitalize", "off");
          pre.setAttribute("aria-label", \(named)[0]);
          keepCodePlain(pre);
          let recheck = 0, repaint = 0;
          pre.addEventListener("input", () => {
            clearTimeout(recheck);
            // Colored again once typing pauses (a large page takes a moment).
            clearTimeout(repaint);
            if (painted) repaint = setTimeout(() => paintCode(pre), 400);
            recheck = setTimeout(() => {
              const text = codeText();
              window.webkit?.messageHandlers?.source?.postMessage({ dirty: text !== html, lines: number(text) });
            }, 120);
          });
          // A hardware keyboard's Tab indents rather than leaving the code, as typing does (so undo takes it back).
          pre.addEventListener("keydown", (e) => {
            if (e.key === "Tab" && !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey) {
              e.preventDefault();
              typeCode("  ");
            }
          });
        }
        // Find, at the top: typing searches; Search on the keyboard (or Find) goes to the next match, Previous
        // (or Shift+Enter on a hardware keyboard) to the one before; edits to the code find again.
        const scroller = document.querySelector(".scroller");
        const finder = makeFinder(pre, scroller, () => gutter.offsetWidth, typeCode);
        const form = document.querySelector(".find"), q = form.querySelector("input"), count = form.querySelector(".count");
        const words = \(words);
        q.placeholder = words.placeholder || "";
        q.setAttribute("aria-label", words.placeholder || "");
        form.querySelector(".go").textContent = words.find || "Find";
        form.querySelector(".prev").textContent = words.previous || "Previous";
        // After Replace all, "12 replaced" stays until the next search or step.
        let note = "";
        function tell(s) {
          count.textContent = note || (!q.value ? "" : s.count ? words.match.replace("{n}", s.at + 1).replace("{total}", s.count) : words.none);
          count.classList.toggle("none", !note && !!q.value && !s.count);
        }
        let typing = 0, refind = 0;
        function find(dir) {
          clearTimeout(typing);
          note = "";
          if (q.value && q.value === finder.state.query) return tell(finder.step(dir));
          // A new search starts at the first match going forward, at the last going back.
          const found = finder.search(q.value);
          tell(dir < 0 && found.count ? finder.step(-1) : found);
        }
        form.querySelector(".prev").addEventListener("click", () => find(-1));
        q.addEventListener("input", () => {
          clearTimeout(typing);
          typing = setTimeout(() => { note = ""; tell(finder.search(q.value)); }, 150);
        });
        q.addEventListener("keydown", (e) => {
          if (e.key === "Enter" && e.shiftKey) { e.preventDefault(); find(-1); }
        });
        form.addEventListener("submit", (e) => { e.preventDefault(); find(1); });
        // Replace, below Find, when the code can be edited: Replace (or Done on the keyboard) puts the text in place
        // of the current match and goes to the next; Replace all does every match. As typing does, so undo takes it
        // back. A search not yet made is made first, so the first Replace shows what it would replace.
        const replacing = document.querySelector(".replace"), r = replacing.querySelector("input");
        replacing.hidden = !\(editable ? "true" : "false");
        r.placeholder = words.replaceWith || "";
        r.setAttribute("aria-label", words.replaceWith || "");
        replacing.querySelector(".rep").textContent = words.replace || "Replace";
        replacing.querySelector(".all").textContent = words.replaceAll || "Replace all";
        function searched() {
          clearTimeout(typing);
          if (q.value && q.value === finder.state.query) return true;
          find(1);
          return false;
        }
        replacing.addEventListener("submit", (e) => {
          e.preventDefault();
          if (!q.value) return q.focus();
          if (searched()) tell(finder.replace(r.value));
          r.focus();
        });
        replacing.querySelector(".all").addEventListener("click", () => {
          if (!q.value) return q.focus();
          searched();
          const done = finder.replaceAll(r.value);
          note = words.replaced.replace("{n}", done.replaced);
          tell(finder.state);
          r.focus();
        });
        pre.addEventListener("input", () => {
          clearTimeout(refind);
          refind = setTimeout(() => finder.state.query && tell(finder.refresh()), 150);
        });
        // A hardware keyboard's Cmd+F comes to the box.
        document.addEventListener("keydown", (e) => {
          if (e.key.toLowerCase() === "f" && (e.metaKey || e.ctrlKey) && !e.altKey) { e.preventDefault(); q.focus(); q.select(); }
        });
        let mark = null, unmark = 0;
        function showLines(from, to) {
          const cs = getComputedStyle(pre), lh = parseFloat(cs.lineHeight) || 18;
          const top = pre.offsetTop + parseFloat(cs.paddingTop) + (from - 1) * lh;
          scroller.scrollTo({ top: Math.max(0, top - lh), behavior: "smooth" });
          mark?.remove();
          clearTimeout(unmark);
          mark = document.createElement("div");
          mark.className = "line-mark";
          Object.assign(mark.style, { top: top + "px", height: (Math.max(from, to) - from + 1) * lh + "px", width: source.scrollWidth + "px" });
          source.append(mark);
          unmark = setTimeout(() => mark?.classList.add("fading"), 2000);
        }
        </script></body></html>
        """
    }
}
