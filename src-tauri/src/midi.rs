//! MIDI for apps (the native side of the polyfilled `navigator.requestMIDIAccess`; see
//! docs/midi-protocol.md). `midir` talks to CoreMIDI, WinMM and ALSA.
//!
//! A client is one widget frame (the host page names it). It gets events only for the ports it
//! opened, and its ports close when it goes away. Sysex is allowed per client, checked here.

use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use serde_json::{json, Value};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc, Mutex, Weak,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter};

/// The event the host page forwards to the client's frame.
const EVENT: &str = "midi://event";
const MAX_MESSAGE: usize = 64 * 1024;
const MAX_OPEN_PORTS: usize = 64;
const MAX_DELAY_MS: f64 = 10.0 * 60.0 * 1000.0;
const MAX_SCHEDULED: usize = 4096;
const POLL: Duration = Duration::from_millis(1500);
const SYSEX_DENIED: &str = "System exclusive was not allowed.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    In,
    Out,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::In => "input",
            Kind::Out => "output",
        }
    }
}

/// A device port as last seen.
#[derive(Clone, PartialEq, Debug)]
struct Known {
    id: String,
    name: String,
    kind: Kind,
    connected: bool,
}

enum Open {
    /// Held so the connection stays open; dropping it closes the port.
    In(#[allow(dead_code)] MidiInputConnection<()>),
    Out(Arc<Mutex<MidiOutputConnection>>),
}

struct Client {
    /// The window label events go to.
    target: String,
    sysex: bool,
    ports: HashMap<String, Open>,
}

struct Timed {
    at: Instant,
    seq: u64,
    out: Weak<Mutex<MidiOutputConnection>>,
    data: Vec<u8>,
}

impl PartialEq for Timed {
    fn eq(&self, o: &Self) -> bool {
        (self.at, self.seq) == (o.at, o.seq)
    }
}
impl Eq for Timed {}
impl PartialOrd for Timed {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Timed {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        (self.at, self.seq).cmp(&(o.at, o.seq))
    }
}

#[derive(Default)]
struct Inner {
    clients: Mutex<HashMap<String, Client>>,
    known: Mutex<Vec<Known>>,
    watching: AtomicBool,
    scheduled: Arc<AtomicUsize>,
    timer: Mutex<Option<mpsc::Sender<Timed>>>,
    seq: AtomicUsize,
}

#[derive(Clone, Default)]
pub struct Midi(Arc<Inner>);

// ---- Pure logic (tested below) ----

/// `in:<id>` / `out:<id>` split into its kind and the platform's own id.
fn parse_id(id: &str) -> Result<(Kind, &str), String> {
    if let Some(rest) = id.strip_prefix("in:") {
        Ok((Kind::In, rest))
    } else if let Some(rest) = id.strip_prefix("out:") {
        Ok((Kind::Out, rest))
    } else {
        Err("Unknown MIDI port.".into())
    }
}

fn port_id(kind: Kind, native: &str) -> String {
    match kind {
        Kind::In => format!("in:{native}"),
        Kind::Out => format!("out:{native}"),
    }
}

/// The bytes of one message to send: non-empty, each 0-255, at most 64 KiB, a status byte
/// first (no running status), and no system exclusive unless it was approved.
fn validate_message(data: &Value, sysex: bool) -> Result<Vec<u8>, String> {
    let arr = data
        .as_array()
        .ok_or("MIDI data must be an array of bytes.")?;
    if arr.is_empty() {
        return Err("A MIDI message cannot be empty.".into());
    }
    if arr.len() > MAX_MESSAGE {
        return Err("A MIDI message can be at most 64 KiB.".into());
    }
    let mut bytes = Vec::with_capacity(arr.len());
    for v in arr {
        match v.as_u64() {
            Some(n) if n <= 255 => bytes.push(n as u8),
            _ => return Err("Every MIDI byte must be an integer from 0 to 255.".into()),
        }
    }
    if bytes[0] < 0x80 {
        return Err("A MIDI message must start with a status byte.".into());
    }
    if bytes[0] == 0xF0 && !sysex {
        return Err(SYSEX_DENIED.into());
    }
    Ok(bytes)
}

/// Milliseconds from now, as the host schedules them; none or negative is now.
fn delay_of(v: &Value) -> Result<Duration, String> {
    match v.as_f64() {
        None if v.is_null() => Ok(Duration::ZERO),
        None => Err("The delay must be a number of milliseconds.".into()),
        Some(ms) if !ms.is_finite() => Err("The delay must be a number of milliseconds.".into()),
        Some(ms) => Ok(Duration::from_secs_f64(
            ms.clamp(0.0, MAX_DELAY_MS) / 1000.0,
        )),
    }
}

/// The ports to report after a scan: everything now present, then devices that just went away
/// (once, as "disconnected"; the scan after that drops them).
fn merge_ports(prev: &[Known], now: Vec<Known>) -> Vec<Known> {
    let mut out = now;
    for p in prev {
        if p.connected && !out.iter().any(|k| k.id == p.id) {
            out.push(Known {
                connected: false,
                ..p.clone()
            });
        }
    }
    out
}

impl Midi {
    // ---- Calls ----

    /// Whether the client already has this much access (no need to ask again).
    pub fn has_grant(&self, client: &str, sysex: bool) -> bool {
        let clients = self.0.clients.lock().unwrap();
        clients.get(client).is_some_and(|c| c.sysex || !sysex)
    }

    /// The user approved: register the client, start watching for devices, list the ports.
    pub fn access(
        &self,
        app: &AppHandle,
        client: &str,
        target: &str,
        sysex: bool,
    ) -> Result<Value, String> {
        {
            let mut clients = self.0.clients.lock().unwrap();
            let c = clients.entry(client.to_string()).or_insert_with(|| Client {
                target: target.to_string(),
                sysex: false,
                ports: HashMap::new(),
            });
            c.target = target.to_string();
            // A later plain request does not take back what the user allowed.
            c.sysex |= sysex;
        }
        self.refresh();
        self.watch(app);
        let clients = self.0.clients.lock().unwrap();
        let c = clients.get(client).ok_or("MIDI access was released.")?;
        let known = self.0.known.lock().unwrap();
        Ok(lists(&known, c))
    }

    pub fn open(&self, app: &AppHandle, client: &str, id: &str) -> Result<Value, String> {
        let (kind, native) = parse_id(id)?;
        let mut clients = self.0.clients.lock().unwrap();
        let c = clients
            .get_mut(client)
            .ok_or("MIDI access was not requested.")?;
        if c.ports.contains_key(id) {
            return Ok(Value::Null);
        }
        if c.ports.len() >= MAX_OPEN_PORTS {
            return Err("Too many MIDI ports are open.".into());
        }
        let unavailable = || "That MIDI port is not available.".to_string();
        let conn = match kind {
            Kind::In => {
                let mut input = MidiInput::new("Tinker").map_err(|e| e.to_string())?;
                // Sysex only reaches the page when it was approved.
                input.ignore(if c.sysex { Ignore::None } else { Ignore::Sysex });
                let port = input.find_port_by_id(native).ok_or_else(unavailable)?;
                let (app, target, cid, pid, sysex) = (
                    app.clone(),
                    c.target.clone(),
                    client.to_string(),
                    id.to_string(),
                    c.sysex,
                );
                Open::In(
                    input
                        .connect(
                            &port,
                            "Tinker input",
                            move |_, data, _| {
                                if data.is_empty() || (data[0] == 0xF0 && !sysex) {
                                    return;
                                }
                                let msg = json!({ "ev": "message", "id": pid, "data": data });
                                let _ = app.emit_to(
                                    target.as_str(),
                                    EVENT,
                                    json!({ "client": cid, "msg": msg }),
                                );
                            },
                            (),
                        )
                        .map_err(|e| e.to_string())?,
                )
            }
            Kind::Out => {
                let output = MidiOutput::new("Tinker").map_err(|e| e.to_string())?;
                let port = output.find_port_by_id(native).ok_or_else(unavailable)?;
                Open::Out(Arc::new(Mutex::new(
                    output
                        .connect(&port, "Tinker output")
                        .map_err(|e| e.to_string())?,
                )))
            }
        };
        c.ports.insert(id.to_string(), conn);
        Ok(Value::Null)
    }

    pub fn close(&self, client: &str, id: &str) -> Result<Value, String> {
        parse_id(id)?;
        let mut clients = self.0.clients.lock().unwrap();
        let c = clients
            .get_mut(client)
            .ok_or("MIDI access was not requested.")?;
        c.ports.remove(id);
        Ok(Value::Null)
    }

    pub fn send(
        &self,
        client: &str,
        id: &str,
        data: &Value,
        delay: &Value,
    ) -> Result<Value, String> {
        let (kind, _) = parse_id(id)?;
        if kind != Kind::Out {
            return Err("That is not a MIDI output.".into());
        }
        let delay = delay_of(delay)?;
        let out = {
            let clients = self.0.clients.lock().unwrap();
            let c = clients
                .get(client)
                .ok_or("MIDI access was not requested.")?;
            let bytes = validate_message(data, c.sysex)?;
            match c.ports.get(id) {
                Some(Open::Out(o)) => (o.clone(), bytes),
                _ => return Err("Open the MIDI output before sending.".into()),
            }
        };
        let (out, bytes) = out;
        if delay.is_zero() {
            out.lock()
                .unwrap()
                .send(&bytes)
                .map_err(|e| e.to_string())?;
        } else {
            self.schedule(Timed {
                at: Instant::now() + delay,
                seq: self.0.seq.fetch_add(1, Ordering::Relaxed) as u64,
                out: Arc::downgrade(&out),
                data: bytes,
            })?;
        }
        Ok(Value::Null)
    }

    /// The frame (or window) went away: close its ports.
    pub fn release(&self, client: &str) {
        let gone = self.0.clients.lock().unwrap().remove(client);
        drop(gone);
    }

    /// Every client whose id starts with `prefix` (a task's frames, a closed window).
    pub fn release_prefix(&self, prefix: &str) {
        let gone: Vec<Client> = {
            let mut clients = self.0.clients.lock().unwrap();
            let keys: Vec<String> = clients
                .keys()
                .filter(|k| k.starts_with(prefix))
                .cloned()
                .collect();
            keys.iter().filter_map(|k| clients.remove(k)).collect()
        };
        drop(gone);
    }

    // ---- Timer and device watching ----

    /// Messages with a delay go through one thread that sleeps until the next is due.
    fn schedule(&self, msg: Timed) -> Result<(), String> {
        if self.0.scheduled.fetch_add(1, Ordering::SeqCst) >= MAX_SCHEDULED {
            self.0.scheduled.fetch_sub(1, Ordering::SeqCst);
            return Err("Too many MIDI messages are waiting to be sent.".into());
        }
        let mut timer = self.0.timer.lock().unwrap();
        let tx = timer.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel::<Timed>();
            let pending = self.0.scheduled.clone();
            std::thread::spawn(move || run_timer(rx, pending));
            tx
        });
        tx.send(msg).map_err(|_| {
            self.0.scheduled.fetch_sub(1, Ordering::SeqCst);
            "The MIDI timer stopped.".to_string()
        })
    }

    /// Scan the devices and keep `known` up to date; whether anything changed.
    fn refresh(&self) -> bool {
        let now = scan();
        let mut known = self.0.known.lock().unwrap();
        let merged = merge_ports(&known, now);
        if merged == *known {
            return false;
        }
        *known = merged;
        true
    }

    /// Poll for devices coming and going (midir has no notifications) while any client is
    /// registered, and tell each client its own lists.
    fn watch(&self, app: &AppHandle) {
        if self.0.watching.swap(true, Ordering::SeqCst) {
            return;
        }
        let (midi, app) = (self.clone(), app.clone());
        std::thread::spawn(move || loop {
            std::thread::sleep(POLL);
            {
                let clients = midi.0.clients.lock().unwrap();
                if clients.is_empty() {
                    // Under the lock, so a client registering now starts a new watcher.
                    midi.0.watching.store(false, Ordering::SeqCst);
                    return;
                }
            }
            if !midi.refresh() {
                continue;
            }
            let mut clients = midi.0.clients.lock().unwrap();
            let known = midi.0.known.lock().unwrap();
            for (cid, c) in clients.iter_mut() {
                // A device that left closes its connections.
                c.ports
                    .retain(|id, _| known.iter().any(|k| &k.id == id && k.connected));
                let mut msg = lists(&known, c);
                msg["ev"] = json!("ports");
                let _ = app.emit_to(
                    c.target.as_str(),
                    EVENT,
                    json!({ "client": cid, "msg": msg }),
                );
            }
        });
    }
}

fn run_timer(rx: mpsc::Receiver<Timed>, pending: Arc<AtomicUsize>) {
    let mut heap: BinaryHeap<Reverse<Timed>> = BinaryHeap::new();
    loop {
        let wait = heap
            .peek()
            .map(|Reverse(t)| t.at.saturating_duration_since(Instant::now()));
        let got = match wait {
            Some(w) if w.is_zero() => Err(mpsc::RecvTimeoutError::Timeout),
            Some(w) => rx.recv_timeout(w),
            None => rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        match got {
            Ok(t) => heap.push(Reverse(t)),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                while heap.peek().is_some_and(|Reverse(t)| t.at <= Instant::now()) {
                    let Reverse(t) = heap.pop().unwrap();
                    pending.fetch_sub(1, Ordering::SeqCst);
                    // A port that was closed in the meantime has nothing to send to.
                    if let Some(out) = t.out.upgrade() {
                        let _ = out.lock().unwrap().send(&t.data);
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn scan() -> Vec<Known> {
    let mut out = Vec::new();
    if let Ok(input) = MidiInput::new("Tinker scan") {
        for p in input.ports() {
            let name = input.port_name(&p).unwrap_or_default();
            out.push(Known {
                id: port_id(Kind::In, &p.id()),
                name,
                kind: Kind::In,
                connected: true,
            });
        }
    }
    if let Ok(output) = MidiOutput::new("Tinker scan") {
        for p in output.ports() {
            let name = output.port_name(&p).unwrap_or_default();
            out.push(Known {
                id: port_id(Kind::Out, &p.id()),
                name,
                kind: Kind::Out,
                connected: true,
            });
        }
    }
    out
}

/// `{inputs, outputs}` as this client sees them (its open ports are "open").
fn lists(known: &[Known], c: &Client) -> Value {
    let port = |k: &Known| {
        json!({
            "id": k.id,
            "name": k.name,
            "manufacturer": "",
            "state": if k.connected { "connected" } else { "disconnected" },
            "connection": if c.ports.contains_key(&k.id) { "open" } else { "closed" },
            "type": k.kind.name(),
        })
    };
    let of = |kind: Kind| {
        known
            .iter()
            .filter(|k| k.kind == kind)
            .map(port)
            .collect::<Vec<_>>()
    };
    json!({ "inputs": of(Kind::In), "outputs": of(Kind::Out) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_messages() {
        assert_eq!(
            validate_message(&json!([144, 60, 100]), false).unwrap(),
            vec![144, 60, 100]
        );
        assert!(validate_message(&json!([]), false).is_err());
        assert!(validate_message(&json!("x"), false).is_err());
        assert!(validate_message(&json!([144, 256]), false).is_err());
        assert!(validate_message(&json!([144, -1]), false).is_err());
        assert!(validate_message(&json!([144, 1.5]), false).is_err());
        assert!(validate_message(&json!([144, "60"]), false).is_err());
        // Running status (no status byte first) is not accepted.
        assert!(validate_message(&json!([60, 100]), false).is_err());
        let big = vec![0x90u8; MAX_MESSAGE + 1];
        assert!(validate_message(&json!(big), false).is_err());
        let ok = vec![0x90u8; MAX_MESSAGE];
        assert!(validate_message(&json!(ok), false).is_ok());
    }

    #[test]
    fn sysex_needs_the_stronger_grant() {
        let msg = json!([0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7]);
        assert_eq!(validate_message(&msg, false).unwrap_err(), SYSEX_DENIED);
        assert!(validate_message(&msg, true).is_ok());
        // Other system messages are not sysex.
        assert!(validate_message(&json!([0xF8]), false).is_ok());
    }

    #[test]
    fn delays() {
        assert_eq!(delay_of(&Value::Null).unwrap(), Duration::ZERO);
        assert_eq!(delay_of(&json!(-5)).unwrap(), Duration::ZERO);
        assert_eq!(
            delay_of(&json!(250.5)).unwrap(),
            Duration::from_micros(250_500)
        );
        assert_eq!(delay_of(&json!(1e12)).unwrap(), Duration::from_secs(600));
        assert!(delay_of(&json!("soon")).is_err());
    }

    #[test]
    fn ids_carry_their_kind() {
        assert_eq!(parse_id("in:123").unwrap(), (Kind::In, "123"));
        assert_eq!(parse_id("out:hw:1,0").unwrap(), (Kind::Out, "hw:1,0"));
        assert!(parse_id("123").is_err());
        assert_eq!(port_id(Kind::Out, "7"), "out:7");
    }

    #[test]
    fn departed_ports_show_once_as_disconnected() {
        let k = |id: &str, connected| Known {
            id: id.into(),
            name: id.into(),
            kind: Kind::In,
            connected,
        };
        let first = merge_ports(&[], vec![k("in:1", true), k("in:2", true)]);
        let second = merge_ports(&first, vec![k("in:2", true)]);
        assert_eq!(second, vec![k("in:2", true), k("in:1", false)]);
        let third = merge_ports(&second, vec![k("in:2", true)]);
        assert_eq!(third, vec![k("in:2", true)]);
        // Coming back replaces the disconnected entry.
        let back = merge_ports(&second, vec![k("in:1", true), k("in:2", true)]);
        assert_eq!(back, vec![k("in:1", true), k("in:2", true)]);
    }
}
