import Foundation
import Observation
import StoreKit
import SwiftUI
import UIKit

// Credit on iPhone and iPad (docs/MOBILE-CREDIT-DESIGN.md): the plan and credit (`GET /v1/billing`), and Add
// credit as an App Store in-app purchase (StoreKit 2). Apple does not allow sending people to the web page to pay
// for digital credit, so each pack is a consumable; the server asks Apple about each purchase and adds the credit
// once (`POST /v1/billing/apple`). The price shown is the App Store's, the credit a pack gives is the server's.

/// `GET /v1/billing` (server/src/billing_pages.rs `summary`): the parts the app shows.
struct Billing: Decodable {
    struct Subscription: Decodable {
        var plan: String?
        var status: String?
        var periodEndsAt: String?
        var scheduledChange: String?

        enum CodingKeys: String, CodingKey { case plan, status, periodEndsAt, scheduledChange }

        // A field the app cannot read is no reason to lose the credit with it.
        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            plan = try? c.decodeIfPresent(String.self, forKey: .plan)
            status = try? c.decodeIfPresent(String.self, forKey: .status)
            periodEndsAt = try? c.decodeIfPresent(String.self, forKey: .periodEndsAt)
            scheduledChange = try? c.decodeIfPresent(String.self, forKey: .scheduledChange)
        }
    }

    struct Plan: Decodable {
        var key: String?
        var name: String?
    }

    /// A pack the App Store sells: the product's id in App Store Connect and the credit the server gives for it.
    struct StorePack: Decodable, Identifiable, Hashable {
        let productId: String
        var name: String?
        let credit: String

        var id: String { productId }
    }

    struct StoreInfo: Decodable {
        var ready: Bool?
        var packs: [StorePack]?
    }

    struct Stores: Decodable {
        var apple: StoreInfo?
    }

    var plan: String?
    var balance: String?
    var planCredit: String?
    var boughtCredit: String?
    var subscription: Subscription?
    var plans: [Plan]?
    /// The person's store account token (a UUID): a purchase carries it, so the server credits only its owner.
    var storeAccount: String?
    /// What each store sells here; an older server does not say, and then nothing is sold in the app.
    var stores: Stores?
    /// The answer to a purchase: the credit it added ("$0.00" when it was added before).
    var added: String?

    /// Add credit is offered: the App Store is set up on the server and has packs.
    var appleSells: Bool { stores?.apple?.ready == true && !applePacks.isEmpty }
    var applePacks: [StorePack] { stores?.apple?.packs ?? [] }

    /// The plan as a line: pay as you go, or which plan and when it renews or ends (the desktop's `planLine`).
    var planLine: String {
        guard let s = subscription, plan != "payg", let status = s.status,
              ["active", "trialing", "past_due", "paused"].contains(status) else { return String(localized: "Pay as you go") }
        let name = plans?.first(where: { $0.key == plan })?.name ?? plan ?? ""
        let when = (s.periodEndsAt ?? "").split(separator: "T").first.map(String.init) ?? ""
        switch status {
        case "active":
            return s.scheduledChange == "cancel" ? String(localized: "\(name), ends on \(when)") : String(localized: "\(name), renews on \(when)")
        case "trialing":
            return String(localized: "\(name), renews on \(when)")
        case "paused":
            return String(localized: "\(name), paused")
        default:
            return String(localized: "\(name): the last payment did not go through")
        }
    }

    /// "$5.00 from your plan, until it renews, and $2.00 bought.", when there is plan credit (the desktop's `creditRows`).
    var creditParts: String? {
        guard let p = planCredit, p != "$0.00" else { return nil }
        let bought = boughtCredit ?? "$0.00"
        return String(localized: "\(p) from your plan, until it renews, and \(bought) bought.")
    }
}

extension APIClient {
    /// `GET /v1/billing`; nil from a server too old to have it.
    func billing() async throws -> Billing? {
        let (data, status) = try await response("v1/billing", auth: true, allowMissing: true)
        if status == 404 || data.isEmpty { return nil }
        return try decode(Billing.self, from: data)
    }

    /// `POST /v1/billing/apple`: the status and the body as they came, because 402 and 409 are answers here
    /// (the purchase is finished) and not errors, and a 403 must not sign the person out.
    func appleCredit(transactionID: UInt64) async throws -> (status: Int, body: Data) {
        var req = URLRequest(url: base.appendingPathComponent("v1/billing/apple"))
        req.httpMethod = "POST"
        req.httpBody = try json(["transaction_id": String(transactionID)])
        req.timeoutInterval = 60
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        APIClient.identify(&req)
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        do {
            let (body, resp) = try await URLSession.shared.data(for: req)
            return ((resp as? HTTPURLResponse)?.statusCode ?? 0, body)
        } catch {
            throw APIError.network(error.localizedDescription)
        }
    }
}

extension Notification.Name {
    /// A model call was refused for want of credit (`inOwnWords` hears the server's text first).
    static let outOfCredit = Notification.Name("tinker.outOfCredit")
}

/// The credit, the App Store's products, and the purchases: one for the app, kept by `AppModel`.
@MainActor
@Observable
final class CreditStore {
    /// The last `GET /v1/billing`; nil until asked, signed out, or with the library on this device.
    private(set) var billing: Billing?
    /// The App Store's products for the server's packs, by product id (for the localized price).
    private(set) var products: [String: Product] = [:]

    @ObservationIgnored private var updates: Task<Void, Never>?
    @ObservationIgnored private var watch: NSObjectProtocol?
    /// When the out-of-credit card last opened: at most once a minute, as on the desktop.
    @ObservationIgnored private var offered = Date.distantPast
    @ObservationIgnored private var offering = false
    /// The transactions being sent now: a purchase and the listener can see the same one.
    @ObservationIgnored private var posting: Set<UInt64> = []

    /// Add credit is offered here.
    var sells: Bool { billing?.appleSells ?? false }

    func refresh(_ model: AppModel) async {
        guard model.client != nil, !model.onDevice else { return billing = nil }
        do {
            billing = try await model.call { try await $0.billing() }
        } catch {
            // Kept as it was: the next look asks again.
        }
    }

    /// Signed out: nothing of the account is kept.
    func forget() {
        billing = nil
    }

    /// The App Store's products for the packs the server sells, asked once each.
    func loadProducts(_ model: AppModel) async {
        if billing == nil { await refresh(model) }
        guard AppStore.canMakePayments else { return }
        let missing = (billing?.applePacks ?? []).map(\.productId).filter { products[$0] == nil }
        guard !missing.isEmpty, let found = try? await Product.products(for: missing) else { return }
        for p in found { products[p.id] = p }
    }

    // MARK: buying

    /// What the server made of a purchase.
    private enum Posted {
        /// Credited; the words to say, if it added anything.
        case added(String?)
        /// Not a purchase the server credits (402, 409): finished, and said why.
        case refused(String)
        /// No answer yet (502, 503, offline): left unfinished, to be sent again.
        case kept(String)
    }

    /// Buy a pack. Says what happened; nil when the person cancelled.
    func buy(_ product: Product, model: AppModel) async -> String? {
        guard let token = billing?.storeAccount.flatMap({ UUID(uuidString: $0) }) else {
            return String(localized: "Purchases aren't available on this device.")
        }
        do {
            let result = try await product.purchase(options: [.appAccountToken(token)])
            switch result {
            case .success(.verified(let transaction)):
                switch await post(transaction, model: model) {
                case .added(let words): return words
                case .refused(let why), .kept(let why): return why.isEmpty ? nil : why
                }
            case .success(.unverified(_, let error)):
                // StoreKit could not check it: not sent; the server would ask Apple anyway.
                return describe(error)
            case .pending:
                // Ask to Buy, or a payment that needs more: it comes back through `Transaction.updates`.
                return String(localized: "Your purchase is waiting for approval. The credit is added once it goes through.")
            case .userCancelled:
                return nil
            @unknown default:
                return nil
            }
        } catch {
            return describe(error)
        }
    }

    /// Send a purchase to the server, which asks Apple about it and adds the credit once. It is finished once the
    /// server has decided (credited, or refused for good); otherwise it stays unfinished and is sent again later.
    private func post(_ t: StoreKit.Transaction, model: AppModel) async -> Posted {
        guard !posting.contains(t.id) else { return .kept("") }
        posting.insert(t.id)
        defer { posting.remove(t.id) }
        do {
            let (status, body) = try await model.call { try await $0.appleCredit(transactionID: t.id) }
            let text = String(decoding: body.prefix(300), as: UTF8.self)
            let said = text.isEmpty ? String(localized: "The server answered \(status).") : text
            switch status {
            case 200:
                await t.finish()
                let answer = try? model.client?.decode(Billing.self, from: body)
                if let answer { billing = answer }
                guard let added = answer?.added, added != "$0.00" else { return .added(nil) }
                return .added(String(localized: "\(added) of credit added. Thank you!"))
            case 402, 409:
                await t.finish()
                return .refused(said)
            default:
                return .kept(said)
            }
        } catch {
            return .kept(describe(error))
        }
    }

    // MARK: purchases left over

    /// From launch: purchases that end outside the sheet (Ask to Buy approved later, a crash, no network), and the
    /// out-of-credit card when a model call is refused.
    func listen(_ model: AppModel) {
        guard updates == nil else { return }
        updates = Task { [weak self, weak model] in
            for await result in StoreKit.Transaction.updates {
                guard let self, let model else { return }
                await self.leftover(result, model: model)
            }
        }
        watch = NotificationCenter.default.addObserver(forName: .outOfCredit, object: nil, queue: .main) { [weak self, weak model] _ in
            guard let self, let model else { return }
            Task { @MainActor in await self.offer(model) }
        }
    }

    /// Once signed in: every purchase not finished yet, sent again (the server credits each one once).
    func sendUnfinished(_ model: AppModel) async {
        guard !model.onDevice else { return }
        for await result in StoreKit.Transaction.unfinished {
            await leftover(result, model: model)
        }
    }

    private func leftover(_ result: VerificationResult<StoreKit.Transaction>, model: AppModel) async {
        guard case .verified(let t) = result, t.productType == .consumable,
              model.client != nil, !model.onDevice else { return }
        if billing == nil { await refresh(model) }
        // Bought while another account was signed in on this device: left for that one.
        if let mine = billing?.storeAccount.flatMap({ UUID(uuidString: $0) }), let theirs = t.appAccountToken, mine != theirs { return }
        switch await post(t, model: model) {
        case .added(let words?): model.show(words)
        case .refused(let why): model.show(why)
        case .added(nil), .kept: break
        }
    }

    // MARK: out of credit

    /// The out-of-credit card, at most once a minute, and only when the App Store sells credit here
    /// (the desktop's `offerCredit`). The error line stays where the call failed.
    func offer(_ model: AppModel) async {
        guard !offering, Date().timeIntervalSince(offered) >= 60, model.client != nil, !model.onDevice else { return }
        offering = true
        await refresh(model)
        offering = false
        guard sells else { return }
        offered = Date()
        OutOfCreditCard.present(model)
    }
}

/// The sheet over whatever is on screen (a chat, settings): presented by UIKit, as approvals are.
enum OutOfCreditCard {
    private final class Box { weak var sheet: UIViewController? }

    @MainActor
    static func present(_ model: AppModel) {
        let box = Box()
        let card = NavigationStack { OutOfCreditView(close: { box.sheet?.dismiss(animated: true) }) }
        let host = UIHostingController(rootView: card.themedApp().environment(model))
        host.modalPresentationStyle = .pageSheet
        host.sheetPresentationController?.detents = [.medium(), .large()]
        host.sheetPresentationController?.prefersGrabberVisible = true
        box.sheet = host
        Presenter.present(host)
    }
}

// MARK: Add credit

/// The packs the server sells, each with the App Store's price, and buying one.
struct AddCreditView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var loading = true
    /// The product being bought.
    @State private var buying: String?
    @State private var note: String?

    private struct Offer: Identifiable {
        let pack: Billing.StorePack
        let product: Product
        var id: String { pack.productId }
    }

    private var offers: [Offer] {
        let credit = model.credit
        return (credit.billing?.applePacks ?? []).compactMap { pack in
            credit.products[pack.productId].map { Offer(pack: pack, product: $0) }
        }
    }

    var body: some View {
        NavigationStack {
            List {
                Group {
                    Section {
                        if loading {
                            ProgressView().frame(maxWidth: .infinity)
                        } else if offers.isEmpty {
                            Text("Purchases aren't available on this device.").foregroundStyle(.secondary)
                        } else {
                            ForEach(offers) { offer in
                                Button { Task { await buy(offer.product) } } label: {
                                    HStack {
                                        Text(String(localized: "\(offer.pack.credit) of credit")).font(.headline)
                                        Spacer()
                                        if buying == offer.product.id {
                                            ProgressView()
                                            Text("Buying…").foregroundStyle(.secondary)
                                        } else {
                                            Text(offer.product.displayPrice).monospacedDigit()
                                        }
                                    }
                                }
                                .disabled(buying != nil)
                                .accessibilityIdentifier("credit-\(offer.pack.productId)")
                            }
                        }
                    } header: {
                        Text("Choose how much credit to add.")
                    } footer: {
                        Text("Credit is in US dollars and never expires.")
                    }
                    if let note {
                        Section { Text(note) }
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .navigationTitle("Add credit")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
            .task {
                await model.credit.loadProducts(model)
                loading = false
            }
        }
    }

    private func buy(_ product: Product) async {
        buying = product.id
        note = nil
        note = await model.credit.buy(product, model: model)
        buying = nil
    }
}
