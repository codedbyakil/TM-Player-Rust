//! Direct `extern "C"` FFI to prebuilt `libtdjson.so` (zero Java/JNI).
//! Runs `td_receive` on a dedicated background worker thread and communicates with the
//! UI/streaming layers over bounded lock-free channels.

use crossbeam_channel::{bounded, Receiver, Sender};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_double, c_int};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

#[cfg(target_os = "android")]
#[link(name = "tdjson")]
extern "C" {
    fn td_create_client_id() -> c_int;
    fn td_send(client_id: c_int, request: *const c_char);
    fn td_receive(timeout: c_double) -> *const c_char;
    fn td_execute(request: *const c_char) -> *const c_char;
}

#[derive(Debug, Clone)]
pub enum AuthState {
    Initializing,
    MissingCredentials,
    WaitPhoneNumber,
    WaitQrCode(String),
    WaitCode { phone: String },
    WaitPassword { hint: String },
    Ready { user_name: String },
    LoggingOut,
    Closed,
    Error(String),
}

#[derive(Debug, Clone)]
pub struct FileProgress {
    pub file_id: i32,
    pub size: u64,
    pub download_offset: u64,
    pub downloaded_prefix_size: u64,
    pub downloaded_size: u64,
    pub downloading_active: bool,
    pub completed: bool,
    pub local_path: String,
}

#[derive(Debug, Clone)]
pub struct ChatSummary {
    pub id: i64,
    pub title: String,
    pub chat_type: ChatKind,
    pub photo_file_id: Option<i32>,
    pub unread_count: i32,
    pub is_archived: bool,
    pub is_pinned: bool,
    pub folder_ids: Vec<i32>,
    pub last_activity_ts: i64,
    pub video_count: u32,
    pub has_videos: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatKind {
    Channel,
    Supergroup,
    Group,
    Private,
}

#[derive(Debug, Clone)]
pub struct VideoMessage {
    pub chat_id: i64,
    pub message_id: i64,
    pub file_id: i32,
    pub thumbnail_file_id: Option<i32>,
    pub file_name: String,
    pub caption: String,
    pub mime_type: String,
    pub width: i32,
    pub height: i32,
    pub duration_sec: u32,
    pub size_bytes: u64,
    pub timestamp: i64,
    pub is_document: bool,
    pub is_archive: bool,
}

#[derive(Debug, Clone)]
pub enum TdEvent {
    Auth(AuthState),
    FileUpdate(FileProgress),
    ChatUpdated(ChatSummary),
    VideosBatch { chat_id: i64, items: Vec<VideoMessage> },
    ConnectionState { online: bool, label: String },
    Notice(String),
}

pub enum TdCommand {
    RequestQrLogin,
    SubmitPhone(String),
    SubmitCode(String),
    SubmitPassword(String),
    LogOut,
    LoadChats { limit: i32, archived: bool },
    SearchChatVideos { chat_id: i64, from_message_id: i64, limit: i32 },
    DownloadFile {
        file_id: i32,
        priority: i32,
        offset: u64,
        limit: u64,
        synchronous: bool,
    },
    CancelDownload { file_id: i32, only_if_pending: bool },
    DeleteFile { file_id: i32 },
    GetFile { file_id: i32 },
    SetNetworkOnline(bool),
    Shutdown,
}

pub type FileWaiterMap = Arc<Mutex<HashMap<i32, FileProgress>>>;

#[derive(Clone)]
pub struct TdClientHandle {
    cmd_tx: Sender<TdCommand>,
    evt_rx: Option<Arc<Receiver<TdEvent>>>,
    pub files: FileWaiterMap,
    running: Arc<AtomicBool>,
    is_owner: bool,
}

impl TdClientHandle {
    pub fn spawn(
        data_dir: &Path,
        api_id: i32,
        api_hash: &str,
        device_model: &str,
        system_version: &str,
    ) -> Self {
        let (cmd_tx, cmd_rx) = bounded::<TdCommand>(256);
        let (evt_tx, evt_rx) = bounded::<TdEvent>(512);
        let files: FileWaiterMap = Arc::new(Mutex::new(HashMap::with_capacity(64)));
        let running = Arc::new(AtomicBool::new(true));

        let db_dir = data_dir.join("tdlib_db").to_string_lossy().into_owned();
        let files_dir = data_dir.join("tdlib_files").to_string_lossy().into_owned();
        let api_hash = api_hash.to_string();
        let device_model = device_model.to_string();
        let system_version = system_version.to_string();
        let files_bg = Arc::clone(&files);
        let running_bg = Arc::clone(&running);

        thread::Builder::new()
            .name("tm-tdlib".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                #[cfg(target_os = "android")]
                run_tdlib_android(
                    cmd_rx,
                    evt_tx,
                    files_bg,
                    running_bg,
                    db_dir,
                    files_dir,
                    api_id,
                    api_hash,
                    device_model,
                    system_version,
                );
                #[cfg(not(target_os = "android"))]
                {
                    let _ = (cmd_rx, files_bg, db_dir, files_dir, api_hash, device_model, system_version);
                    let _ = evt_tx.send(if api_id <= 0 {
                        TdEvent::Auth(AuthState::MissingCredentials)
                    } else {
                        TdEvent::Auth(AuthState::WaitQrCode("tg://login?token=demo".into()))
                    });
                    while running_bg.load(Ordering::Relaxed) {
                        thread::sleep(std::time::Duration::from_millis(200));
                    }
                }
            })
            .expect("spawn tdlib thread");

        Self {
            cmd_tx,
            evt_rx: Some(Arc::new(evt_rx)),
            files,
            running,
            is_owner: true,
        }
    }

    /// Cheap non-owning clone sharing the single TDLib worker thread and database lock.
    pub fn share(&self) -> Self {
        Self {
            cmd_tx: self.cmd_tx.clone(),
            evt_rx: None,
            files: Arc::clone(&self.files),
            running: Arc::clone(&self.running),
            is_owner: false,
        }
    }

    pub fn try_recv_event(&self) -> Option<TdEvent> {
        self.evt_rx.as_ref()?.try_recv().ok()
    }

    pub fn send(&self, cmd: TdCommand) {
        let _ = self.cmd_tx.try_send(cmd);
    }

    pub fn file_snapshot(&self, file_id: i32) -> Option<FileProgress> {
        self.files.lock().ok()?.get(&file_id).cloned()
    }
}

impl Drop for TdClientHandle {
    fn drop(&mut self) {
        if self.is_owner {
            self.running.store(false, Ordering::SeqCst);
            let _ = self.cmd_tx.try_send(TdCommand::Shutdown);
        }
    }
}

#[cfg(target_os = "android")]
#[allow(clippy::too_many_arguments)]
fn run_tdlib_android(
    cmd_rx: Receiver<TdCommand>,
    evt_tx: Sender<TdEvent>,
    files: FileWaiterMap,
    running: Arc<AtomicBool>,
    db_dir: String,
    files_dir: String,
    api_id: i32,
    api_hash: String,
    device_model: String,
    system_version: String,
) {
    // Silence verbose TDLib logging immediately to avoid logcat churn on 512MB TV boxes.
    let quiet = json!({ "@type": "setLogVerbosityLevel", "new_verbosity_level": 1 });
    td_execute_json(&quiet);

    if api_id <= 0 || api_hash.trim().is_empty() {
        let _ = evt_tx.send(TdEvent::Auth(AuthState::MissingCredentials));
    }

    let client_id = unsafe { td_create_client_id() };
    let send_raw = |v: &Value| {
        if let Ok(c) = CString::new(v.to_string()) {
            unsafe { td_send(client_id, c.as_ptr()) };
        }
    };

    // Kick TDLib update loop with an initial harmless request.
    send_raw(&json!({ "@type": "getOption", "name": "version" }));

    let mut current_phone = String::new();
    while running.load(Ordering::Relaxed) {
        // Drain pending commands from UI/streaming without blocking receive.
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                TdCommand::RequestQrLogin => {
                    send_raw(&json!({ "@type": "requestQrCodeAuthentication" }));
                }
                TdCommand::SubmitPhone(phone) => {
                    current_phone = phone.clone();
                    send_raw(&json!({
                        "@type": "setAuthenticationPhoneNumber",
                        "phone_number": phone,
                        "settings": { "@type": "phoneNumberAuthenticationSettings" }
                    }));
                }
                TdCommand::SubmitCode(code) => {
                    send_raw(&json!({ "@type": "checkAuthenticationCode", "code": code }));
                }
                TdCommand::SubmitPassword(pw) => {
                    send_raw(&json!({ "@type": "checkAuthenticationPassword", "password": pw }));
                }
                TdCommand::LogOut => {
                    send_raw(&json!({ "@type": "logOut" }));
                }
                TdCommand::LoadChats { limit, archived } => {
                    let list = if archived {
                        json!({ "@type": "chatListArchive" })
                    } else {
                        json!({ "@type": "chatListMain" })
                    };
                    send_raw(&json!({ "@type": "loadChats", "chat_list": list, "limit": limit }));
                }
                TdCommand::SearchChatVideos { chat_id, from_message_id, limit } => {
                    // Video-only filtering including video documents (MKV/MP4/AVI sent as files).
                    send_raw(&json!({
                        "@type": "searchChatMessages",
                        "chat_id": chat_id,
                        "query": "",
                        "from_message_id": from_message_id,
                        "offset": 0,
                        "limit": limit,
                        "filter": { "@type": "searchMessagesFilterVideo" }
                    }));
                    send_raw(&json!({
                        "@type": "searchChatMessages",
                        "chat_id": chat_id,
                        "query": "",
                        "from_message_id": from_message_id,
                        "offset": 0,
                        "limit": limit,
                        "filter": { "@type": "searchMessagesFilterDocument" }
                    }));
                }
                TdCommand::DownloadFile { file_id, priority, offset, limit, synchronous } => {
                    send_raw(&json!({
                        "@type": "downloadFile",
                        "file_id": file_id,
                        "priority": priority,
                        "offset": offset as i64,
                        "limit": limit as i64,
                        "synchronous": synchronous
                    }));
                }
                TdCommand::CancelDownload { file_id, only_if_pending } => {
                    send_raw(&json!({
                        "@type": "cancelDownloadFile",
                        "file_id": file_id,
                        "only_if_pending": only_if_pending
                    }));
                }
                TdCommand::DeleteFile { file_id } => {
                    send_raw(&json!({ "@type": "deleteFile", "file_id": file_id }));
                }
                TdCommand::GetFile { file_id } => {
                    send_raw(&json!({ "@type": "getFile", "file_id": file_id }));
                }
                TdCommand::SetNetworkOnline(online) => {
                    let net_type = if online {
                        json!({ "@type": "networkTypeWiFi" })
                    } else {
                        json!({ "@type": "networkTypeNone" })
                    };
                    send_raw(&json!({ "@type": "setNetworkType", "type": net_type }));
                }
                TdCommand::Shutdown => {
                    send_raw(&json!({ "@type": "close" }));
                    running.store(false, Ordering::SeqCst);
                    break;
                }
            }
        }

        // Wait up to 250ms for next TDLib update (0% CPU when idle).
        let ptr = unsafe { td_receive(0.25) };
        if ptr.is_null() {
            continue;
        }
        let Ok(raw) = (unsafe { CStr::from_ptr(ptr) }).to_str() else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        let ty = val.get("@type").and_then(Value::as_str).unwrap_or("");
        match ty {
            "updateAuthorizationState" => {
                if let Some(st) = val.get("authorization_state") {
                    handle_auth_state(
                        st,
                        &send_raw,
                        &evt_tx,
                        &files,
                        &db_dir,
                        &files_dir,
                        api_id,
                        &api_hash,
                        &device_model,
                        &system_version,
                        &current_phone,
                    );
                }
            }
            "updateFile" => {
                if let Some(f) = val.get("file").and_then(parse_file_progress) {
                    if let Ok(mut map) = files.lock() {
                        map.insert(f.file_id, f.clone());
                    }
                    let _ = evt_tx.try_send(TdEvent::FileUpdate(f));
                }
            }
            "file" => {
                if let Some(f) = parse_file_progress(&val) {
                    if let Ok(mut map) = files.lock() {
                        map.insert(f.file_id, f.clone());
                    }
                    let _ = evt_tx.try_send(TdEvent::FileUpdate(f));
                }
            }
            "updateNewChat" => {
                if let Some(chat) = val.get("chat").and_then(parse_chat) {
                    let _ = evt_tx.try_send(TdEvent::ChatUpdated(chat));
                }
            }
            "foundChatMessages" | "messages" => {
                if let Some(arr) = val.get("messages").and_then(Value::as_array) {
                    let mut by_chat: HashMap<i64, Vec<VideoMessage>> = HashMap::new();
                    for msg in arr {
                        if let Some(vm) = parse_video_message(msg) {
                            by_chat.entry(vm.chat_id).or_default().push(vm);
                        }
                    }
                    for (chat_id, items) in by_chat {
                        if !items.is_empty() {
                            let _ = evt_tx.try_send(TdEvent::VideosBatch { chat_id, items });
                        }
                    }
                }
            }
            "updateConnectionState" => {
                let state = val
                    .pointer("/state/@type")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let (online, label) = match state {
                    "connectionStateReady" => (true, "Online"),
                    "connectionStateConnecting" => (false, "Connecting..."),
                    "connectionStateConnectingToProxy" => (false, "Connecting proxy..."),
                    "connectionStateUpdating" => (true, "Updating..."),
                    _ => (false, "Waiting for network"),
                };
                let _ = evt_tx.try_send(TdEvent::ConnectionState {
                    online,
                    label: label.to_string(),
                });
            }
            "error" => {
                let msg = val
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("Unknown TDLib error");
                let _ = evt_tx.try_send(TdEvent::Notice(msg.to_string()));
            }
            _ => {}
        }
    }
}

#[cfg(target_os = "android")]
fn td_execute_json(v: &Value) {
    if let Ok(c) = CString::new(v.to_string()) {
        unsafe {
            let _ = td_execute(c.as_ptr());
        }
    }
}

#[cfg(target_os = "android")]
#[allow(clippy::too_many_arguments)]
fn handle_auth_state(
    st: &Value,
    send_raw: &dyn Fn(&Value),
    evt_tx: &Sender<TdEvent>,
    _files: &FileWaiterMap,
    db_dir: &str,
    files_dir: &str,
    api_id: i32,
    api_hash: &str,
    device_model: &str,
    system_version: &str,
    current_phone: &str,
) {
    let ty = st.get("@type").and_then(Value::as_str).unwrap_or("");
    match ty {
        "authorizationStateWaitTdlibParameters" => {
            if api_id <= 0 || api_hash.trim().is_empty() {
                let _ = evt_tx.send(TdEvent::Auth(AuthState::MissingCredentials));
                return;
            }
            send_raw(&json!({
                "@type": "setTdlibParameters",
                "use_test_dc": false,
                "database_directory": db_dir,
                "files_directory": files_dir,
                "database_encryption_key": "",
                "use_file_database": true,
                "use_chat_info_database": true,
                "use_message_database": false,
                "use_secret_chats": false,
                "api_id": api_id,
                "api_hash": api_hash,
                "system_language_code": "en",
                "device_model": device_model,
                "system_version": system_version,
                "application_version": "1.29.12-rust"
            }));
        }
        "authorizationStateWaitPhoneNumber" => {
            // TV-first: automatically request QR code login (phone remains available as fallback).
            let _ = evt_tx.send(TdEvent::Auth(AuthState::WaitPhoneNumber));
            send_raw(&json!({ "@type": "requestQrCodeAuthentication" }));
        }
        "authorizationStateWaitOtherDeviceConfirmation" => {
            let link = st.get("link").and_then(Value::as_str).unwrap_or("").to_string();
            let _ = evt_tx.send(TdEvent::Auth(AuthState::WaitQrCode(link)));
        }
        "authorizationStateWaitCode" => {
            let _ = evt_tx.send(TdEvent::Auth(AuthState::WaitCode {
                phone: current_phone.to_string(),
            }));
        }
        "authorizationStateWaitPassword" => {
            let hint = st
                .get("password_hint")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let _ = evt_tx.send(TdEvent::Auth(AuthState::WaitPassword { hint }));
        }
        "authorizationStateReady" => {
            let _ = evt_tx.send(TdEvent::Auth(AuthState::Ready {
                user_name: "Telegram".to_string(),
            }));
            send_raw(&json!({ "@type": "loadChats", "chat_list": { "@type": "chatListMain" }, "limit": 60 }));
        }
        "authorizationStateLoggingOut" => {
            let _ = evt_tx.send(TdEvent::Auth(AuthState::LoggingOut));
        }
        "authorizationStateClosed" => {
            let _ = evt_tx.send(TdEvent::Auth(AuthState::Closed));
        }
        _ => {}
    }
}

pub fn parse_file_progress(v: &Value) -> Option<FileProgress> {
    let file_id = v.get("id")?.as_i64()? as i32;
    let size = v
        .get("size")
        .and_then(Value::as_i64)
        .filter(|&s| s > 0)
        .or_else(|| v.get("expected_size").and_then(Value::as_i64))
        .unwrap_or(0)
        .max(0) as u64;
    let local = v.get("local")?;
    Some(FileProgress {
        file_id,
        size,
        download_offset: local.get("download_offset").and_then(Value::as_i64).unwrap_or(0).max(0) as u64,
        downloaded_prefix_size: local
            .get("downloaded_prefix_size")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .max(0) as u64,
        downloaded_size: local
            .get("downloaded_size")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .max(0) as u64,
        downloading_active: local
            .get("is_downloading_active")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        completed: local
            .get("is_downloading_completed")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        local_path: local
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
    })
}

pub fn parse_chat(v: &Value) -> Option<ChatSummary> {
    let id = v.get("id")?.as_i64()?;
    let title = v.get("title").and_then(Value::as_str).unwrap_or("Chat").to_string();
    let ty = v.pointer("/type/@type").and_then(Value::as_str).unwrap_or("");
    let chat_type = match ty {
        "chatTypeSupergroup" => {
            if v.pointer("/type/is_channel").and_then(Value::as_bool).unwrap_or(false) {
                ChatKind::Channel
            } else {
                ChatKind::Supergroup
            }
        }
        "chatTypeBasicGroup" => ChatKind::Group,
        _ => ChatKind::Private,
    };
    let photo_file_id = v.pointer("/photo/small/id").and_then(Value::as_i64).map(|x| x as i32);
    let unread_count = v.get("unread_count").and_then(Value::as_i64).unwrap_or(0) as i32;
    let last_activity_ts = v
        .pointer("/last_message/date")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let mut is_archived = false;
    let mut is_pinned = false;
    let mut folder_ids = Vec::new();
    if let Some(positions) = v.get("positions").and_then(Value::as_array) {
        for p in positions {
            let list_ty = p.pointer("/list/@type").and_then(Value::as_str).unwrap_or("");
            if list_ty == "chatListArchive" {
                is_archived = true;
            } else if list_ty == "chatListFolder" {
                if let Some(fid) = p.pointer("/list/chat_folder_id").and_then(Value::as_i64) {
                    folder_ids.push(fid as i32);
                }
            }
            if p.get("is_pinned").and_then(Value::as_bool).unwrap_or(false) {
                is_pinned = true;
            }
        }
    }

    Some(ChatSummary {
        id,
        title,
        chat_type,
        photo_file_id,
        unread_count,
        is_archived,
        is_pinned,
        folder_ids,
        last_activity_ts,
        video_count: 0,
        has_videos: true,
    })
}

/// Strictly video-only message extractor (never exposes text messages, audio, or voice notes).
/// Includes video documents (`.mkv`, `.mp4`, `.avi`, `.ts`, `.webm`) and uncompressed archives (`.zip`, `.rar`).
pub fn parse_video_message(msg: &Value) -> Option<VideoMessage> {
    let chat_id = msg.get("chat_id")?.as_i64()?;
    let message_id = msg.get("id")?.as_i64()?;
    let timestamp = msg.get("date").and_then(Value::as_i64).unwrap_or(0);
    let content = msg.get("content")?;
    let cty = content.get("@type").and_then(Value::as_str)?;
    let caption = content
        .pointer("/caption/text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    match cty {
        "messageVideo" => {
            let vid = content.get("video")?;
            let f = vid.get("video")?;
            let file_id = f.get("id")?.as_i64()? as i32;
            let size_bytes = f
                .get("size")
                .and_then(Value::as_i64)
                .or_else(|| f.get("expected_size").and_then(Value::as_i64))
                .unwrap_or(0)
                .max(0) as u64;
            let file_name = vid
                .get("file_name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("video.mp4")
                .to_string();
            let thumbnail_file_id = vid
                .pointer("/thumbnail/file/id")
                .and_then(Value::as_i64)
                .map(|x| x as i32);
            Some(VideoMessage {
                chat_id,
                message_id,
                file_id,
                thumbnail_file_id,
                file_name,
                caption,
                mime_type: vid.get("mime_type").and_then(Value::as_str).unwrap_or("video/mp4").to_string(),
                width: vid.get("width").and_then(Value::as_i64).unwrap_or(0) as i32,
                height: vid.get("height").and_then(Value::as_i64).unwrap_or(0) as i32,
                duration_sec: vid.get("duration").and_then(Value::as_i64).unwrap_or(0).max(0) as u32,
                size_bytes,
                timestamp,
                is_document: false,
                is_archive: false,
            })
        }
        "messageDocument" => {
            let doc = content.get("document")?;
            let file_name = doc.get("file_name").and_then(Value::as_str).unwrap_or("");
            let mime = doc.get("mime_type").and_then(Value::as_str).unwrap_or("");
            let is_archive = is_archive_name(file_name);
            let is_video = mime.starts_with("video/") || is_video_extension(file_name);
            if !is_video && !is_archive {
                return None;
            }
            let f = doc.get("document")?;
            let file_id = f.get("id")?.as_i64()? as i32;
            let size_bytes = f
                .get("size")
                .and_then(Value::as_i64)
                .or_else(|| f.get("expected_size").and_then(Value::as_i64))
                .unwrap_or(0)
                .max(0) as u64;
            let thumbnail_file_id = doc
                .pointer("/thumbnail/file/id")
                .and_then(Value::as_i64)
                .map(|x| x as i32);
            Some(VideoMessage {
                chat_id,
                message_id,
                file_id,
                thumbnail_file_id,
                file_name: file_name.to_string(),
                caption,
                mime_type: mime.to_string(),
                width: 0,
                height: 0,
                duration_sec: 0,
                size_bytes,
                timestamp,
                is_document: true,
                is_archive,
            })
        }
        _ => None,
    }
}

pub fn is_video_extension(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        ".mkv", ".mp4", ".m4v", ".avi", ".mov", ".ts", ".m2ts", ".webm", ".wmv", ".flv", ".mpg",
        ".mpeg", ".vob", ".ogv", ".3gp",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext))
}

pub fn is_archive_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".zip")
        || lower.ends_with(".rar")
        || lower.ends_with(".zip.001")
        || lower.ends_with(".rar.001")
        || lower.ends_with(".part1.rar")
}
