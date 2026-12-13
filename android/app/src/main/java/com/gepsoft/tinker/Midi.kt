package com.gepsoft.tinker

import android.content.Context
import android.media.midi.MidiDevice
import android.media.midi.MidiDeviceInfo
import android.media.midi.MidiInputPort
import android.media.midi.MidiManager
import android.media.midi.MidiOutputPort
import android.media.midi.MidiReceiver
import android.os.Handler
import android.os.HandlerThread
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONArray
import org.json.JSONObject
import kotlin.coroutines.resume

/**
 * `navigator.requestMIDIAccess` for the apps (docs/midi-protocol.md; Midi.swift on iOS,
 * src-tauri/src/midi.rs on the desktop): the page's polyfill calls `midi_access`, `midi_open`,
 * `midi_close` and `midi_send` through the bridge, and the host answers with `midi` events
 * (`message`, `ports`). Android's `MidiManager` does the rest. Everything that touches a device
 * runs on one handler thread, so the UI thread is never held up.
 *
 * One `MidiClient` per window (it owns the ports that window opened and closes them with it);
 * `MidiHub` is what they share: the manager, the thread and the hot-plug callback.
 */
private object MidiHub {
    private val clients = mutableSetOf<MidiClient>()
    private var thread: HandlerThread? = null
    private var manager: MidiManager? = null
    lateinit var handler: Handler; private set

    private val callback = object : MidiManager.DeviceCallback() {
        override fun onDeviceAdded(device: MidiDeviceInfo) = changed()
        override fun onDeviceRemoved(device: MidiDeviceInfo) = changed()
    }

    private fun changed() {
        val all = synchronized(this) { clients.toList() }
        all.forEach { it.refresh() }
    }

    /** The manager (null where the device has no MIDI), and the client now gets hot-plug events. */
    @Synchronized
    fun join(context: Context, client: MidiClient): MidiManager? {
        val m = manager ?: (context.applicationContext.getSystemService(Context.MIDI_SERVICE) as? MidiManager) ?: return null
        manager = m
        if (clients.isEmpty()) {
            val t = HandlerThread("tinker-midi").also { it.start() }
            thread = t
            handler = Handler(t.looper)
            m.registerDeviceCallback(callback, handler)
        }
        clients.add(client)
        return m
    }

    @Synchronized
    fun leave(client: MidiClient) {
        if (!clients.remove(client) || clients.isNotEmpty()) return
        manager?.unregisterDeviceCallback(callback)
        thread?.quitSafely()
        thread = null
    }
}

class MidiClient(private val context: Context, private val emit: (List<JSONObject>) -> Unit) {
    /** One port of a device, as the page sees it. */
    private class Port(val id: String, val type: String, val info: MidiDeviceInfo, val number: Int, val name: String) {
        var present = true
        var output: MidiOutputPort? = null // a page's input
        var input: MidiInputPort? = null // a page's output
        val isOpen get() = output != null || input != null
    }

    private class Open(val device: MidiDevice) { var users = 0 }

    private val lock = Any()
    private val ports = LinkedHashMap<String, Port>()
    private val devices = mutableMapOf<Int, Open>()
    private val opening = Mutex()
    @Volatile private var manager: MidiManager? = null
    @Volatile private var closed = false
    /** What the user allowed this window (a sysex grant stays). */
    private var sysexAllowed = false
    private val splitters = mutableMapOf<String, MidiSplitter>()

    /** `midi_access`, after the user allowed it: starts watching and answers the lists. */
    fun access(sysex: Boolean): JSONObject {
        if (sysex) sysexAllowed = true
        synchronized(splitters) { splitters.values.forEach { it.sysexAllowed = sysexAllowed } }
        val m = manager ?: MidiHub.join(context, this) ?: throw ApiError.Server("MIDI is not available on this device.")
        manager = m
        closed = false
        scan()
        return lists()
    }

    /** A device came or went. */
    fun refresh() {
        if (manager == null || closed) return
        scan()
        sendPorts()
        // Ports of a device that is gone were shown as disconnected once; now they go.
        val gone = synchronized(lock) { ports.values.filter { !it.present }.also { g -> g.forEach { ports.remove(it.id) } } }
        gone.forEach { release(it) }
    }

    @Suppress("DEPRECATION")
    private fun scan() {
        val m = manager ?: return
        val now = m.devices
        synchronized(lock) {
            val seen = mutableSetOf<String>()
            for (info in now) {
                val name = info.properties.getString(MidiDeviceInfo.PROPERTY_NAME).orEmpty()
                for (p in info.ports) {
                    // Android's output port is where a device sends from: the page's input.
                    val type = if (p.type == MidiDeviceInfo.PortInfo.TYPE_OUTPUT) "input" else "output"
                    val id = "${if (type == "input") "in" else "out"}:${info.id}:${p.portNumber}"
                    seen.add(id)
                    val port = ports[id]
                    if (port == null) ports[id] = Port(id, type, info, p.portNumber, p.name.ifEmpty { name })
                    else port.present = true
                }
            }
            for (p in ports.values) if (p.id !in seen) p.present = false
        }
    }

    private fun lists(): JSONObject {
        val inputs = JSONArray()
        val outputs = JSONArray()
        synchronized(lock) {
            for (p in ports.values) {
                val o = JSONObject().put("id", p.id).put("name", p.name)
                    .put("manufacturer", p.info.properties.getString(MidiDeviceInfo.PROPERTY_MANUFACTURER).orEmpty())
                    .put("state", if (p.present) "connected" else "disconnected")
                    .put("connection", if (p.isOpen) "open" else "closed").put("type", p.type)
                (if (p.type == "input") inputs else outputs).put(o)
            }
        }
        return JSONObject().put("inputs", inputs).put("outputs", outputs)
    }

    private fun port(args: JSONObject): Port {
        val id = args.optString("id")
        return synchronized(lock) { ports[id] } ?: throw ApiError.Server("There is no MIDI port “$id”.")
    }

    /** `midi_open`. */
    suspend fun open(args: JSONObject) {
        val p = port(args)
        if (!p.present) throw ApiError.Server("The MIDI device is not connected.")
        opening.withLock {
            if (p.isOpen) return
            if (synchronized(lock) { ports.values.count { it.isOpen } } >= MAX_OPEN) throw ApiError.Server("Too many MIDI ports are open.")
            val device = deviceFor(p.info)
            try {
                if (p.type == "input") {
                    val out = device.openOutputPort(p.number) ?: throw ApiError.Server("The MIDI port could not be opened.")
                    val splitter = MidiSplitter(sysexAllowed)
                    synchronized(splitters) { splitters[p.id] = splitter }
                    out.connect(object : MidiReceiver() {
                        override fun onSend(msg: ByteArray, offset: Int, count: Int, timestamp: Long) {
                            if (closed) return
                            val whole = splitter.feed(msg, offset, count)
                            if (whole.isEmpty()) return
                            emit(whole.map { m ->
                                JSONObject().put("__tenkts", "midi").put("ev", "message").put("id", p.id)
                                    .put("data", JSONArray().also { a -> m.forEach { a.put(it.toInt() and 0xFF) } })
                            })
                        }
                    })
                    p.output = out
                } else {
                    p.input = device.openInputPort(p.number) ?: throw ApiError.Server("The MIDI port is in use by another app.")
                }
            } catch (e: Exception) {
                release(p)
                if (e is ApiError) throw e
                throw ApiError.Server("The MIDI port could not be opened.")
            }
            synchronized(devices) { devices[p.info.id]!!.users++ }
        }
        sendPorts()
    }

    /** `midi_close`. */
    fun close(args: JSONObject) {
        release(port(args))
        sendPorts()
    }

    /** `midi_send`: checked here, then written on the MIDI thread, at `delay` ms from now. */
    fun send(args: JSONObject) {
        val p = port(args)
        val list = args.optJSONArray("data") ?: throw ApiError.Server("The message is empty.")
        val items = List(list.length()) { list.opt(it) }
        MidiMessages.problem(items, sysexAllowed)?.let { throw ApiError.Server(it) }
        if (p.type != "output") throw ApiError.Server("That MIDI port is an input.")
        val port = p.input ?: throw ApiError.Server("The MIDI port is not open.")
        val data = MidiMessages.toBytes(items)
        val delay = args.optDouble("delay", 0.0).let { if (it.isNaN() || it <= 0) 0.0 else minOf(it, MAX_DELAY_MS) }
        // 0: now. Else a time on System.nanoTime's clock, which is what Android's `send` takes.
        val at = if (delay == 0.0) 0L else System.nanoTime() + (delay * 1_000_000).toLong()
        MidiHub.handler.post {
            try { port.send(data, 0, data.size, at) } catch (e: Exception) { /* the device went away */ }
        }
    }

    /** The window is gone (or loaded again): close its ports and stop watching. */
    fun shutdown() {
        closed = true
        val all = synchronized(lock) { ports.values.toList().also { ports.clear() } }
        all.forEach { release(it) }
        MidiHub.leave(this)
        manager = null
    }

    /** The page started afresh: what it had open is closed. */
    fun reset() = shutdown()

    /** The full lists, as a `ports` event. */
    private fun sendPorts() {
        val l = lists()
        emit(listOf(JSONObject().put("__tenkts", "midi").put("ev", "ports")
            .put("inputs", l.getJSONArray("inputs")).put("outputs", l.getJSONArray("outputs"))))
    }

    private suspend fun deviceFor(info: MidiDeviceInfo): MidiDevice {
        synchronized(devices) { devices[info.id]?.let { return it.device } }
        val m = manager ?: throw ApiError.Server("MIDI is not available.")
        val device = suspendCancellableCoroutine<MidiDevice?> { k ->
            m.openDevice(info, { d -> k.resume(d) }, MidiHub.handler)
        } ?: throw ApiError.Server("The MIDI device could not be opened.")
        synchronized(devices) { devices[info.id] = Open(device) }
        return device
    }

    /** Close a port, and its device when no port of this window uses it. */
    private fun release(p: Port) {
        val was = p.isOpen
        p.output?.let { runCatching { it.close() } }
        p.input?.let { runCatching { it.close() } }
        p.output = null
        p.input = null
        synchronized(splitters) { splitters.remove(p.id) }
        val device = synchronized(devices) {
            val open = devices[p.info.id]
            if (open != null && was) open.users--
            if (open != null && open.users <= 0) devices.remove(p.info.id)?.device else null
        }
        device?.let { runCatching { it.close() } }
    }

    private companion object {
        const val MAX_OPEN = 64
        /** Longer than any piece of music asks for; keeps the nanosecond arithmetic from overflowing. */
        const val MAX_DELAY_MS = 3_600_000.0
    }
}
