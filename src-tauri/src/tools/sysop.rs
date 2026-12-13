//! `SysOp`: everything that touches the system, parsed from a tool call. Its
//! approval wording lives here; what each one does is in `exec`.

use super::{
    args::{id_arg, opt_str, str_arg},
    exec, resolve_path,
};
use crate::{
    connectors::{self, Access},
    files,
    folders::{self, Folder, Scoped},
    state::AppState,
};
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use tenkts_store::Store;

#[derive(Debug, Clone)]
pub enum SysOp {
    ReadFile {
        path: PathBuf,
        base64: bool,
    },
    WriteFile {
        path: PathBuf,
        content: String,
    },
    ListDir {
        path: PathBuf,
    },
    Http {
        url: reqwest::Url,
        method: String,
        headers: Map<String, Value>,
        body: Option<String>,
        base64: bool,
    },
    Run {
        command: String,
        cwd: Option<PathBuf>,
    },
    Browse {
        url: reqwest::Url,
    },
    ListFolders {
        folders: Vec<Folder>,
    },
    FolderList {
        at: Scoped,
        exts: Vec<String>,
        limit: usize,
    },
    FolderSearch {
        at: Scoped,
        query: String,
        exts: Vec<String>,
        include_dirs: bool,
        limit: usize,
    },
    FolderRead {
        at: Scoped,
        base64: bool,
    },
    FolderWrite {
        at: Scoped,
        content: String,
        base64: bool,
    },
    FolderDelete {
        at: Scoped,
    },
    /// The model asks for a tool only the person can give it
    /// (`tinker_core::grants::PERSON_ONLY`), for this request.
    GrantTool {
        name: String,
        reason: String,
    },
    /// Whether a SQLite database the model wants to change can be found.
    DatabaseExists {
        name: String,
        folders: Vec<Folder>,
    },
    /// "Create database" for a stored CSV or Excel file.
    ConvertDatafile {
        id: i64,
        name: Option<String>,
        replace: bool,
    },
    VFileSave {
        name: String,
        source: VFileSource,
        base64: bool,
        mime: Option<String>,
        description: String,
        tags: Vec<String>,
        origin: String,
    },
    /// Build a .pptx from PptxGenJS code and keep it as a stored file.
    CreatePresentation {
        name: String,
        script: String,
        description: String,
        tags: Vec<String>,
    },
    VFileList {
        query: String,
        mime: String,
        tag: String,
        limit: usize,
    },
    VFileInfo {
        id: i64,
    },
    VFileRead {
        id: i64,
        base64: bool,
    },
    VFileOpen {
        id: i64,
    },
    VFileExport {
        id: i64,
        path: PathBuf,
    },
    VFileDelete {
        id: i64,
    },
    /// A widget wants the microphone and/or camera (asked before `getUserMedia`).
    Media {
        audio: bool,
        video: bool,
    },
    /// A widget started listening and no speech model is installed: download this one. Not a
    /// method of the bridge's own: `commands::speech::offer` makes it, and does the downloading.
    SpeechModel {
        name: String,
        size: u64,
    },
    /// A widget wants MIDI devices (asked before any port is listed or opened); `sysex` also
    /// lets it send and receive system exclusive messages, which can reprogram a device.
    Midi {
        sysex: bool,
    },
    /// What `tinker.connectors()` shows apps (no approval; never any values).
    ListConnectors,
    /// Invite codes on the server (`exec::invites`), for an administrator only.
    InvitesList {
        user: Option<String>,
    },
    InvitesShow {
        id: i64,
    },
    /// Make a batch: it hands out model credit, so it is confirmed every time.
    InvitesCreate {
        name: String,
        user: String,
        count: u64,
        days: i64,
        /// Dollars, as typed (`"12.50"`); the server checks it.
        credit_usd: String,
    },
    InvitesRevoke {
        id: i64,
    },
    InvitesRevokeCode {
        code: String,
    },
    /// A tool of a connector (email, ...). Which connector and how much it can
    /// do come from the connector's own definition.
    Connector {
        connector: &'static str,
        tool: &'static str,
        title: &'static str,
        access: Access,
        args: Value,
    },
}

/// Where a saved file's bytes come from: the call itself, or a file on disk.
#[derive(Debug, Clone)]
pub enum VFileSource {
    Content(String),
    Path(PathBuf),
}

impl SysOp {
    pub fn parse(name: &str, input: &Value, shared: &[Folder]) -> Result<SysOp, String> {
        let base64 = input["encoding"].as_str() == Some("base64");
        let at = |rel_key: &str| -> Result<Scoped, String> {
            folders::scope(
                shared,
                &str_arg(input, "folder")?,
                input[rel_key].as_str().unwrap_or(""),
            )
        };
        let limit = input["limit"].as_u64().map_or(folders::DEFAULT_LIMIT, |n| {
            (n as usize).clamp(1, folders::MAX_LIMIT)
        });
        let exts: Vec<String> = input["extensions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e.as_str())
            .map(|e| e.trim_start_matches('.').to_lowercase())
            .collect();
        Ok(match name {
            "read_file" => SysOp::ReadFile {
                path: resolve_path(&str_arg(input, "path")?),
                base64,
            },
            "write_file" => SysOp::WriteFile {
                path: resolve_path(&str_arg(input, "path")?),
                content: str_arg(input, "content")?,
            },
            "list_dir" => SysOp::ListDir {
                path: resolve_path(&str_arg(input, "path")?),
            },
            "http_request" => {
                let r = tinker_core::web::HttpRequest::parse(input)?;
                SysOp::Http {
                    url: r.url,
                    method: r.method,
                    headers: r.headers,
                    body: r.body,
                    base64: r.base64,
                }
            }
            "run_command" if cfg!(feature = "appstore") => {
                return Err(
                    "Running commands is not available in the Mac App Store version of Tinker."
                        .into(),
                )
            }
            "run_command" => SysOp::Run {
                command: str_arg(input, "command")?,
                cwd: opt_str(input, "cwd").map(|c| resolve_path(&c)),
            },
            "open_url" | "browse" => SysOp::Browse {
                url: crate::browser::normalize(&str_arg(input, "url")?)?,
            },
            "list_folders" => SysOp::ListFolders {
                folders: shared.to_vec(),
            },
            "database_exists" => SysOp::DatabaseExists {
                name: str_arg(input, "name")?,
                folders: shared.to_vec(),
            },
            "convert_datafile_to_db" => SysOp::ConvertDatafile {
                id: id_arg(input)?,
                name: opt_str(input, "name"),
                replace: input["replace"].as_bool().unwrap_or(false),
            },
            "folder_list" => SysOp::FolderList {
                at: at("path")?,
                exts,
                limit,
            },
            "folder_search" => SysOp::FolderSearch {
                at: at("path")?,
                query: input["query"].as_str().unwrap_or("").to_string(),
                exts,
                include_dirs: input["include_dirs"].as_bool().unwrap_or(false),
                limit,
            },
            "folder_read" => SysOp::FolderRead {
                at: at("path")?,
                base64,
            },
            "folder_write" => {
                let at = at("path")?;
                if at.path == at.root {
                    return Err("Give a file path inside the folder.".into());
                }
                SysOp::FolderWrite {
                    at,
                    content: str_arg(input, "content")?,
                    base64,
                }
            }
            "folder_delete" => {
                let at = at("path")?;
                if at.path == at.root {
                    return Err("Give a file path inside the folder.".into());
                }
                SysOp::FolderDelete { at }
            }
            "vfile_save" => {
                let source = match (opt_str(input, "from_path"), input["content"].as_str()) {
                    (Some(p), _) => VFileSource::Path(resolve_path(&p)),
                    (None, Some(c)) => VFileSource::Content(c.to_string()),
                    (None, None) => return Err("Give `content` or `from_path`.".into()),
                };
                let name = match (opt_str(input, "name"), &source) {
                    (Some(n), _) => n,
                    (None, VFileSource::Path(p)) => p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .ok_or("Missing `name`.")?,
                    (None, _) => return Err("Missing string argument `name`.".into()),
                };
                // `folder` ("reports/2024") goes in front of the name; the folders are made when saving.
                let folder = opt_str(input, "folder").unwrap_or_default();
                let folder = folder.trim().trim_matches(['/', '\\']);
                let name = if folder.is_empty() {
                    name
                } else {
                    format!("{folder}/{name}")
                };
                let name = name.replace('\\', "/").trim_matches('/').to_string();
                if name.is_empty()
                    || name
                        .split('/')
                        .any(|p| p == ".." || p == "." || p.trim().is_empty())
                {
                    return Err(
                        "`name` must be a file name, optionally with folders, without `..`.".into(),
                    );
                }
                let tag_list: Vec<&str> = match &input["tags"] {
                    Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
                    Value::String(s) => vec![s.as_str()],
                    _ => vec![],
                };
                SysOp::VFileSave {
                    name,
                    source,
                    base64,
                    mime: opt_str(input, "mime"),
                    description: opt_str(input, "description").unwrap_or_default(),
                    tags: files::clean_tags(tag_list),
                    origin: opt_str(input, "source").unwrap_or_default(),
                }
            }
            "create_presentation" => {
                let mut name = str_arg(input, "name")?
                    .replace('\\', "/")
                    .trim_matches('/')
                    .to_string();
                if name.is_empty() || name.split('/').any(|p| p == ".." || p.is_empty()) {
                    return Err(
                        "`name` must be a file name, optionally with folders, without `..`.".into(),
                    );
                }
                if !name.to_lowercase().ends_with(".pptx") {
                    name.push_str(".pptx");
                }
                let tag_list: Vec<&str> = match &input["tags"] {
                    Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
                    Value::String(s) => vec![s.as_str()],
                    _ => vec![],
                };
                SysOp::CreatePresentation {
                    name,
                    script: str_arg(input, "script")?,
                    description: opt_str(input, "description").unwrap_or_default(),
                    tags: files::clean_tags(tag_list),
                }
            }
            "vfile_list" => SysOp::VFileList {
                query: input["query"].as_str().unwrap_or("").trim().to_string(),
                mime: input["mime"].as_str().unwrap_or("").trim().to_string(),
                tag: input["tag"].as_str().unwrap_or("").trim().to_string(),
                limit: input["limit"]
                    .as_u64()
                    .map_or(50, |n| (n as usize).clamp(1, 500)),
            },
            "vfile_info" => SysOp::VFileInfo { id: id_arg(input)? },
            "vfile_read" => SysOp::VFileRead {
                id: id_arg(input)?,
                base64,
            },
            "vfile_open" => SysOp::VFileOpen { id: id_arg(input)? },
            "vfile_export" => SysOp::VFileExport {
                id: id_arg(input)?,
                path: resolve_path(&str_arg(input, "path")?),
            },
            "vfile_delete" => SysOp::VFileDelete { id: id_arg(input)? },
            "media_access" => {
                let (audio, video) = (
                    input["audio"].as_bool().unwrap_or(false),
                    input["video"].as_bool().unwrap_or(false),
                );
                if !audio && !video {
                    return Err("Ask for audio, video or both.".into());
                }
                SysOp::Media { audio, video }
            }
            "midi_access" => SysOp::Midi {
                sysex: input["sysex"].as_bool().unwrap_or(false),
            },
            "list_connectors" => SysOp::ListConnectors,
            "invites_list" => SysOp::InvitesList {
                user: opt_str(input, "user").map(|u| u.trim().to_string()),
            },
            "invites_show" => SysOp::InvitesShow { id: id_arg(input)? },
            "invites_create" => {
                let name = opt_str(input, "name").unwrap_or_default().trim().to_string();
                let user = opt_str(input, "user").unwrap_or_default().trim().to_string();
                if name.is_empty() && user.is_empty() {
                    return Err(
                        "Give the batch a `name`, or the `user` (an address) it is for.".into(),
                    );
                }
                let count = match &input["count"] {
                    Value::Null => exec::invites::DEFAULT_COUNT,
                    v => v
                        .as_u64()
                        .filter(|n| (1..=1000).contains(n))
                        .ok_or("`count` is 1 to 1000 codes.")?,
                };
                let days = match &input["days"] {
                    Value::Null => exec::invites::DEFAULT_DAYS,
                    v => v
                        .as_i64()
                        .filter(|n| (1..=3650).contains(n))
                        .ok_or("`days` is 1 to 3650.")?,
                };
                let credit_usd = match &input["credit_usd"] {
                    Value::Null => exec::invites::DEFAULT_CREDIT_USD.to_string(),
                    Value::Number(n) if n.as_f64().is_some_and(|d| d >= 0.0) => n.to_string(),
                    Value::String(t) if !t.trim().is_empty() => t.trim().to_string(),
                    _ => {
                        return Err(
                            "`credit_usd` is dollars, 0 or more, like 100 or 12.50.".into(),
                        )
                    }
                };
                SysOp::InvitesCreate {
                    name,
                    user,
                    count,
                    days,
                    credit_usd,
                }
            }
            "invites_revoke" => SysOp::InvitesRevoke { id: id_arg(input)? },
            "invites_revoke_code" => SysOp::InvitesRevokeCode {
                code: str_arg(input, "code")?.trim().to_string(),
            },
            other => {
                let (c, t) = connectors::find_tool(other)
                    .ok_or_else(|| format!("Unknown tool `{other}`."))?;
                if !(input.is_object() || input.is_null()) {
                    return Err("Tool arguments must be an object.".into());
                }
                SysOp::Connector {
                    connector: c.id(),
                    tool: t.name,
                    title: t.title,
                    access: t.access,
                    args: if input.is_null() {
                        json!({})
                    } else {
                        input.clone()
                    },
                }
            }
        })
    }

    pub fn title(&self) -> &'static str {
        match self {
            SysOp::ReadFile { .. } => "Read a file",
            SysOp::WriteFile { .. } => "Write a file",
            SysOp::ListDir { .. } => "List a folder",
            SysOp::Http { .. } => "Make a web request",
            SysOp::Run { .. } => "Run a command",
            SysOp::Browse { .. } => "Open a web page",
            SysOp::Media {
                audio: true,
                video: true,
            } => "Use the camera and microphone",
            SysOp::Media { video: true, .. } => "Use the camera",
            SysOp::Media { .. } => "Use the microphone",
            SysOp::SpeechModel { .. } => "Download a speech model",
            SysOp::Midi { sysex: true } => "Use MIDI devices, including system exclusive",
            SysOp::Midi { .. } => "Use MIDI devices",
            SysOp::FolderDelete { .. } => "Delete a file",
            SysOp::GrantTool { .. } => "Give the model a tool",
            SysOp::Connector { title, .. } => title,
            SysOp::ListFolders { .. }
            | SysOp::FolderList { .. }
            | SysOp::FolderSearch { .. }
            | SysOp::FolderRead { .. }
            | SysOp::FolderWrite { .. } => "Use a shared folder",
            SysOp::ListConnectors => "List connectors",
            SysOp::InvitesList { .. } | SysOp::InvitesShow { .. } => "Read invite codes",
            SysOp::InvitesCreate { .. } => "Make invite codes",
            SysOp::InvitesRevoke { .. } => "Withdraw an invite batch",
            SysOp::InvitesRevokeCode { .. } => "Withdraw an invite code",
            SysOp::DatabaseExists { .. } => "Look for a database",
            SysOp::ConvertDatafile { .. } => "Create a database",
            SysOp::VFileSave {
                source: VFileSource::Path(_),
                ..
            } => "Import a file into the database",
            SysOp::CreatePresentation { .. } => "Create a presentation",
            SysOp::VFileOpen { .. } => "Open a stored file",
            SysOp::VFileExport { .. } => "Export a stored file",
            SysOp::VFileDelete { .. } => "Delete a stored file",
            SysOp::VFileSave { .. }
            | SysOp::VFileList { .. }
            | SysOp::VFileInfo { .. }
            | SysOp::VFileRead { .. } => "Use stored files",
        }
    }

    /// Shared-folder reads and additions run freely; everything else, and every
    /// deletion, is shown to the user first. Stored files can be saved from
    /// content, listed and read freely; importing from disk, opening in another
    /// app, exporting and deleting ask.
    pub fn needs_approval(&self) -> bool {
        !matches!(
            self,
            SysOp::VFileSave {
                source: VFileSource::Content(_),
                ..
            } | SysOp::CreatePresentation { .. }
                | SysOp::VFileList { .. }
                | SysOp::VFileInfo { .. }
                | SysOp::VFileRead { .. }
        ) && !matches!(
            self,
            SysOp::ListFolders { .. }
                | SysOp::FolderList { .. }
                | SysOp::FolderSearch { .. }
                | SysOp::FolderRead { .. }
                | SysOp::FolderWrite { .. }
                | SysOp::ListConnectors
                | SysOp::DatabaseExists { .. }
                | SysOp::InvitesList { .. }
                | SysOp::InvitesShow { .. }
        )
    }

    /// `detail`, with stored files named instead of numbered.
    pub fn detail_with(&self, cache: &dyn Store) -> String {
        let label = |id: &i64| match cache.vfile_get(*id) {
            Some(f) => format!("{} ({}, {} bytes)", f.name, f.mime, f.size),
            None => format!("stored file #{id}"),
        };
        match self {
            SysOp::VFileOpen { id } | SysOp::VFileDelete { id } => label(id),
            SysOp::ConvertDatafile { id, .. } => format!("{}\n\n{}", label(id), self.detail()),
            SysOp::VFileExport { id, path } => format!("{}\n\nto {}", label(id), path.display()),
            _ => self.detail(),
        }
    }

    pub fn detail(&self) -> String {
        match self {
            SysOp::ReadFile { path, .. } | SysOp::ListDir { path } => path.display().to_string(),
            SysOp::WriteFile { path, content } => {
                let preview: String = content.chars().take(600).collect();
                let more = if content.chars().count() > 600 {
                    "\n…"
                } else {
                    ""
                };
                format!("{}\n\n{preview}{more}", path.display())
            }
            SysOp::Http { url, method, .. } => format!("{method} {url}"),
            SysOp::Browse { url } => url.to_string(),
            SysOp::Media { .. } => "This app wants to record from your device.".into(),
            SysOp::SpeechModel { name, size } => format!(
                "This app wants to listen to you, and that takes a speech model. Download {name} ({} MB)? It runs on this computer: nothing you say leaves it. You can choose another in /speech.",
                size / 1_048_576
            ),
            SysOp::Midi { sysex: true } => "This app wants to play and listen to your MIDI devices, and to send and receive system exclusive messages, which can change how a device is set up.".into(),
            SysOp::Midi { .. } => "This app wants to play and listen to your MIDI devices.".into(),
            SysOp::Run { command, cwd } => match cwd {
                Some(dir) => format!("{command}\n\nin {}", dir.display()),
                None => command.clone(),
            },
            SysOp::FolderDelete { at } => format!("{}\n\n{}", at.label(), at.path.display()),
            SysOp::GrantTool { name, reason } => {
                let why = if reason.trim().is_empty() {
                    String::new()
                } else {
                    format!("\n\nThe model says: {}", reason.trim())
                };
                format!("The model asks for {name}, which it was not given for this request.{why}\n\nAllowing it only lets the model ask: each command it runs still needs your approval.")
            }
            SysOp::DatabaseExists { name, .. } => name.clone(),
            SysOp::ConvertDatafile { id, name, replace } => {
                let named = name
                    .as_ref()
                    .map_or(String::new(), |n| format!(" named \"{n}\""));
                let replacing = if *replace {
                    ", replacing one of that name"
                } else {
                    ""
                };
                format!("Turn stored file #{id} into a new SQLite database{named}{replacing}")
            }
            SysOp::Connector {
                connector,
                tool,
                args,
                ..
            } => connectors::get(connector)
                .map(|c| c.describe(tool, args))
                .unwrap_or_default(),
            SysOp::VFileSave {
                name,
                source: VFileSource::Path(p),
                ..
            } => {
                format!("Copy {} into the database as \"{name}\"", p.display())
            }
            SysOp::InvitesCreate {
                name,
                user,
                count,
                days,
                credit_usd,
            } => {
                let credit = credit_usd.trim_start_matches('$');
                let named = match (name.as_str(), user.as_str()) {
                    (n, "") => format!("Batch \"{n}\"."),
                    ("", u) => format!("For {u}, to pass on to friends."),
                    (n, u) => format!("Batch \"{n}\", for {u}, to pass on to friends."),
                };
                let codes = if *count == 1 {
                    "1 invite code".to_string()
                } else {
                    format!("{count} invite codes")
                };
                format!(
                    "{codes}. Each one makes a power-user account with ${credit} of model credit, once, within {days} days.\n\n{named}"
                )
            }
            SysOp::InvitesRevoke { id } => format!(
                "Batch #{id}: its unused codes stop working. Accounts made with it keep what they got."
            ),
            SysOp::InvitesRevokeCode { code } => {
                let ends: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
                let ends = &ends[ends.len().saturating_sub(4)..];
                format!("The code ending {ends} stops working.")
            }
            SysOp::VFileOpen { id } | SysOp::VFileDelete { id } => format!("stored file #{id}"),
            SysOp::VFileExport { id, path } => {
                format!("stored file #{id}\n\nto {}", path.display())
            }
            SysOp::VFileSave { .. }
            | SysOp::CreatePresentation { .. }
            | SysOp::VFileList { .. }
            | SysOp::VFileInfo { .. }
            | SysOp::VFileRead { .. }
            | SysOp::ListConnectors
            | SysOp::InvitesList { .. }
            | SysOp::InvitesShow { .. }
            | SysOp::ListFolders { .. }
            | SysOp::FolderList { .. }
            | SysOp::FolderSearch { .. }
            | SysOp::FolderRead { .. }
            | SysOp::FolderWrite { .. } => String::new(),
        }
    }

    /// Key under which "allow for this session" is remembered.
    pub fn allow_key(&self) -> String {
        match self {
            SysOp::ReadFile { .. } | SysOp::ListDir { .. } => "read".into(),
            SysOp::WriteFile { path, .. } => format!("write:{}", path.display()),
            SysOp::Http { url, .. } => format!("http:{}", url.host_str().unwrap_or_default()),
            SysOp::Run { command, .. } => format!("run:{command}"),
            SysOp::Browse { .. } => "browse".into(),
            SysOp::Media { audio, video } => format!("media:{audio}:{video}"),
            SysOp::SpeechModel { name, .. } => format!("speech-model:{name}"),
            SysOp::Midi { sysex } => format!("midi:{sysex}"),
            SysOp::FolderDelete { at } => format!("delete:{}", at.path.display()),
            SysOp::GrantTool { name, .. } => format!("grant:{name}"),
            SysOp::VFileSave { .. } => "vfile:import".into(),
            SysOp::VFileOpen { id } => format!("vfile:open:{id}"),
            SysOp::VFileExport { id, path } => format!("vfile:export:{id}:{}", path.display()),
            SysOp::VFileDelete { id } => format!("vfile:delete:{id}"),
            SysOp::ConvertDatafile { id, .. } => format!("db:create:{id}"),
            SysOp::InvitesList { .. } | SysOp::InvitesShow { .. } => "invites:read".into(),
            SysOp::InvitesCreate { .. } => "invites:create".into(),
            SysOp::InvitesRevoke { id } => format!("invites:revoke:{id}"),
            SysOp::InvitesRevokeCode { code } => format!("invites:revoke-code:{code}"),
            SysOp::Connector {
                connector, access, ..
            } => format!("connector:{connector}:{access:?}"),
            _ => "folders".into(),
        }
    }

    /// The host of a web request or page; its approval is remembered across tasks.
    pub fn remembered_host(&self) -> Option<String> {
        match self {
            SysOp::Http { url, .. } | SysOp::Browse { url } => {
                url.host_str().map(str::to_lowercase)
            }
            _ => None,
        }
    }

    pub fn session_label(&self) -> String {
        match self {
            SysOp::ReadFile { .. } | SysOp::ListDir { .. } => "Allow all reads this session".into(),
            SysOp::WriteFile { .. } => "Allow writes to this file this session".into(),
            SysOp::Http { url, .. } => {
                format!("Always allow {}", url.host_str().unwrap_or("this host"))
            }
            SysOp::Run { .. } => "Allow this exact command this session".into(),
            SysOp::Browse { url } => {
                format!("Always allow {}", url.host_str().unwrap_or("this host"))
            }
            SysOp::Media { .. } | SysOp::Midi { .. } => {
                "Allow this app to use it this session".into()
            }
            SysOp::FolderDelete { .. } => "Allow deleting this file this session".into(),
            SysOp::VFileSave { .. } => "Allow imports this session".into(),
            SysOp::VFileOpen { .. } => "Allow opening this file this session".into(),
            // Deleting, exporting and creating a database are confirmed every time.
            SysOp::VFileDelete { .. }
            | SysOp::VFileExport { .. }
            | SysOp::ConvertDatafile { .. } => String::new(),
            SysOp::Connector {
                connector, access, ..
            } => {
                let name = connectors::get(connector).map_or("this connector", |c| c.name());
                match access {
                    Access::Read => format!("Allow reading {name} this session"),
                    Access::Change => format!("Allow changes to {name} this session"),
                    // Anything that goes out to other people is confirmed every time.
                    Access::Send => String::new(),
                }
            }
            _ => String::new(),
        }
    }

    pub async fn execute(&self, state: &AppState) -> Result<Value, String> {
        match self {
            SysOp::ListConnectors => Ok(connectors::summary(state)),
            SysOp::InvitesList { user } => exec::invites::list(state, user.clone()).await,
            SysOp::InvitesShow { id } => exec::invites::show(state, *id).await,
            SysOp::InvitesCreate {
                name,
                user,
                count,
                days,
                credit_usd,
            } => {
                let batch = json!({
                    "name": name, "user": user, "count": count, "days": days,
                    "credit_usd": credit_usd,
                });
                exec::invites::create(state, batch).await
            }
            SysOp::InvitesRevoke { id } => exec::invites::revoke(state, *id).await,
            SysOp::InvitesRevokeCode { code } => {
                exec::invites::revoke_code(state, code.clone()).await
            }
            SysOp::VFileSave {
                name,
                source,
                base64,
                mime,
                description,
                tags,
                origin,
            } => exec::vfiles::save(
                state,
                name,
                source,
                *base64,
                mime.as_deref(),
                description,
                tags,
                origin,
            ),
            SysOp::CreatePresentation {
                name,
                script,
                description,
                tags,
            } => exec::pptx::create(state, name, script.clone(), description, tags).await,
            SysOp::VFileList {
                query,
                mime,
                tag,
                limit,
            } => exec::vfiles::list(state, query, mime, tag, *limit),
            SysOp::VFileInfo { id } => exec::vfiles::info(state, *id),
            SysOp::VFileRead { id, base64 } => exec::vfiles::read(state, *id, *base64),
            SysOp::VFileOpen { id } => exec::vfiles::open(state, *id),
            SysOp::VFileExport { id, path } => exec::vfiles::export(state, *id, path).await,
            SysOp::VFileDelete { id } => exec::vfiles::delete(state, *id),
            SysOp::Connector {
                connector,
                tool,
                args,
                ..
            } => {
                let c = connectors::get(connector).ok_or("Unknown connector.")?;
                connectors::call(state, c, tool, args).await
            }
            SysOp::ReadFile { path, base64 } => exec::fs::read_file(path, *base64).await,
            SysOp::WriteFile { path, content } => exec::fs::write_file(path, content).await,
            SysOp::ListDir { path } => exec::fs::list_dir(path).await,
            SysOp::Http {
                url,
                method,
                headers,
                body,
                base64,
            } => {
                exec::http::request(&state.http, url, method, headers, body.as_deref(), *base64)
                    .await
            }
            SysOp::Run { command, cwd } => exec::run::run_command(command, cwd.as_ref()).await,
            SysOp::ListFolders { folders } => Ok(exec::folders::list_folders(folders)),
            SysOp::FolderList { at, exts, limit } => exec::folders::list(at, exts, *limit).await,
            SysOp::FolderSearch {
                at,
                query,
                exts,
                include_dirs,
                limit,
            } => exec::folders::search(at, query, exts, *include_dirs, *limit).await,
            SysOp::FolderRead { at, base64 } => exec::folders::read(at, *base64).await,
            SysOp::FolderWrite {
                at,
                content,
                base64,
            } => exec::folders::write(at, content, *base64).await,
            SysOp::FolderDelete { at } => exec::folders::delete(at).await,
            SysOp::DatabaseExists { name, folders } => {
                exec::databases::exists(state, name, folders).await
            }
            SysOp::ConvertDatafile { id, name, replace } => {
                crate::tabular::create_database(state, *id, name.as_deref(), *replace).await
            }
            // The host page opens the browser view; this only reports the address.
            SysOp::Browse { url } => Ok(json!({ "url": url.as_str() })),
            SysOp::Media { audio, video } => {
                // The webview's own request follows; let it through (media_gate.rs).
                crate::media_gate::arm(*audio, *video);
                Ok(json!({ "granted": true }))
            }
            SysOp::Midi { .. } | SysOp::SpeechModel { .. } | SysOp::GrantTool { .. } => {
                Ok(json!({ "granted": true }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_keys_ops() {
        let op = SysOp::parse(
            "http_request",
            &json!({"url": "https://example.com/a"}),
            &[],
        )
        .unwrap();
        assert_eq!(op.allow_key(), "http:example.com");
        assert!(SysOp::parse("http_request", &json!({"url": "file:///etc/passwd"}), &[]).is_err());
        assert!(SysOp::parse("nope", &json!({}), &[]).is_err());
        let op = SysOp::parse("read_file", &json!({"path": "~/x.txt"}), &[]).unwrap();
        assert_eq!(op.allow_key(), "read");
    }

    #[test]
    fn looking_for_a_database_runs_freely_and_creating_one_asks_every_time() {
        let op = SysOp::parse("database_exists", &json!({"name": "sales"}), &[]).unwrap();
        assert!(!op.needs_approval());
        let op = SysOp::parse(
            "convert_datafile_to_db",
            &json!({"id": 7, "name": "sales", "replace": true}),
            &[],
        )
        .unwrap();
        assert!(op.needs_approval() && op.session_label().is_empty());
        assert_eq!(op.allow_key(), "db:create:7");
        assert!(op.detail().contains("named \"sales\", replacing"));
        assert!(SysOp::parse("convert_datafile_to_db", &json!({}), &[]).is_err());
    }

    #[test]
    fn presentations_need_no_approval_and_get_an_extension() {
        let op = SysOp::parse(
            "create_presentation",
            &json!({"name": "q1/plan", "script": "pptx.addSlide();"}),
            &[],
        )
        .unwrap();
        assert!(!op.needs_approval());
        assert!(matches!(&op, SysOp::CreatePresentation { name, .. } if name == "q1/plan.pptx"));
        assert!(SysOp::parse(
            "create_presentation",
            &json!({"name": "../x.pptx", "script": "x"}),
            &[]
        )
        .is_err());
        assert!(SysOp::parse("create_presentation", &json!({"name": "a"}), &[]).is_err());
    }

    #[test]
    fn stored_file_approvals() {
        let save = |v: Value| SysOp::parse("vfile_save", &v, &[]).unwrap();
        assert!(!save(json!({"name": "a.txt", "content": "hi"})).needs_approval());
        assert!(save(json!({"from_path": "~/a.txt"})).needs_approval());
        assert!(SysOp::parse("vfile_save", &json!({"name": "../a", "content": "x"}), &[]).is_err());
        assert!(SysOp::parse("vfile_save", &json!({"content": "x"}), &[]).is_err());
        match save(json!({"name": "q1.pdf", "folder": "/reports/2024/", "content": "x"})) {
            SysOp::VFileSave { name, .. } => assert_eq!(name, "reports/2024/q1.pdf"),
            _ => unreachable!(),
        }
        assert!(SysOp::parse(
            "vfile_save",
            &json!({"name": "a.txt", "folder": "x/../y", "content": "x"}),
            &[]
        )
        .is_err());
        for t in ["vfile_open", "vfile_delete"] {
            assert!(SysOp::parse(t, &json!({"id": 1}), &[])
                .unwrap()
                .needs_approval());
        }
        assert!(!SysOp::parse("vfile_read", &json!({"id": 1}), &[])
            .unwrap()
            .needs_approval());
    }

    #[test]
    fn invite_codes_are_read_freely_and_made_or_withdrawn_only_when_confirmed() {
        let op = |t: &str, v: Value| SysOp::parse(t, &v, &[]);
        assert!(!op("invites_list", json!({})).unwrap().needs_approval());
        assert!(!op("invites_show", json!({"id": 3})).unwrap().needs_approval());
        let made = op("invites_create", json!({"name": "Beta"})).unwrap();
        assert!(made.needs_approval() && made.session_label().is_empty());
        assert!(made.detail().contains("10 invite codes"), "{}", made.detail());
        assert!(made.detail().contains("$100 of model credit"), "{}", made.detail());
        let mine = op(
            "invites_create",
            json!({"user": "ann@x.co", "count": 1, "days": 7, "credit_usd": 12.5}),
        )
        .unwrap();
        let d = mine.detail();
        assert!(d.contains("1 invite code."), "{d}");
        assert!(d.contains("$12.5 of model credit, once, within 7 days"), "{d}");
        assert!(d.contains("For ann@x.co"), "{d}");
        for v in [
            json!({}),
            json!({"name": "B", "count": 0}),
            json!({"name": "B", "count": 1001}),
            json!({"name": "B", "days": 0}),
            json!({"name": "B", "credit_usd": -1}),
            json!({"name": "B", "credit_usd": true}),
        ] {
            assert!(op("invites_create", v.clone()).is_err(), "{v}");
        }
        for (t, v) in [
            ("invites_revoke", json!({"id": 3})),
            ("invites_revoke_code", json!({"code": "K7QM-4XHT-9RWD"})),
        ] {
            let o = op(t, v).unwrap();
            assert!(o.needs_approval() && o.session_label().is_empty());
        }
        let o = op("invites_revoke_code", json!({"code": "K7QM-4XHT-9RWD"})).unwrap();
        assert_eq!(o.detail(), "The code ending 9RWD stops working.");
    }
}
