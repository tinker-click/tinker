import Foundation
import ObjectiveC

/// Formal or informal address (the desktop's "Deutsch (Sie)" / "Deutsch (du)", "Español (usted)" / "(tú)",
/// "Nederlands (u)" / "(je)", "Português (tu)" / "(você)").
///
/// On the desktop these are separate interface languages (ui/locales/de-formal, ...). iOS picks its language
/// itself (Settings → Tinker → Language), so the tone is a second, in-app choice that sits on top of it:
///  - `Tone.json` (made by scripts/ios-tone.mjs from the desktop's locale files) holds, per language and tone,
///    the wording of every string that both the desktop and this app have and that differs between the two
///    tones. The rest of the catalog is the same in both.
///  - `ToneBundle` stands in for `Bundle.main`: every `Text("…")` and `String(localized:)` asks it first, so no
///    call site changes. Strings that Tone.json does not list come from Localizable.xcstrings as before.
///  - The model is told the tone too (`StageSession.language` → `de-formal`, ...; core/src/prompt.rs).
enum Tone: String, CaseIterable, Identifiable {
    case informal, formal
    var id: String { rawValue }

    /// The languages with both tones, the tone the desktop's plain code has, and the code of the other one.
    private static let variants: [String: (plain: Tone, other: String)] = [
        "de": (.informal, "de-formal"),
        "nl": (.informal, "nl-formal"),
        "es": (.informal, "es-formal"),
        "pt": (.formal, "pt-informal"),
    ]

    static let key = "tone"

    /// The interface language's base code (`pt` for pt-PT, but not for pt-BR, which has one tone), else nil.
    static let base: String? = {
        for id in Bundle.main.preferredLocalizations.map({ $0.lowercased() }) {
            if id == "pt-br" || id.hasPrefix("fr") || id.hasPrefix("en") { return nil }
            let b = String(id.prefix { $0 != "-" })
            if variants[b] != nil { return b }
        }
        return nil
    }()

    /// Does the interface language offer the choice?
    static var available: Bool { base != nil }

    /// The person's choice, else the language's own default (as on the desktop).
    static var current: Tone {
        get {
            if let raw = UserDefaults.standard.string(forKey: key), let t = Tone(rawValue: raw) { return t }
            return base.flatMap { variants[$0]?.plain } ?? .informal
        }
        set { UserDefaults.standard.set(newValue.rawValue, forKey: key) }
    }

    /// The desktop's language code for the model (`de-formal`), or `code` when the tone is its plain one.
    static func modelCode(_ code: String) -> String {
        guard let v = variants[code], current != v.plain else { return code }
        return v.other
    }

    // MARK: wording

    /// language → tone → English text → wording.
    private static let table: [String: [String: [String: String]]] = {
        guard let url = Bundle.main.url(forResource: "Tone", withExtension: "json"),
              let data = try? Data(contentsOf: url),
              let json = try? JSONDecoder().decode([String: [String: [String: String]]].self, from: data) else { return [:] }
        return json
    }()

    /// The other tone of strings only this app has (the desktop has no such line for ios-tone.mjs to find):
    /// language → tone → English text → wording.
    private static let own: [String: [String: [String: String]]] = [
        "de": [
            "formal": [
                "The library is on this device. Nothing about you is kept on a server.":
                    "Die Bibliothek liegt auf diesem Gerät. Auf keinem Server wird etwas über Sie gespeichert.",
                "Nothing is counted with the library on this device. A model provider you set up yourself bills you directly.":
                    "Mit der Bibliothek auf diesem Gerät wird nichts gezählt. Ein Modellanbieter, den Sie selbst eingerichtet haben, rechnet direkt mit Ihnen ab.",
                "Sorry, your Tinker credit has run out. Please add some more in My account.":
                    "Leider ist Ihr Tinker-Guthaben aufgebraucht. Bitte laden Sie unter Mein Konto neues auf.",
                "Choose how much credit to add.":
                    "Wählen Sie, wie viel Guthaben Sie aufladen möchten.",
                "%@ of credit added. Thank you!":
                    "%@ Guthaben aufgeladen. Vielen Dank!",
                "Your purchase is waiting for approval. The credit is added once it goes through.":
                    "Ihr Kauf wartet auf Freigabe. Das Guthaben wird aufgeladen, sobald er durch ist.",
            ],
        ],
        "nl": [
            "formal": [
                "The library is on this device. Nothing about you is kept on a server.":
                    "De bibliotheek staat op dit apparaat. Er wordt niets over u op een server bewaard.",
                "Nothing is counted with the library on this device. A model provider you set up yourself bills you directly.":
                    "Met de bibliotheek op dit apparaat wordt niets geteld. Een modelaanbieder die u zelf hebt ingesteld, factureert u rechtstreeks.",
                "Sorry, your Tinker credit has run out. Please add some more in My account.":
                    "Excuses, uw Tinker-tegoed is op. Vul het alstublieft aan via Mijn account.",
                "Choose how much credit to add.":
                    "Kies hoeveel tegoed u wilt toevoegen.",
                "%@ of credit added. Thank you!":
                    "%@ tegoed toegevoegd. Hartelijk dank!",
                "Your purchase is waiting for approval. The credit is added once it goes through.":
                    "Uw aankoop wacht op goedkeuring. Het tegoed wordt toegevoegd zodra die rond is.",
            ],
        ],
        "es": [
            "formal": [
                "The library is on this device. Nothing about you is kept on a server.":
                    "La biblioteca está en este dispositivo. No se guarda nada sobre usted en ningún servidor.",
                "Nothing is counted with the library on this device. A model provider you set up yourself bills you directly.":
                    "Con la biblioteca en este dispositivo no se cuenta nada. Un proveedor de modelos que haya configurado usted le factura directamente.",
                "Sorry, your Tinker credit has run out. Please add some more in My account.":
                    "Lo sentimos, se le ha acabado el crédito de Tinker. Por favor, añada más en Mi cuenta.",
                "Choose how much credit to add.":
                    "Elija cuánto crédito quiere añadir.",
                "%@ of credit added. Thank you!":
                    "Se han añadido %@ de crédito. ¡Muchas gracias!",
                "Your purchase is waiting for approval. The credit is added once it goes through.":
                    "Su compra está pendiente de aprobación. El crédito se añadirá en cuanto se complete.",
            ],
        ],
        "pt": [
            "informal": [
                "The library is on this device. Nothing about you is kept on a server.":
                    "A biblioteca está neste dispositivo. Nada sobre ti é guardado num servidor.",
                "Nothing is counted with the library on this device. A model provider you set up yourself bills you directly.":
                    "Com a biblioteca neste dispositivo nada é contado. Um fornecedor de modelos que configuraste tu próprio cobra-te diretamente.",
                "Sorry, your Tinker credit has run out. Please add some more in My account.":
                    "Desculpa, o teu crédito Tinker esgotou-se. Por favor, adiciona mais em A minha conta.",
                "Choose how much credit to add.":
                    "Escolhe quanto crédito queres adicionar.",
                "Your purchase is waiting for approval. The credit is added once it goes through.":
                    "A tua compra aguarda aprovação. O crédito é adicionado assim que for concluída.",
            ],
        ],
    ]

    static func wording(for key: String) -> String? {
        guard let base else { return nil }
        return table[base]?[current.rawValue]?[key] ?? own[base]?[current.rawValue]?[key]
    }

    /// Route the app's string lookups through the tone's wording. Call once at launch.
    static func install() {
        guard available, !table.isEmpty, object_getClass(Bundle.main) == Bundle.self else { return }
        object_setClass(Bundle.main, ToneBundle.self)
    }
}

private final class ToneBundle: Bundle, @unchecked Sendable {
    override func localizedString(forKey key: String, value: String?, table tableName: String?) -> String {
        if tableName == nil || tableName == "Localizable", let text = Tone.wording(for: key) { return text }
        return super.localizedString(forKey: key, value: value, table: tableName)
    }
}
