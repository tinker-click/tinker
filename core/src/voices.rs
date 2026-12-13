//! Text to speech with Kokoro and Piper voices, run by sherpa-onnx. The models
//! come the way the speech-to-text ones do (`speech::Models`, on the `Voices`
//! shelf): an archive from `speech/voices.toml`, checked and then unpacked into
//! a folder. Apps reach them through the standard `speechSynthesis`
//! (`voices_status`, `voices_say`, see docs/speech-protocol.md). sherpa-onnx 2
//! has no phonemizer of its own. Kokoro says what its dictionaries hold, so
//! English and Chinese, and English digits have to be spelled out first
//! (`spell_numbers`). Piper voices are given their phonemes by espeak-ng
//! (`phonemes`), so they say any word of their language.

use crate::speech::Entry;
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

const CATALOG: &str = include_str!("../speech/voices.toml");

/// Longest text one call may say; the page splits by sentence well below this.
pub const MAX_TEXT: usize = 2000;
/// The loaded model is dropped after this long without a request.
pub const IDLE: Duration = Duration::from_secs(5 * 60);

pub const NO_MODEL: &str = "No voice model is installed. Download one in /speech.";
pub const NO_VOICE: &str = "There is no such voice.";
pub const TOO_LONG: &str = "The text is too long to say at once.";

#[derive(Deserialize)]
struct Catalog {
    model: Vec<Entry>,
}

/// The voice models on offer.
pub fn catalog() -> &'static [Entry] {
    static LIST: OnceLock<Vec<Entry>> = OnceLock::new();
    LIST.get_or_init(|| {
        toml::from_str::<Catalog>(CATALOG)
            .map(|c| c.model)
            .unwrap_or_default()
    })
}

/// What the model calls its pronunciations: the dictionary a voice needs loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Accent {
    American,
    British,
    Chinese,
    /// Not Kokoro's: a Piper voice, which has no dictionary and takes espeak-ng's phonemes.
    Piper,
}

/// A voice of the model, as `speechSynthesis` shows it.
#[derive(Clone, Debug, Serialize)]
pub struct Voice {
    pub id: Cow<'static, str>,
    pub name: Cow<'static, str>,
    pub lang: Cow<'static, str>,
    /// What runs it: "kokoro" or "piper".
    pub engine: &'static str,
    /// The one used for its language when an app does not choose.
    pub default: bool,
    #[serde(skip)]
    sid: i32,
    #[serde(skip)]
    accent: Accent,
}

const fn voice(
    id: &'static str,
    name: &'static str,
    lang: &'static str,
    sid: i32,
    default: bool,
) -> Voice {
    let accent = match lang.as_bytes()[lang.len() - 1] {
        b'S' => Accent::American,
        b'B' => Accent::British,
        _ => Accent::Chinese,
    };
    Voice {
        id: Cow::Borrowed(id),
        name: Cow::Borrowed(name),
        lang: Cow::Borrowed(lang),
        engine: "kokoro",
        default,
        sid,
        accent,
    }
}

const fn piper(id: &'static str, name: &'static str, lang: &'static str) -> Voice {
    Voice {
        id: Cow::Borrowed(id),
        name: Cow::Borrowed(name),
        lang: Cow::Borrowed(lang),
        engine: "piper",
        default: true,
        sid: 0,
        accent: Accent::Piper,
    }
}

/// The voices of Kokoro v1.0 that can be said, with their speaker ids in the model.
/// The rest of its 54 are in languages it has no dictionary for here.
pub const VOICES: &[Voice] = &[
    voice("af_heart", "Kokoro Heart", "en-US", 3, true),
    voice("af_alloy", "Kokoro Alloy", "en-US", 0, false),
    voice("af_aoede", "Kokoro Aoede", "en-US", 1, false),
    voice("af_bella", "Kokoro Bella", "en-US", 2, false),
    voice("af_jessica", "Kokoro Jessica", "en-US", 4, false),
    voice("af_kore", "Kokoro Kore", "en-US", 5, false),
    voice("af_nicole", "Kokoro Nicole", "en-US", 6, false),
    voice("af_nova", "Kokoro Nova", "en-US", 7, false),
    voice("af_river", "Kokoro River", "en-US", 8, false),
    voice("af_sarah", "Kokoro Sarah", "en-US", 9, false),
    voice("af_sky", "Kokoro Sky", "en-US", 10, false),
    voice("am_adam", "Kokoro Adam", "en-US", 11, false),
    voice("am_echo", "Kokoro Echo", "en-US", 12, false),
    voice("am_eric", "Kokoro Eric", "en-US", 13, false),
    voice("am_fenrir", "Kokoro Fenrir", "en-US", 14, false),
    voice("am_liam", "Kokoro Liam", "en-US", 15, false),
    voice("am_michael", "Kokoro Michael", "en-US", 16, false),
    voice("am_onyx", "Kokoro Onyx", "en-US", 17, false),
    voice("am_puck", "Kokoro Puck", "en-US", 18, false),
    voice("bf_emma", "Kokoro Emma", "en-GB", 21, true),
    voice("bf_alice", "Kokoro Alice", "en-GB", 20, false),
    voice("bf_isabella", "Kokoro Isabella", "en-GB", 22, false),
    voice("bf_lily", "Kokoro Lily", "en-GB", 23, false),
    voice("bm_daniel", "Kokoro Daniel", "en-GB", 24, false),
    voice("bm_fable", "Kokoro Fable", "en-GB", 25, false),
    voice("bm_george", "Kokoro George", "en-GB", 26, false),
    voice("bm_lewis", "Kokoro Lewis", "en-GB", 27, false),
    voice("zf_xiaoxiao", "Kokoro Xiaoxiao", "zh-CN", 47, true),
    voice("zf_xiaobei", "Kokoro Xiaobei", "zh-CN", 45, false),
    voice("zf_xiaoni", "Kokoro Xiaoni", "zh-CN", 46, false),
    voice("zf_xiaoyi", "Kokoro Xiaoyi", "zh-CN", 48, false),
    voice("zm_yunjian", "Kokoro Yunjian", "zh-CN", 49, false),
    voice("zm_yunxi", "Kokoro Yunxi", "zh-CN", 50, false),
    voice("zm_yunxia", "Kokoro Yunxia", "zh-CN", 51, false),
    voice("zm_yunyang", "Kokoro Yunyang", "zh-CN", 52, false),
];

/// The Piper voices. Each is a model of its own, under the same id, in `speech/voices.toml`.
pub const PIPER: &[Voice] = &[
    piper("piper-en-us-ljspeech", "Piper LJSpeech", "en-US"),
    piper("piper-en-gb-cori", "Piper Cori", "en-GB"),
    piper("piper-de-thorsten", "Piper Thorsten", "de-DE"),
    piper("piper-es-davefx", "Piper Davefx", "es-ES"),
    piper("piper-fr-siwis", "Piper Siwis", "fr-FR"),
    piper("piper-nl-nathalie", "Piper Nathalie", "nl-BE"),
    piper("piper-pt-br-faber", "Piper Faber", "pt-BR"),
    piper("piper-pt-pt-tugao", "Piper Tugão", "pt-PT"),
];

/// The voices a model of the catalog has.
pub fn voices_of(model: &str) -> &'static [Voice] {
    PIPER
        .iter()
        .find(|v| v.id == model)
        .map_or(VOICES, std::slice::from_ref)
}

/// The voices of `model`, unpacked at `dir`: the catalog's, or the one of a
/// Piper voice the person added.
pub fn voices_at(dir: &Path, model: &str) -> Vec<Voice> {
    if catalog().iter().any(|e| e.id == model) {
        return voices_of(model).to_vec();
    }
    piper_at(dir)
        .map(|v| Voice {
            id: Cow::Owned(model.to_string()),
            ..v
        })
        .into_iter()
        .collect()
}

/// A Piper voice's file name as sherpa-onnx's archives have it
/// ("vits-piper-pt_BR-faber-medium", or "pt_BR-faber-medium"): its name and language.
fn piper_parts(stem: &str) -> Option<(String, String)> {
    let stem = stem.strip_prefix("vits-piper-").unwrap_or(stem);
    let mut parts = stem.split('-');
    let (lang, voice) = (parts.next()?, parts.next()?);
    let (base, region) = lang.split_once('_')?;
    let plain = |t: &str, n: std::ops::RangeInclusive<usize>| {
        n.contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphabetic())
    };
    if !plain(base, 2..=3) || !plain(region, 2..=2) || voice.is_empty() {
        return None;
    }
    let mut name = String::from("Piper ");
    for (i, word) in voice.split('_').filter(|w| !w.is_empty()).enumerate() {
        if i > 0 {
            name.push(' ');
        }
        let mut chars = word.chars();
        name.extend(chars.next().map(|c| c.to_ascii_uppercase()));
        name.push_str(chars.as_str());
    }
    Some((
        name,
        format!(
            "{}-{}",
            base.to_ascii_lowercase(),
            region.to_ascii_uppercase()
        ),
    ))
}

/// The name of the Piper voice an archive is named after ("Piper Faber").
pub fn piper_name(stem: &str) -> Option<String> {
    piper_parts(stem).map(|(name, _)| name)
}

/// The Piper voice unpacked at `dir`, if it is one sherpa-onnx can load: its
/// model (with the metadata sherpa-onnx requires, which it would otherwise end
/// the process over), its tokens, and espeak-ng's data next to the folder.
pub fn piper_at(dir: &Path) -> Option<Voice> {
    if dir.join("voices.bin").exists() || !dir.join("tokens.txt").is_file() {
        return None;
    }
    if !dir.parent()?.join(PHONEME_DATA).join("phontab").is_file() {
        return None;
    }
    let model = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "onnx"))?;
    if !has_metadata(&model, &[b"sample_rate", b"language"]) {
        return None;
    }
    let stem = model.file_stem()?.to_string_lossy().into_owned();
    let (name, lang) = piper_parts(&stem)
        .or_else(|| piper_parts(&dir.file_name()?.to_string_lossy()))
        .unwrap_or_else(|| (stem.clone(), String::new()));
    Some(Voice {
        id: Cow::Owned(stem),
        name: Cow::Owned(name),
        lang: Cow::Owned(lang),
        engine: "piper",
        default: true,
        sid: 0,
        accent: Accent::Piper,
    })
}

/// Whether the file holds each of `keys` (as the names of an ONNX model's metadata do).
fn has_metadata(path: &Path, keys: &[&[u8]]) -> bool {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let longest = keys.iter().map(|k| k.len()).max().unwrap_or(0);
    let mut found = vec![false; keys.len()];
    let mut buf = vec![0u8; 1 << 20];
    let mut kept = 0;
    loop {
        let n = match file.read(&mut buf[kept..]) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return false,
        };
        let window = &buf[..kept + n];
        for (key, seen) in keys.iter().zip(found.iter_mut()) {
            *seen = *seen || window.windows(key.len()).any(|w| w == *key);
        }
        if found.iter().all(|&f| f) {
            return true;
        }
        // Keep the tail, so a key across two reads is seen.
        kept = longest.saturating_sub(1).min(window.len());
        let from = window.len() - kept;
        buf.copy_within(from..from + kept, 0);
    }
    false
}

/// What `voices_say` answers: 16-bit mono samples at `rate`.
#[derive(Debug)]
pub struct Spoken {
    pub pcm: Vec<i16>,
    pub rate: u32,
}

// ---- the archive

/// espeak-ng's data, in the folder of the voice models: the phonemizer starts once, on one
/// folder, and that must outlive any voice. Each Piper archive holds a copy.
const PHONEME_DATA: &str = "espeak-ng-data";

/// Unpack a checked archive of `model` into `to`, without the folder it wraps
/// everything in. espeak-ng's data is left out, as sherpa-onnx does not use it,
/// but for Piper's first voice, which leaves it next to its own folder.
pub fn unpack(archive: &Path, to: &Path, model: &str) -> Result<(), String> {
    // A model the person added can only be a Piper voice.
    let piper = PIPER.iter().any(|v| v.id == model) || !catalog().iter().any(|e| e.id == model);
    let fail = |e: std::io::Error| format!("Could not save: {e}");
    let file = std::fs::File::open(archive).map_err(fail)?;
    let mut tar = tar::Archive::new(bzip2::read::BzDecoder::new(std::io::BufReader::new(file)));
    std::fs::create_dir_all(to).map_err(fail)?;
    for entry in tar.entries().map_err(fail)? {
        let mut entry = entry.map_err(fail)?;
        let path = entry.path().map_err(fail)?.into_owned();
        let inner: PathBuf = path.components().skip(1).collect();
        let first = inner.components().next().map(|c| c.as_os_str().to_owned());
        if first.is_none()
            || (!piper && first.as_deref() == Some(std::ffi::OsStr::new(PHONEME_DATA)))
        {
            continue;
        }
        // Plain files and folders inside `to`, nothing else.
        if !inner
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            continue;
        }
        let target = to.join(&inner);
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            std::fs::create_dir_all(&target).map_err(fail)?;
        } else if kind.is_file() {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(fail)?;
            }
            entry.unpack(&target).map_err(fail)?;
        }
    }
    let data = to.join(PHONEME_DATA);
    if piper && data.is_dir() {
        let shared = to
            .parent()
            .map(|p| p.join(PHONEME_DATA))
            .unwrap_or_default();
        if shared.join("phontab").is_file() {
            std::fs::remove_dir_all(&data).map_err(fail)?;
        } else {
            let _ = std::fs::remove_dir_all(&shared);
            std::fs::rename(&data, &shared).map_err(fail)?;
        }
    }
    Ok(())
}

/// espeak-ng's data on its own, from the release the voices come from: for a Piper voice the
/// person added that does not bring it (a plain `.onnx`). It unpacks to the folder Piper voices share.
pub fn phoneme_data() -> Entry {
    Entry {
        id: PHONEME_DATA.into(),
        name: "espeak-ng data".into(),
        size: 7_252_012,
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/espeak-ng-data.tar.bz2".into(),
        sha256: "4135ccf82e1f40613491c0874d4945ae9e9c7840933d8e25a6f9e003d9ebf533".into(),
        license: "GPL-3.0".into(),
        ..Default::default()
    }
}

/// Whether the folder of the voice models `dir` has espeak-ng's data, which Piper voices need.
pub fn has_phoneme_data(dir: &Path) -> bool {
    dir.join(PHONEME_DATA).join("phontab").is_file()
}

/// The `.onnx.json` that goes with a plain Piper voice at `url` (`….onnx`), as Piper's own
/// releases have them side by side; `None` for any other link.
pub fn piper_config_url(url: &str) -> Option<String> {
    let cut = url.find(['?', '#']).unwrap_or(url.len());
    let (path, rest) = url.split_at(cut);
    path.to_ascii_lowercase()
        .ends_with(".onnx")
        .then(|| format!("{path}.json{rest}"))
}

/// The first bytes of an ONNX model (a protobuf whose first field is `ir_version`).
pub fn is_onnx(head: &[u8]) -> bool {
    head.first() == Some(&0x08)
}

/// Make a plain Piper voice (its model `onnx` and the `config` that came with it) into what
/// sherpa-onnx loads, in the folder `to`: the model with the metadata sherpa-onnx reads added
/// (an ONNX model is a protobuf, so fields appended to it are read as part of it), its tokens,
/// and the config. sherpa-onnx's own archives are made the same way.
pub fn convert_piper(onnx: &Path, config: &Path, to: &Path) -> Result<(), String> {
    use serde_json::Value;
    use std::io::Write;
    const NOT_PIPER: &str = "The voice's .onnx.json file is not one of a Piper voice.";
    let fail = |e: std::io::Error| format!("Could not save: {e}");
    let text = std::fs::read_to_string(config).map_err(|_| NOT_PIPER.to_string())?;
    let json: Value = serde_json::from_str(&text).map_err(|_| NOT_PIPER.to_string())?;
    let str_at = |path: &[&str]| {
        path.iter()
            .try_fold(&json, |v, k| v.get(k))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let map = json
        .get("phoneme_id_map")
        .and_then(Value::as_object)
        .ok_or(NOT_PIPER)?;
    let rate = json
        .pointer("/audio/sample_rate")
        .and_then(Value::as_u64)
        .ok_or(NOT_PIPER)?;
    let espeak = str_at(&["espeak", "voice"]).ok_or(NOT_PIPER)?;
    let speakers = json
        .get("num_speakers")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .max(1);
    let language = str_at(&["language", "name_english"]).unwrap_or_else(|| espeak.clone());
    // The voice's own name, as Piper names its files ("de_DE-thorsten-medium"): the voice is named after it.
    let stem = match (
        str_at(&["language", "code"]),
        str_at(&["dataset"]),
        str_at(&["audio", "quality"]),
    ) {
        (Some(code), Some(set), Some(quality)) => format!("{code}-{set}-{quality}"),
        (Some(code), Some(set), None) => format!("{code}-{set}"),
        _ => "voice".into(),
    };
    let stem: String = stem
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .collect();

    let mut tokens: Vec<(i64, &str)> = map
        .iter()
        .filter_map(|(sym, ids)| Some((ids.get(0)?.as_i64()?, sym.as_str())))
        .filter(|(_, sym)| !sym.contains(['\n', '\r']))
        .collect();
    if tokens.is_empty() {
        return Err(NOT_PIPER.into());
    }
    tokens.sort();
    let tokens: String = tokens
        .iter()
        .map(|(id, sym)| format!("{sym} {id}\n"))
        .collect();

    std::fs::create_dir_all(to).map_err(fail)?;
    let model = to.join(format!("{stem}.onnx"));
    std::fs::copy(onnx, &model).map_err(fail)?;
    let mut out = std::fs::OpenOptions::new()
        .append(true)
        .open(&model)
        .map_err(fail)?;
    let speakers = speakers.to_string();
    let rate = rate.to_string();
    for (key, value) in [
        ("model_type", "vits"),
        ("comment", "piper"),
        ("language", language.as_str()),
        ("voice", espeak.as_str()),
        ("has_espeak", "1"),
        ("n_speakers", speakers.as_str()),
        ("sample_rate", rate.as_str()),
    ] {
        out.write_all(&metadata_prop(key, value)).map_err(fail)?;
    }
    out.flush().map_err(fail)?;
    std::fs::write(to.join("tokens.txt"), tokens).map_err(fail)?;
    std::fs::write(to.join(format!("{stem}.onnx.json")), text).map_err(fail)
}

/// One `metadata_props` entry of an ONNX model (field 14 of `ModelProto`, a key and a value).
fn metadata_prop(key: &str, value: &str) -> Vec<u8> {
    fn varint(mut n: usize, out: &mut Vec<u8>) {
        while n >= 0x80 {
            out.push((n as u8) | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
    }
    let mut entry = vec![0x0a];
    varint(key.len(), &mut entry);
    entry.extend(key.as_bytes());
    entry.push(0x12);
    varint(value.len(), &mut entry);
    entry.extend(value.as_bytes());
    let mut out = vec![0x72];
    varint(entry.len(), &mut out);
    out.extend(entry);
    out
}

/// With no Piper voice left in the folder `dir`, delete the data only they use.
pub fn tidy(dir: &Path) {
    let kokoro =
        |id: &str| catalog().iter().any(|e| e.id == id) && !PIPER.iter().any(|v| v.id == id);
    let piper_left = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            e.path().is_dir()
                && name != PHONEME_DATA
                && !name.ends_with(".unpacking")
                && !kokoro(&name)
        });
    if !piper_left {
        let _ = std::fs::remove_dir_all(dir.join(PHONEME_DATA));
    }
}

// ---- spelling out numbers

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];
const SCALES: [(u64, &str); 4] = [
    (1_000_000_000_000, "trillion"),
    (1_000_000_000, "billion"),
    (1_000_000, "million"),
    (1_000, "thousand"),
];

fn cardinal(n: u64) -> String {
    match n {
        0..=19 => ONES[n as usize].to_string(),
        20..=99 => {
            let tens = TENS[(n / 10) as usize];
            if n % 10 == 0 {
                tens.to_string()
            } else {
                format!("{tens} {}", ONES[(n % 10) as usize])
            }
        }
        100..=999 => {
            let head = format!("{} hundred", ONES[(n / 100) as usize]);
            if n % 100 == 0 {
                head
            } else {
                format!("{head} and {}", cardinal(n % 100))
            }
        }
        _ => {
            let (scale, name) = SCALES
                .iter()
                .copied()
                .find(|(s, _)| n >= *s)
                .unwrap_or((1_000, "thousand"));
            let head = format!("{} {name}", cardinal(n / scale));
            match n % scale {
                0 => head,
                rest if rest < 100 => format!("{head} and {}", cardinal(rest)),
                rest => format!("{head} {}", cardinal(rest)),
            }
        }
    }
}

fn ordinal(n: u64) -> String {
    let word = cardinal(n);
    let (head, last) = match word.rsplit_once(' ') {
        Some((h, l)) => (format!("{h} "), l.to_string()),
        None => (String::new(), word),
    };
    let last = match last.as_str() {
        "one" => "first".to_string(),
        "two" => "second".to_string(),
        "three" => "third".to_string(),
        "five" => "fifth".to_string(),
        "eight" => "eighth".to_string(),
        "nine" => "ninth".to_string(),
        "twelve" => "twelfth".to_string(),
        l if l.ends_with('y') => format!("{}ieth", &l[..l.len() - 1]),
        l => format!("{l}th"),
    };
    format!("{head}{last}")
}

/// 1999 as "nineteen ninety nine", 2005 as "two thousand and five".
fn year(n: u64) -> Option<String> {
    if !(1100..=2099).contains(&n) {
        return None;
    }
    let (head, tail) = (n / 100, n % 100);
    if head % 10 == 0 {
        return None; // 2000 to 2099 read as numbers
    }
    Some(match tail {
        0 => format!("{} hundred", cardinal(head)),
        1..=9 => format!("{} oh {}", cardinal(head), cardinal(tail)),
        _ => format!("{} {}", cardinal(head), cardinal(tail)),
    })
}

fn digits(text: &str) -> String {
    text.bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| {
            if b == b'0' {
                "oh"
            } else {
                ONES[(b - b'0') as usize]
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A whole number as said: too long or with a leading zero, digit by digit.
fn whole(text: &str, as_year: bool) -> String {
    let n = text
        .parse::<u64>()
        .ok()
        .filter(|n| *n < 1_000_000_000_000_000);
    match n {
        Some(0) if text.len() == 1 => "zero".into(),
        Some(_) if text.starts_with('0') => digits(text),
        Some(n) => as_year
            .then(|| year(n))
            .flatten()
            .unwrap_or_else(|| cardinal(n)),
        None => digits(text),
    }
}

/// English text with its digits, and the signs around them, in words: the
/// dictionary has none of them, and the engine skips what it cannot find.
pub fn spell_numbers(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 16);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let money = match c {
            '$' => Some(("dollar", "cent")),
            '£' => Some(("pound", "penny")),
            '€' => Some(("euro", "cent")),
            _ => None,
        };
        let starts = if money.is_some() { i + 1 } else { i };
        if !chars.get(starts).is_some_and(char::is_ascii_digit)
            || (i > 0 && chars[i - 1].is_alphanumeric())
        {
            out.push(c);
            i += 1;
            continue;
        }
        // the number, with its thousands marks
        let mut j = starts;
        let mut number = String::new();
        while j < chars.len() {
            if chars[j].is_ascii_digit() {
                number.push(chars[j]);
                j += 1;
            } else if chars[j] == ','
                && chars
                    .get(j + 1..j + 4)
                    .is_some_and(|d| d.iter().all(char::is_ascii_digit))
                && !chars.get(j + 4).is_some_and(char::is_ascii_digit)
            {
                j += 1;
            } else {
                break;
            }
        }
        let grouped = j - starts != number.len();
        // a clock: 3:45
        if money.is_none() && chars.get(j) == Some(&':') {
            let minutes: String = chars[j + 1..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if minutes.len() == 2 {
                let m = minutes.parse::<u64>().unwrap_or(0);
                out.push_str(&whole(&number, false));
                match m {
                    0 => out.push_str(" o'clock"),
                    1..=9 => out.push_str(&format!(" oh {}", cardinal(m))),
                    _ => out.push_str(&format!(" {}", cardinal(m))),
                }
                i = j + 3;
                continue;
            }
        }
        // the part after the point
        let decimals: String =
            if chars.get(j) == Some(&'.') && chars.get(j + 1).is_some_and(char::is_ascii_digit) {
                chars[j + 1..]
                    .iter()
                    .take_while(|c| c.is_ascii_digit())
                    .collect()
            } else {
                String::new()
            };
        if !decimals.is_empty() {
            j += 1 + decimals.len();
        }
        if let Some((unit, small)) = money {
            let n = number.parse::<u64>().unwrap_or(0);
            let plural = |u: &str, n: u64| match (u, n) {
                (_, 1) => u.to_string(),
                ("penny", _) => "pence".to_string(),
                _ => format!("{u}s"),
            };
            out.push_str(&format!("{} {}", whole(&number, false), plural(unit, n)));
            if decimals.len() == 2 {
                let cents = decimals.parse::<u64>().unwrap_or(0);
                if cents > 0 {
                    out.push_str(&format!(
                        " and {} {}",
                        cardinal(cents),
                        plural(small, cents)
                    ));
                }
            } else if !decimals.is_empty() {
                out.push_str(&format!(" point {}", digits(&decimals)));
            }
        } else if !decimals.is_empty() {
            out.push_str(&format!(
                "{} point {}",
                whole(&number, false),
                spell_digits_zero(&decimals)
            ));
        } else {
            // an ordinal: 2nd, 21st
            let suffix: String = chars[j..].iter().take(2).collect::<String>().to_lowercase();
            let after = chars.get(j + 2).is_some_and(|c| c.is_alphanumeric());
            if matches!(suffix.as_str(), "st" | "nd" | "rd" | "th") && !after {
                out.push_str(&ordinal(number.parse().unwrap_or(0)));
                j += 2;
            } else {
                // four digits alone are most often a year
                out.push_str(&whole(&number, number.len() == 4 && !grouped));
            }
        }
        if chars.get(j) == Some(&'%') {
            out.push_str(" percent");
            j += 1;
        }
        i = j;
    }
    out
}

fn spell_digits_zero(text: &str) -> String {
    text.bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| ONES[(b - b'0') as usize])
        .collect::<Vec<_>>()
        .join(" ")
}

// ---- the engine

/// A path the native libraries can open. On Windows they take a path as the system's narrow
/// encoding, not UTF-8, so a folder with a non-ASCII name is not found: there it is the short
/// (8.3) form, in plain ASCII. Where a volume has short names turned off, it stays as it is.
#[cfg(windows)]
fn native(path: &Path) -> PathBuf {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    #[link(name = "kernel32")]
    extern "system" {
        fn GetShortPathNameW(long: *const u16, short: *mut u16, size: u32) -> u32;
    }
    if path.as_os_str().to_str().is_some_and(str::is_ascii) {
        return path.to_path_buf();
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut short = vec![0u16; 1024];
    let n = unsafe { GetShortPathNameW(wide.as_ptr(), short.as_mut_ptr(), short.len() as u32) }
        as usize;
    if n == 0 || n >= short.len() {
        return path.to_path_buf();
    }
    std::ffi::OsString::from_wide(&short[..n]).into()
}

#[cfg(not(windows))]
fn native(path: &Path) -> PathBuf {
    path.to_path_buf()
}

/// The files of an unpacked model that a voice with this accent needs.
fn config(dir: &Path, accent: Accent) -> Result<sherpa_onnx::OfflineTtsConfig, String> {
    let dir = native(dir);
    let dir = dir.as_path();
    use sherpa_onnx::{
        OfflineTtsConfig, OfflineTtsKokoroModelConfig, OfflineTtsModelConfig,
        OfflineTtsVitsModelConfig,
    };
    let at = |name: &str| dir.join(name).to_string_lossy().into_owned();
    if accent == Accent::Piper {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
        let model = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|x| x == "onnx"))
            .ok_or_else(|| NO_MODEL.to_string())?;
        return Ok(OfflineTtsConfig {
            model: OfflineTtsModelConfig {
                vits: OfflineTtsVitsModelConfig {
                    model: Some(model.to_string_lossy().into_owned()),
                    tokens: Some(at("tokens.txt")),
                    ..Default::default()
                },
                num_threads: threads as i32,
                ..Default::default()
            },
            ..Default::default()
        });
    }
    let model = ["model.int8.onnx", "model.onnx"]
        .into_iter()
        .find(|m| dir.join(m).is_file())
        .ok_or_else(|| NO_MODEL.to_string())?;
    let english = at(if accent == Accent::British {
        "lexicon-gb-en.txt"
    } else {
        "lexicon-us-en.txt"
    });
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    Ok(OfflineTtsConfig {
        model: OfflineTtsModelConfig {
            kokoro: OfflineTtsKokoroModelConfig {
                model: Some(at(model)),
                voices: Some(at("voices.bin")),
                tokens: Some(at("tokens.txt")),
                dict_dir: Some(at("dict")),
                lexicon: Some(format!("{english},{}", at("lexicon-zh.txt"))),
                length_scale: 1.0,
                ..Default::default()
            },
            num_threads: threads as i32,
            ..Default::default()
        },
        // These say digits in Chinese, whatever surrounds them: only for Chinese voices.
        rule_fsts: (accent == Accent::Chinese).then(|| {
            format!(
                "{},{},{}",
                at("date-zh.fst"),
                at("phone-zh.fst"),
                at("number-zh.fst")
            )
        }),
        ..Default::default()
    })
}

/// `text` as espeak-ng's phonemes, a list of code points for each sentence. Calls run one at a
/// time. `espeak` is its data folder, which must stay: it is read from for as long as the process
/// lives, and only the first folder counts.
fn phonemes(espeak: &Path, text: &str, lang: &str) -> Result<Vec<Vec<i32>>, String> {
    use piper_phonemize_sys as sys;
    use std::ffi::CString;
    const FAILED: &str = "Could not load the voice model.";
    // Starting cannot be retried: only once there is something to start on.
    if !espeak.join("phontab").is_file() {
        return Err(FAILED.into());
    }
    static STARTED: OnceLock<bool> = OnceLock::new();
    let started = *STARTED.get_or_init(|| {
        let Ok(path) = CString::new(native(espeak).to_string_lossy().as_bytes()) else {
            return false;
        };
        unsafe { sys::PiperPhonemizeInitialize(path.as_ptr()) > 0 }
    });
    if !started {
        return Err(FAILED.into());
    }
    let text = CString::new(text.replace('\0', " ")).map_err(|e| e.to_string())?;
    let lang = CString::new(lang).map_err(|e| e.to_string())?;
    unsafe {
        let result = sys::PiperPhonemizeText(text.as_ptr(), lang.as_ptr());
        if result.is_null() {
            return Err("Could not say that.".into());
        }
        let sentences = (0..sys::PiperPhonemizeResultGetNumSentences(result))
            .filter_map(|i| {
                let n = sys::PiperPhonemizeResultGetNumPhonemes(result, i);
                let at = sys::PiperPhonemizeResultGetPhonemes(result, i);
                (n > 0 && !at.is_null())
                    .then(|| std::slice::from_raw_parts(at, n as usize).to_vec())
            })
            .collect();
        sys::PiperPhonemizeDestroyResult(result as *mut _);
        Ok(sentences)
    }
}

struct Slot {
    loaded: Option<(PathBuf, Accent, sherpa_onnx::OfflineTts)>,
    last_used: Instant,
}

fn slot() -> &'static Mutex<Slot> {
    static SLOT: OnceLock<Mutex<Slot>> = OnceLock::new();
    SLOT.get_or_init(|| {
        // A thread that drops the model once it has been idle for a while.
        let _ = std::thread::Builder::new()
            .name("voices-idle".into())
            .spawn(|| loop {
                std::thread::sleep(Duration::from_secs(20));
                if let Ok(mut s) = slot().try_lock() {
                    if s.loaded.is_some() && s.last_used.elapsed() >= IDLE {
                        s.loaded = None;
                    }
                }
            });
        Mutex::new(Slot {
            loaded: None,
            last_used: Instant::now(),
        })
    })
}

/// Say `text` with `model`, unpacked at `dir`. One model stays loaded (dropped
/// after 5 idle minutes) and calls run one at a time. It blocks: call it off the
/// UI thread.
pub fn say(
    dir: &Path,
    model: &str,
    voice_id: &str,
    text: &str,
    speed: f32,
) -> Result<Spoken, String> {
    let voice = voices_at(dir, model)
        .into_iter()
        .find(|v| v.id == voice_id)
        .ok_or_else(|| NO_VOICE.to_string())?;
    if text.chars().count() > MAX_TEXT {
        return Err(TOO_LONG.into());
    }
    // espeak-ng reads numbers itself, in the voice's language.
    let spelled = if matches!(voice.accent, Accent::Chinese | Accent::Piper) {
        text.to_string()
    } else {
        spell_numbers(text)
    };
    if !spelled.chars().any(char::is_alphanumeric) {
        return Ok(Spoken {
            pcm: vec![],
            rate: 24_000,
        });
    }
    let mut slot = slot().lock().unwrap_or_else(|e| e.into_inner());
    if !slot
        .loaded
        .as_ref()
        .is_some_and(|(d, a, _)| d == dir && *a == voice.accent)
    {
        slot.loaded = None; // free the old one before loading the next
        let tts = sherpa_onnx::OfflineTts::create(&config(dir, voice.accent)?)
            .ok_or("Could not load the voice model.")?;
        slot.loaded = Some((dir.to_path_buf(), voice.accent, tts));
    }
    let (_, _, tts) = slot.loaded.as_ref().expect("loaded above");
    let phoneme_codepoints = if voice.accent == Accent::Piper {
        let lang = Some(tts.lang())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| voice.lang.to_ascii_lowercase());
        let espeak = dir.parent().unwrap_or(dir).join(PHONEME_DATA);
        Some(phonemes(&espeak, &spelled, &lang)?)
    } else {
        None
    };
    let generation = sherpa_onnx::GenerationConfig {
        sid: voice.sid,
        speed: speed.clamp(0.5, 2.0),
        silence_scale: 0.2,
        phoneme_codepoints,
        ..Default::default()
    };
    // With phonemes, the text is not read.
    let input = if generation.phoneme_codepoints.is_some() {
        ""
    } else {
        spelled.as_str()
    };
    let audio = tts
        .generate_with_config(input, &generation, None::<fn(&[f32], f32) -> bool>)
        .ok_or("Could not say that.")?;
    let rate = audio.sample_rate() as u32;
    let pcm = audio
        .samples()
        .iter()
        .map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i16)
        .collect();
    slot.last_used = Instant::now();
    Ok(Spoken { pcm, rate })
}

/// Drop the loaded model (call it before deleting the model's folder).
pub fn unload() {
    slot().lock().unwrap_or_else(|e| e.into_inner()).loaded = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_reads_and_every_entry_is_pinned() {
        let list = catalog();
        assert_eq!(list.len(), 2 + PIPER.len());
        for e in list {
            assert!(
                crate::speech::valid_id(&e.id) && e.size > 1_000_000,
                "{}",
                e.id
            );
            assert_eq!(e.sha256.len(), 64, "{}", e.id);
            assert!(e.url.ends_with(".tar.bz2") && e.url.starts_with("https://github.com/k2-fsa/"));
        }
    }

    #[test]
    fn every_piper_voice_is_a_model_in_its_own_language() {
        for v in PIPER {
            let e = catalog()
                .iter()
                .find(|e| e.id == v.id)
                .unwrap_or_else(|| panic!("{}", v.id));
            assert_eq!(e.languages, v.lang);
            assert_eq!(e.name, v.name);
            assert!(!e.license.is_empty(), "{}", e.id);
            assert!(voices_of(&v.id).len() == 1 && voices_of(&v.id)[0].default);
        }
        assert_eq!(
            catalog()
                .iter()
                .filter(|e| e.id.starts_with("piper-"))
                .count(),
            PIPER.len()
        );
        assert_eq!(voices_of("kokoro-int8").len(), VOICES.len());
    }

    /// An archive that holds a model and espeak-ng's data, as sherpa-onnx's do.
    fn archive(at: &Path, marker: &str) {
        let file = std::fs::File::create(at).unwrap();
        let mut tar = tar::Builder::new(bzip2::write::BzEncoder::new(
            file,
            bzip2::Compression::fast(),
        ));
        for (name, text) in [("v/m.onnx", "model"), ("v/espeak-ng-data/phontab", marker)] {
            let mut head = tar::Header::new_gnu();
            head.set_size(text.len() as u64);
            head.set_mode(0o644);
            head.set_cksum();
            tar.append_data(&mut head, name, text.as_bytes()).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
    }

    #[test]
    fn espeak_data_is_shared_by_piper_voices_and_left_out_of_kokoro() {
        let dir =
            std::env::temp_dir().join(format!("tinker-voices-{}", crate::soundfonts::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.tar.bz2"), dir.join("b.tar.bz2"));
        archive(&a, "first");
        archive(&b, "second");
        let phontab = dir.join("espeak-ng-data/phontab");

        unpack(&a, &dir.join("kokoro"), "kokoro").unwrap();
        assert!(dir.join("kokoro/m.onnx").is_file() && !dir.join("kokoro/espeak-ng-data").exists());
        assert!(!phontab.exists());

        unpack(&a, &dir.join(&*PIPER[0].id), &PIPER[0].id).unwrap();
        unpack(&b, &dir.join(&*PIPER[1].id), &PIPER[1].id).unwrap();
        assert_eq!(std::fs::read_to_string(&phontab).unwrap(), "first");
        for v in &PIPER[..2] {
            assert!(
                dir.join(&*v.id).join("m.onnx").is_file()
                    && !dir.join(&*v.id).join("espeak-ng-data").exists()
            );
        }

        // It stays while a voice needs it, and goes with the last.
        std::fs::remove_dir_all(dir.join(&*PIPER[0].id)).unwrap();
        tidy(&dir);
        assert!(phontab.exists());
        std::fs::remove_dir_all(dir.join(&*PIPER[1].id)).unwrap();
        tidy(&dir);
        assert!(!dir.join("espeak-ng-data").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn each_language_has_one_default_voice_and_ids_are_unique() {
        for lang in ["en-US", "en-GB", "zh-CN"] {
            assert_eq!(
                VOICES
                    .iter()
                    .filter(|v| v.lang == lang && v.default)
                    .count(),
                1,
                "{lang}"
            );
        }
        let mut sids: Vec<_> = VOICES.iter().map(|v| v.sid).collect();
        sids.sort();
        sids.dedup();
        assert_eq!(sids.len(), VOICES.len());
        assert_eq!(
            VOICES.iter().find(|v| v.id == "bm_george").unwrap().accent,
            Accent::British
        );
        assert_eq!(
            VOICES.iter().find(|v| v.id == "am_adam").unwrap().accent,
            Accent::American
        );
        assert_eq!(
            VOICES.iter().find(|v| v.id == "zm_yunxi").unwrap().accent,
            Accent::Chinese
        );
    }

    #[test]
    fn numbers_are_spelled_out() {
        for (from, to) in [
            (
                "I have 5 apples and 27 pears.",
                "I have five apples and twenty seven pears.",
            ),
            (
                "It is 3:45, or 3:05, or 3:00.",
                "It is three forty five, or three oh five, or three o'clock.",
            ),
            (
                "May 2nd, the 21st, 3rd, 12th and 40th.",
                "May second, the twenty first, third, twelfth and fortieth.",
            ),
            (
                "$12.50 and £1 and €3.01",
                "twelve dollars and fifty cents and one pound and three euros and one cent",
            ),
            (
                "About 45% or 2.5%.",
                "About forty five percent or two point five percent.",
            ),
            ("1,250 people", "one thousand two hundred and fifty people"),
            (
                "100 and 1005 and 1,000,001",
                "one hundred and one thousand and five and one million and one",
            ),
            (
                "In 1999, 2005 and 1800.",
                "In nineteen ninety nine, two thousand and five and eighteen hundred.",
            ),
            ("Agent 007 and 0", "Agent oh oh seven and zero"),
            (
                "Version 3.14 of mp3 and B2B",
                "Version three point one four of mp3 and B2B",
            ),
            ("No numbers here, $ alone.", "No numbers here, $ alone."),
        ] {
            assert_eq!(spell_numbers(from), to, "{from}");
        }
    }

    /// With a real model: `VOICES_TEST_MODEL=<unpacked folder>
    /// cargo test -p tinker-core --features voices -- --ignored says_with_a_real_model`. On Windows
    /// copy target/debug/*.dll into target/debug/deps first: System32 has an older onnxruntime.dll.
    #[test]
    #[ignore]
    fn says_with_a_real_model() {
        let Ok(dir) = std::env::var("VOICES_TEST_MODEL") else {
            return;
        };
        let dir = PathBuf::from(dir);
        for (voice, text) in [
            ("af_heart", "I have 5 apples and it is 3:45."),
            ("bm_george", "Have you got the schedule?"),
            ("zf_xiaoxiao", "今天是2024年5月3日。"),
        ] {
            let out = say(&dir, "kokoro", voice, text, 1.0).unwrap();
            assert_eq!(out.rate, 24_000);
            assert!(out.pcm.len() > 24_000, "{voice}");
            assert!(out.pcm.iter().any(|s| s.unsigned_abs() > 3000), "{voice}");
        }
        assert_eq!(
            say(&dir, "kokoro", "nobody", "Hi", 1.0).unwrap_err(),
            NO_VOICE
        );
        assert!(say(&dir, "kokoro", "af_heart", "...", 1.0)
            .unwrap()
            .pcm
            .is_empty());
        unload();
    }

    /// With real voices: `VOICES_TEST_PIPER=<a folder of voices, as /speech keeps them>
    /// cargo test -p tinker-core --features voices -- --ignored says_with_real_piper_voices`,
    /// with the same note on Windows as above. It says with each voice in the folder, after
    /// unpacking any `<id>.tar.bz2` there.
    #[test]
    #[ignore]
    fn says_with_real_piper_voices() {
        let Ok(root) = std::env::var("VOICES_TEST_PIPER") else {
            return;
        };
        let root = PathBuf::from(root);
        for v in PIPER {
            let archive = root.join(format!("{}.tar.bz2", v.id));
            if archive.is_file() && !root.join(&*v.id).exists() {
                unpack(&archive, &root.join(&*v.id), &v.id).unwrap();
            }
        }
        let text = "Hello 12. Olá, São Paulo! Grüße, français, señor.";
        let mut said = 0;
        for v in PIPER.iter().filter(|v| root.join(&*v.id).is_dir()) {
            let dir = root.join(&*v.id);
            let out = say(&dir, &v.id, &v.id, text, 1.0).unwrap();
            let secs = out.pcm.len() as f32 / out.rate as f32;
            println!("{}: {} Hz, {secs:.1} s", v.id, out.rate);
            assert!(out.rate > 8_000 && secs > 1.0, "{}", v.id);
            assert!(out.pcm.iter().any(|s| s.unsigned_abs() > 3000), "{}", v.id);
            // Faster is shorter.
            let fast = say(&dir, &v.id, &v.id, text, 2.0).unwrap();
            assert!(fast.pcm.len() < out.pcm.len(), "{}", v.id);
            said += 1;
        }
        assert!(said > 0, "no voices in {}", root.display());
        assert_eq!(
            say(
                &root.join(&*PIPER[0].id),
                &PIPER[0].id,
                "af_heart",
                "Hi",
                1.0
            )
            .unwrap_err(),
            NO_VOICE
        );
        // A later voice still finds what the phonemizer started on, once one is deleted.
        for v in PIPER
            .iter()
            .filter(|v| root.join(&*v.id).is_dir())
            .take(said - 1)
        {
            std::fs::remove_dir_all(root.join(&*v.id)).unwrap();
            tidy(&root);
        }
        unload();
        let last = PIPER.iter().find(|v| root.join(&*v.id).is_dir()).unwrap();
        assert!(!say(&root.join(&*last.id), &last.id, &last.id, text, 1.0)
            .unwrap()
            .pcm
            .is_empty());
        unload();
    }

    #[test]
    fn piper_voices_are_named_after_their_files() {
        assert_eq!(
            piper_parts("vits-piper-pt_BR-faber-medium"),
            Some(("Piper Faber".into(), "pt-BR".into()))
        );
        assert_eq!(
            piper_parts("en_GB-southern_english_female-low"),
            Some(("Piper Southern English Female".into(), "en-GB".into()))
        );
        assert_eq!(piper_name("ggml-base"), None);
        assert_eq!(piper_name("kokoro-multi-lang-v1_0"), None);
    }

    #[test]
    fn a_piper_voice_the_person_added_is_found_and_keeps_espeak_data() {
        let dir =
            std::env::temp_dir().join(format!("tinker-voices-{}", crate::soundfonts::new_id()));
        let voice = dir.join("added-0123");
        std::fs::create_dir_all(dir.join("espeak-ng-data")).unwrap();
        std::fs::write(dir.join("espeak-ng-data/phontab"), "x").unwrap();
        std::fs::create_dir_all(&voice).unwrap();
        std::fs::write(voice.join("tokens.txt"), "_ 0").unwrap();
        // the model's metadata names sample_rate and language, past the first read
        let mut onnx = vec![0u8; (1 << 20) - 4];
        onnx.extend(b"sample_rate....language");
        std::fs::write(voice.join("de_DE-karlsson-low.onnx"), &onnx).unwrap();
        let found = voices_at(&voice, "added-0123");
        assert_eq!(found.len(), 1);
        assert_eq!(
            (&*found[0].id, &*found[0].name, &*found[0].lang),
            ("added-0123", "Piper Karlsson", "de-DE")
        );
        tidy(&dir);
        assert!(
            dir.join("espeak-ng-data/phontab").exists(),
            "an added voice still needs it"
        );

        // a model without the metadata sherpa-onnx requires is not one
        std::fs::write(voice.join("de_DE-karlsson-low.onnx"), "model").unwrap();
        assert!(voices_at(&voice, "added-0123").is_empty() && piper_at(&voice).is_none());
        std::fs::remove_dir_all(&voice).unwrap();
        tidy(&dir);
        assert!(!dir.join("espeak-ng-data").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_plain_piper_voice_is_made_into_what_sherpa_onnx_loads() {
        assert_eq!(
            piper_config_url("https://h.co/v/de_DE-x-low.onnx?download=true").as_deref(),
            Some("https://h.co/v/de_DE-x-low.onnx.json?download=true")
        );
        assert_eq!(piper_config_url("https://h.co/v/x.tar.bz2"), None);
        assert_eq!(
            metadata_prop("voice", "de"),
            b"r
voicede"
        );

        let dir =
            std::env::temp_dir().join(format!("tinker-piper-{}", crate::soundfonts::new_id()));
        std::fs::create_dir_all(dir.join(PHONEME_DATA)).unwrap();
        std::fs::write(dir.join(PHONEME_DATA).join("phontab"), "x").unwrap();
        let (onnx, config) = (dir.join("in.onnx"), dir.join("in.onnx.json"));
        std::fs::write(&onnx, b"the model").unwrap();
        std::fs::write(&config, r#"{"audio":{"sample_rate":22050,"quality":"medium"},"espeak":{"voice":"pt-br"},
            "language":{"code":"pt_BR","name_english":"Portuguese"},"dataset":"faber","num_speakers":1,
            "phoneme_id_map":{"_":[0],"^":[1]," ":[3]}}"#).unwrap();
        let voice = dir.join("added-1");
        convert_piper(&onnx, &config, &voice).unwrap();
        assert_eq!(
            std::fs::read_to_string(voice.join("tokens.txt")).unwrap(),
            "_ 0
^ 1
  3
"
        );
        let model = std::fs::read(voice.join("pt_BR-faber-medium.onnx")).unwrap();
        assert!(model.starts_with(b"the model"));
        for (k, v) in [
            ("comment", "piper"),
            ("voice", "pt-br"),
            ("sample_rate", "22050"),
            ("language", "Portuguese"),
        ] {
            assert!(
                model
                    .windows(metadata_prop(k, v).len())
                    .any(|w| w == metadata_prop(k, v)),
                "{k}"
            );
        }
        let found = voices_at(&voice, "added-1");
        assert_eq!((&*found[0].name, &*found[0].lang), ("Piper Faber", "pt-BR"));

        std::fs::write(&config, "{}").unwrap();
        assert!(convert_piper(&onnx, &config, &dir.join("added-2")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn plain_piper_voices_are_added_with_their_config() {
        use crate::speech::{Models, NO_VOICE_CONFIG};
        let dir =
            std::env::temp_dir().join(format!("tinker-piper-{}", crate::soundfonts::new_id()));
        let models = Models::voices(dir.join("voices"));
        let e = models
            .add_link("https://huggingface.co/r/v/blob/main/de_DE-thorsten-low.onnx.json")
            .unwrap();
        assert_eq!(
            e.url,
            "https://huggingface.co/r/v/resolve/main/de_DE-thorsten-low.onnx"
        );
        assert_eq!(e.name, "Piper Thorsten");
        std::fs::create_dir_all(&dir).unwrap();
        let lone = dir.join("x.onnx");
        std::fs::write(&lone, b"model").unwrap();
        assert_eq!(models.import(&lone).unwrap_err(), NO_VOICE_CONFIG);
        assert_eq!(models.added().len(), 1, "only the link");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
