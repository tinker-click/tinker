import CoreMIDI
import Foundation

/// MIDI for apps (`navigator.requestMIDIAccess` in the runtime; docs/midi-protocol.md).
/// The runtime's calls (`midi_access`, `midi_open`, `midi_close`, `midi_send`) land in
/// `MidiOwner`, one per app on screen; `MidiHub` holds the one CoreMIDI client they share.

/// What a message may be, apart from CoreMIDI (also what the tests of the logic check).
enum MidiRules {
    static let maxBytes = 64 * 1024
    static let maxOpenPorts = 64

    static func isSysex(_ data: [Int]) -> Bool { data.first == 0xF0 }

    /// Throws what the page sees when `data` may not be sent.
    static func validate(_ data: [Any]?, sysex: Bool) throws -> [UInt8] {
        guard let data, !data.isEmpty else { throw APIError.server("A MIDI message needs at least one byte.") }
        guard data.count <= maxBytes else { throw APIError.server("A MIDI message can be at most 64 KiB.") }
        var bytes = [UInt8]()
        bytes.reserveCapacity(data.count)
        for item in data {
            guard let n = (item as? NSNumber)?.intValue, (0...255).contains(n) else {
                throw APIError.server("MIDI bytes must be whole numbers from 0 to 255.")
            }
            bytes.append(UInt8(n))
        }
        guard bytes[0] >= 0x80 else { throw APIError.server("A MIDI message starts with a status byte (running status is not accepted).") }
        if bytes[0] == 0xF0 && !sysex { throw APIError.server("System exclusive was not allowed.") }
        return bytes
    }

    /// Bytes of the MIDI 1.0 messages in a stream of Universal MIDI Packet words (what
    /// CoreMIDI delivers), whole sysex messages put back together in `sysex`. `sysex`
    /// is kept between calls for one source; messages are not delivered for it when
    /// `allowSysex` is false.
    static func messages(fromWords words: [UInt32], sysex: inout [UInt8]?, allowSysex: Bool) -> [[UInt8]] {
        var out: [[UInt8]] = []
        var i = 0
        while i < words.count {
            let w = words[i]
            let type = w >> 28
            let size: Int
            switch type {
            case 0, 1, 2: size = 1
            case 3, 4: size = 2
            case 5: size = 4
            default: size = 1
            }
            defer { i += size }
            switch type {
            case 1:
                let status = UInt8((w >> 16) & 0xFF)
                let d1 = UInt8((w >> 8) & 0x7F), d2 = UInt8(w & 0x7F)
                switch status {
                case 0xF1, 0xF3: out.append([status, d1])
                case 0xF2: out.append([status, d1, d2])
                default: out.append([status])
                }
            case 2:
                let status = UInt8((w >> 16) & 0xFF)
                let d1 = UInt8((w >> 8) & 0x7F), d2 = UInt8(w & 0x7F)
                out.append(status >> 4 == 0xC || status >> 4 == 0xD ? [status, d1] : [status, d1, d2])
            case 3 where i + 1 < words.count:
                let part = (w >> 20) & 0xF, count = min(Int((w >> 16) & 0xF), 6)
                let all = [UInt8((w >> 8) & 0x7F), UInt8(w & 0x7F)]
                    + [24, 16, 8, 0].map { UInt8((words[i + 1] >> UInt32($0)) & 0x7F) }
                let chunk = Array(all.prefix(count))
                switch part {
                case 0, 1: sysex = [0xF0] + chunk
                case 2: sysex?.append(contentsOf: chunk)
                default: sysex?.append(contentsOf: chunk)
                }
                if part == 0 || part == 3 {
                    if var done = sysex, allowSysex, done.count < maxBytes { done.append(0xF7); out.append(done) }
                    sysex = nil
                } else if (sysex?.count ?? 0) > maxBytes {
                    sysex = nil
                }
            default:
                break
            }
        }
        return out
    }
}

/// The CoreMIDI client, and the owners to tell when a device comes or goes.
@MainActor
final class MidiHub {
    static let shared = MidiHub()

    private var client = MIDIClientRef()
    private var owners = NSHashTable<MidiOwner>.weakObjects()

    func register(_ owner: MidiOwner) throws -> MIDIClientRef {
        if client == 0 {
            let status = MIDIClientCreateWithBlock("Tinker" as CFString, &client) { notification in
                let kind = notification.pointee.messageID
                guard kind == .msgSetupChanged || kind == .msgObjectAdded || kind == .msgObjectRemoved else { return }
                DispatchQueue.main.async { MidiHub.shared.changed() }
            }
            guard status == noErr else { client = 0; throw APIError.server("MIDI is not available on this device.") }
        }
        owners.add(owner)
        return client
    }

    func unregister(_ owner: MidiOwner) { owners.remove(owner) }

    private func changed() {
        for owner in owners.allObjects { owner.devicesChanged() }
    }
}

/// One app's MIDI: what it was allowed, the ports it opened, and the way back to its page.
@MainActor
final class MidiOwner {
    /// Sends a message to the page (`WidgetWebView.Coordinator.post`).
    var post: ([String: Any]) -> Void = { _ in }

    private var client = MIDIClientRef()
    private(set) var granted = false
    private(set) var sysex = false { didSet { sysexFlag.value = sysex } }
    private var inputPort = MIDIPortRef(), outputPort = MIDIPortRef()
    private var opened: Set<String> = []
    private var connected: [String: MIDIEndpointRef] = [:]
    private var last: (inputs: [[String: Any]], outputs: [[String: Any]])?
    private let sends = DispatchQueue(label: "tinker.midi.send", qos: .userInitiated)

    deinit {
        let input = inputPort, output = outputPort
        if input != 0 { MIDIPortDispose(input) }
        if output != 0 { MIDIPortDispose(output) }
    }

    // MARK: calls

    /// The user allowed it; the lists of devices, and from now on changes to them.
    func access(sysex wantsSysex: Bool) throws -> [String: Any] {
        client = try MidiHub.shared.register(self)
        granted = true
        sysex = sysex || wantsSysex
        let lists = ports()
        last = lists
        return ["inputs": lists.inputs, "outputs": lists.outputs]
    }

    func open(_ id: String) throws {
        try requireAccess()
        guard !opened.contains(id) else { return }
        guard opened.count < MidiRules.maxOpenPorts else { throw APIError.server("Too many MIDI ports are open.") }
        guard let endpoint = Self.endpoint(id) else { throw APIError.server("No such MIDI port.") }
        if id.hasPrefix("in:") {
            try connect(id, endpoint)
        } else if outputPort == 0 {
            guard MIDIOutputPortCreate(client, "Tinker out" as CFString, &outputPort) == noErr else {
                throw APIError.server("The MIDI port could not be opened.")
            }
        }
        opened.insert(id)
        reportPorts()
    }

    func close(_ id: String) throws {
        try requireAccess()
        guard opened.remove(id) != nil else { return }
        if let endpoint = connected.removeValue(forKey: id) { MIDIPortDisconnectSource(inputPort, endpoint) }
        reportPorts()
    }

    func send(_ id: String, data: [Any]?, delay: Double) throws {
        try requireAccess()
        let bytes = try MidiRules.validate(data, sysex: sysex)
        guard id.hasPrefix("out:"), opened.contains(id) else { throw APIError.server("The MIDI port is not open.") }
        guard let endpoint = Self.endpoint(id) else { throw APIError.server("The MIDI device is gone.") }
        let port = outputPort
        let time = Self.hostTime(afterMilliseconds: delay)
        sends.async { Self.send(bytes, to: endpoint, through: port, at: time) }
    }

    /// The app is gone: its ports close, and it hears no more.
    func shutDown() {
        for (_, endpoint) in connected { MIDIPortDisconnectSource(inputPort, endpoint) }
        connected = [:]
        opened = []
        granted = false
        MidiHub.shared.unregister(self)
    }

    private func requireAccess() throws {
        guard granted else { throw APIError.server("MIDI access was not requested.") }
    }

    // MARK: devices

    /// A device came or went: the page gets the lists again, when they differ.
    func devicesChanged() {
        guard granted else { return }
        reportPorts()
    }

    private func reportPorts() {
        let now = ports()
        // A port that vanished shows once as disconnected, then is dropped.
        var gone: (inputs: [[String: Any]], outputs: [[String: Any]]) = ([], [])
        if let last {
            gone.inputs = last.inputs.filter { p in !now.inputs.contains { $0["id"] as? String == p["id"] as? String } }
            gone.outputs = last.outputs.filter { p in !now.outputs.contains { $0["id"] as? String == p["id"] as? String } }
        }
        let missing = gone.inputs + gone.outputs
        for p in missing { if let id = p["id"] as? String { disconnect(id) } }
        let old = last.map { Self.signature($0.inputs + $0.outputs) }
        last = now
        guard old != Self.signature(now.inputs + now.outputs) || !missing.isEmpty else { return }
        post(["__tenkts": "midi", "ev": "ports",
              "inputs": now.inputs + gone.inputs.map { $0.merging(["state": "disconnected", "connection": "closed"]) { $1 } },
              "outputs": now.outputs + gone.outputs.map { $0.merging(["state": "disconnected", "connection": "closed"]) { $1 } }])
    }

    private func disconnect(_ id: String) {
        if let endpoint = connected.removeValue(forKey: id) { MIDIPortDisconnectSource(inputPort, endpoint) }
        opened.remove(id)
    }

    private static func signature(_ ports: [[String: Any]]) -> [String] {
        ports.map { "\($0["id"] ?? "")|\($0["name"] ?? "")|\($0["state"] ?? "")|\($0["connection"] ?? "")" }
    }

    private func ports() -> (inputs: [[String: Any]], outputs: [[String: Any]]) {
        let inputs = (0..<MIDIGetNumberOfSources()).map { describe(MIDIGetSource($0), input: true) }
        let outputs = (0..<MIDIGetNumberOfDestinations()).map { describe(MIDIGetDestination($0), input: false) }
        return (inputs, outputs)
    }

    private func describe(_ endpoint: MIDIEndpointRef, input: Bool) -> [String: Any] {
        let id = Self.id(endpoint, input: input)
        func text(_ key: CFString) -> String {
            var value: Unmanaged<CFString>?
            guard MIDIObjectGetStringProperty(endpoint, key, &value) == noErr, let value else { return "" }
            return value.takeRetainedValue() as String
        }
        var offline: Int32 = 0
        MIDIObjectGetIntegerProperty(endpoint, kMIDIPropertyOffline, &offline)
        return ["id": id, "name": text(kMIDIPropertyDisplayName), "manufacturer": text(kMIDIPropertyManufacturer),
                "state": offline == 0 ? "connected" : "disconnected",
                "connection": opened.contains(id) ? "open" : "closed", "type": input ? "input" : "output"]
    }

    private static func id(_ endpoint: MIDIEndpointRef, input: Bool) -> String {
        var unique: Int32 = 0
        MIDIObjectGetIntegerProperty(endpoint, kMIDIPropertyUniqueID, &unique)
        return (input ? "in:" : "out:") + String(unique)
    }

    private static func endpoint(_ id: String) -> MIDIEndpointRef? {
        let input = id.hasPrefix("in:")
        guard input || id.hasPrefix("out:") else { return nil }
        let count = input ? MIDIGetNumberOfSources() : MIDIGetNumberOfDestinations()
        for i in 0..<count {
            let e = input ? MIDIGetSource(i) : MIDIGetDestination(i)
            if Self.id(e, input: input) == id { return e }
        }
        return nil
    }

    // MARK: messages in

    private func connect(_ id: String, _ endpoint: MIDIEndpointRef) throws {
        if inputPort == 0 {
            // Words arrive on a CoreMIDI thread; the page hears them from the main queue.
            var sysexParts: [MIDIEndpointRef: [UInt8]] = [:]
            let status = MIDIInputPortCreateWithProtocol(client, "Tinker in" as CFString, ._1_0, &inputPort) { [weak self] list, source in
                let key = source.map { MIDIEndpointRef(UInt(bitPattern: $0)) } ?? 0
                var words: [UInt32] = []
                var packet = UnsafeRawPointer(list).advanced(by: MemoryLayout<MIDIEventList>.offset(of: \.packet)!)
                    .assumingMemoryBound(to: MIDIEventPacket.self)
                for _ in 0..<list.pointee.numPackets {
                    let count = Int(packet.pointee.wordCount)
                    let base = UnsafeRawPointer(packet).advanced(by: MemoryLayout<MIDIEventPacket>.offset(of: \.words)!)
                        .assumingMemoryBound(to: UInt32.self)
                    words.append(contentsOf: UnsafeBufferPointer(start: base, count: count))
                    packet = UnsafePointer(MIDIEventPacketNext(packet))
                }
                // Sysex that was not allowed is dropped here, but still read through to its end.
                let allow = self?.sysexAllowed ?? false
                var part = sysexParts[key]
                let found = MidiRules.messages(fromWords: words, sysex: &part, allowSysex: allow)
                sysexParts[key] = part
                if found.isEmpty { return }
                DispatchQueue.main.async { self?.deliver(found, from: key) }
            }
            guard status == noErr else { inputPort = 0; throw APIError.server("The MIDI port could not be opened.") }
        }
        guard MIDIPortConnectSource(inputPort, endpoint, nil) == noErr else {
            throw APIError.server("The MIDI port could not be opened.")
        }
        connected[id] = endpoint
    }

    /// Read from the CoreMIDI thread: a plain copy, updated on the main actor.
    private nonisolated var sysexAllowed: Bool { sysexFlag.value }
    private nonisolated let sysexFlag = Flag()

    private final class Flag: @unchecked Sendable {
        private let lock = NSLock()
        private var stored = false
        var value: Bool {
            get { lock.lock(); defer { lock.unlock() }; return stored }
            set { lock.lock(); stored = newValue; lock.unlock() }
        }
    }

    private func deliver(_ messages: [[UInt8]], from source: MIDIEndpointRef) {
        guard let id = connected.first(where: { $0.value == source })?.key else { return }
        for bytes in messages {
            if bytes.first == 0xF0 && !sysex { continue }
            post(["__tenkts": "midi", "ev": "message", "id": id, "data": bytes.map { Int($0) }])
        }
    }

    // MARK: messages out

    private static let timebase: mach_timebase_info_data_t = {
        var info = mach_timebase_info_data_t()
        mach_timebase_info(&info)
        return info
    }()

    /// The CoreMIDI timestamp `milliseconds` from now (0: as soon as possible).
    private static func hostTime(afterMilliseconds ms: Double) -> MIDITimeStamp {
        guard ms > 0, ms.isFinite else { return 0 }
        let ticks = ms * 1_000_000 * Double(timebase.denom) / Double(timebase.numer)
        return mach_absolute_time() + MIDITimeStamp(min(ticks, 3_600_000_000_000))
    }

    private nonisolated static func send(_ bytes: [UInt8], to endpoint: MIDIEndpointRef, through port: MIDIPortRef, at time: MIDITimeStamp) {
        let size = bytes.count + 256
        let storage = UnsafeMutableRawPointer.allocate(byteCount: size, alignment: MemoryLayout<MIDIPacketList>.alignment)
        defer { storage.deallocate() }
        let list = storage.bindMemory(to: MIDIPacketList.self, capacity: 1)
        let packet = MIDIPacketListInit(list)
        _ = MIDIPacketListAdd(list, size, packet, time, bytes.count, bytes)
        MIDISend(port, endpoint, list)
    }
}
