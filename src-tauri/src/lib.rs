use local_ip_address::list_afinet_netifas;
use qrcode::render::svg;
use qrcode::{EcLevel, QrCode};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use tiny_http::{Header, Method, Response, Server};

#[derive(Clone, Serialize)]
struct SharedFile {
    id: usize,
    name: String,
    path: String,
    size: u64,
}

#[derive(Clone, Serialize)]
struct ReceivedFile {
    name: String,
    path: String,
    size: u64,
}

#[derive(Clone, Serialize)]
struct DropInfo {
    url: String,
    qr_svg: String,
    ips: Vec<String>,
    current_ip: String,
    port: u16,
    token: String,
    save_dir: String,
    lang: String,
    phone_connected: bool,
    last_text: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct SharedConfig {
    language: String,
}

struct DropState {
    ips: Vec<String>,
    ip_idx: usize,
    port: u16,
    token: String,
    save_dir: PathBuf,
    shared_files: Vec<SharedFile>,
    received_files: Vec<ReceivedFile>,
    next_id: usize,
    failed_auth: HashMap<String, (u8, Option<Instant>)>,
    last_ping: Option<Instant>,
    last_text: Option<String>,
}

impl DropState {
    fn current_ip(&self) -> String {
        self.ips
            .get(self.ip_idx)
            .cloned()
            .unwrap_or_else(|| "127.0.0.1".to_string())
    }

    fn current_url(&self) -> String {
        format!("http://{}:{}/?t={}", self.current_ip(), self.port, self.token)
    }

    fn build_qr(&self) -> String {
        let url = self.current_url();
        let code = QrCode::with_error_correction_level(url.as_bytes(), EcLevel::M)
            .unwrap_or_else(|_| QrCode::new(url.as_bytes()).unwrap());
        code.render::<svg::Color>()
            .min_dimensions(200, 200)
            .quiet_zone(true)
            .dark_color(svg::Color("#121419"))
            .light_color(svg::Color("#E5E7EB"))
            .build()
    }
}

fn detect_lan_ips() -> Vec<String> {
    let mut primary = Vec::new();
    let mut secondary = Vec::new();

    if let Ok(ifaces) = list_afinet_netifas() {
        for (name, ip) in ifaces {
            if let IpAddr::V4(v4) = ip {
                if v4.is_loopback() || v4.is_link_local() {
                    continue;
                }
                let lower = name.to_lowercase();
                let is_virtual = [
                    "virtual", "vmware", "vbox", "wsl", "hyper-v", "vethernet",
                    "radmin", "hamachi", "zerotier", "tailscale", "wireguard", "tun", "tap",
                ]
                .iter()
                .any(|k| lower.contains(k));

                let ip_str = v4.to_string();
                if !is_virtual && (ip_str.starts_with("192.168.") || ip_str.starts_with("10.")) {
                    if !primary.contains(&ip_str) {
                        primary.push(ip_str);
                    }
                } else if !secondary.contains(&ip_str) {
                    secondary.push(ip_str);
                }
            }
        }
    }

    primary.extend(secondary);
    if primary.is_empty() {
        primary.push("127.0.0.1".to_string());
    }
    primary
}

fn suite_shared_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("C:\\"))
        .join("Bento")
        .join("_shared")
}

fn ensure_bento_drop_layout() {
    let base = dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("C:\\"))
        .join("Bento");
    let shared = base.join("_shared");
    let mod_dir = base.join("bento-drop");
    let _ = fs::create_dir_all(&shared);
    let _ = fs::create_dir_all(&mod_dir);

    let exe_str = std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let manifest = serde_json::json!({
        "id": "bento-drop",
        "name": "Bento Drop",
        "version": env!("CARGO_PKG_VERSION"),
        "author": "OwenPers",
        "description": "Local Wi-Fi file transfer between PC and phone via QR code",
        "exe_path": exe_str,
        "supports_hub": true
    });
    let _ = fs::write(
        mod_dir.join("manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap_or_default(),
    );
}

fn load_lang() -> String {
    let cfg_path = suite_shared_dir().join("settings.json");
    if let Ok(raw) = fs::read_to_string(cfg_path) {
        if let Ok(cfg) = serde_json::from_str::<SharedConfig>(&raw) {
            if cfg.language.eq_ignore_ascii_case("ru") {
                return "ru".to_string();
            }
        }
    }
    "en".to_string()
}

fn save_lang(lang: &str) {
    let shared = suite_shared_dir();
    let _ = fs::create_dir_all(&shared);
    let cfg = SharedConfig {
        language: if lang.eq_ignore_ascii_case("ru") {
            "ru".to_string()
        } else {
            "en".to_string()
        },
    };
    if let Ok(json) = serde_json::to_string_pretty(&cfg) {
        let _ = fs::write(shared.join("settings.json"), json);
    }
}

fn extract_query_param(url: &str, key: &str) -> Option<String> {
    let query = url.split('?').nth(1)?;
    for pair in query.split('&') {
        let mut kv = pair.splitn(2, '=');
        if kv.next() == Some(key) {
            return kv.next().map(urlencoding_decode);
        }
    }
    None
}

fn mobile_html(token: &str, lang: &str) -> String {
    let is_ru = lang == "ru";
    let (sub_txt, btn_txt, shelf_txt, empty_txt, loading_txt, sending_txt, done_txt) = if is_ru {
        (
            "Прямой обмен по Wi-Fi без сжатия",
            "Отправить файлы на ПК",
            "Доступно с ПК",
            "Пока нет файлов с ПК",
            "Загрузка списка...",
            "Отправка",
            "Отправлено на ПК",
        )
    } else {
        (
            "Direct lossless Wi-Fi transfer",
            "Send Files to PC",
            "Available from PC",
            "No files shared from PC yet",
            "Loading...",
            "Sending",
            "Sent to PC",
        )
    };

    format!(
        r#"<!doctype html>
<html lang="{lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no">
<title>Bento Drop</title>
<style>
  * {{ box-sizing: border-box; margin: 0; padding: 0; font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Inter, sans-serif; -webkit-tap-highlight-color: transparent; }}
  body {{ background: #16181E; color: #F3F4F6; min-height: 100dvh; padding: 16px; display: flex; justify-content: center; }}
  .wrap {{ width: 100%; max-width: 440px; display: flex; flex-direction: column; gap: 14px; }}
  .header {{ display: flex; align-items: center; justify-content: space-between; padding: 4px 2px; }}
  .brand {{ display: flex; align-items: center; gap: 9px; font-size: 17px; font-weight: 700; letter-spacing: -0.2px; }}
  .dot {{ width: 9px; height: 9px; border-radius: 50%; background: #73DACA; box-shadow: 0 0 10px rgba(115, 218, 202, 0.55); }}
  .pin-tag {{ font-size: 11px; font-weight: 600; color: #7AA2F7; background: rgba(122, 162, 247, 0.12); border: 1px solid rgba(122, 162, 247, 0.25); padding: 4px 9px; border-radius: 99px; letter-spacing: 0.4px; }}
  .card {{ background: #1E212A; border: 1px solid rgba(255,255,255,0.08); border-radius: 16px; padding: 18px; }}
  .sub {{ font-size: 13px; color: #8E95A5; margin-bottom: 14px; }}
  .drop-area {{ display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 10px; background: rgba(122, 162, 247, 0.08); border: 1.5px dashed rgba(122, 162, 247, 0.45); border-radius: 14px; padding: 22px 16px; cursor: pointer; transition: transform 0.12s ease, background 0.15s ease; }}
  .drop-area:active {{ transform: scale(0.985); background: rgba(122, 162, 247, 0.15); }}
  .plus-circle {{ width: 42px; height: 42px; border-radius: 12px; background: #7AA2F7; color: #12141A; display: flex; align-items: center; justify-content: center; font-size: 24px; font-weight: 700; }}
  .upload-label {{ font-size: 15px; font-weight: 700; color: #F3F4F6; }}
  .progress-box {{ margin-top: 14px; display: none; }}
  .progress-meta {{ display: flex; justify-content: space-between; font-size: 12px; color: #9CA3AF; margin-bottom: 6px; }}
  .progress-meta span:first-child {{ white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 78%; }}
  .bar-wrap {{ width: 100%; height: 7px; background: #14161C; border-radius: 99px; overflow: hidden; }}
  .bar-fill {{ height: 100%; width: 0%; background: linear-gradient(90deg, #7AA2F7, #73DACA); border-radius: 99px; transition: width 0.12s linear; }}
  .status {{ margin-top: 10px; font-size: 13px; font-weight: 600; color: #73DACA; text-align: center; min-height: 18px; }}
  .sec-head {{ display: flex; align-items: center; justify-content: space-between; margin-bottom: 12px; }}
  .sec-title {{ font-size: 13px; font-weight: 600; color: #8E95A5; }}
  .count-pill {{ font-size: 11px; font-weight: 600; color: #8E95A5; background: #16181E; padding: 2px 8px; border-radius: 99px; border: 1px solid rgba(255,255,255,0.06); }}
  .file-row {{ display: flex; align-items: center; justify-content: space-between; background: #16181E; border: 1px solid rgba(255,255,255,0.07); border-radius: 13px; padding: 12px 14px; text-decoration: none; color: inherit; margin-bottom: 8px; transition: border-color 0.15s ease, transform 0.1s ease; }}
  .file-row:last-child {{ margin-bottom: 0; }}
  .file-row:active {{ transform: scale(0.99); border-color: rgba(122, 162, 247, 0.45); }}
  .f-info {{ overflow: hidden; padding-right: 12px; }}
  .f-name {{ font-size: 14px; font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }}
  .f-size {{ font-size: 12px; color: #8E95A5; margin-top: 3px; }}
  .dl-btn {{ background: rgba(122,162,247,0.16); color: #7AA2F7; width: 34px; height: 34px; border-radius: 10px; display: flex; align-items: center; justify-content: center; font-size: 16px; font-weight: 700; flex-shrink: 0; }}
  .empty {{ font-size: 13px; color: #6B7280; text-align: center; padding: 18px 0; background: #16181E; border-radius: 12px; border: 1px solid rgba(255,255,255,0.04); }}
</style>
</head>
<body>
<div class="wrap">
  <div class="header">
    <div class="brand"><span class="dot"></span> Bento Drop</div>
    <span class="pin-tag">PIN • {token}</span>
  </div>
  <div class="card">
    <div class="sub">{sub_txt}</div>
    <label class="drop-area">
      <div class="plus-circle">+</div>
      <div class="upload-label">{btn_txt}</div>
      <input type="file" id="picker" multiple style="display:none">
    </label>
    <div class="progress-box" id="prog-box">
      <div class="progress-meta">
        <span id="prog-name">{sending_txt}...</span>
        <span id="prog-pct">0%</span>
      </div>
      <div class="bar-wrap"><div class="bar-fill" id="bar-fill"></div></div>
    </div>
    <div class="status" id="st"></div>
  </div>
  <div class="card">
    <div class="sec-head">
      <span class="sec-title">{shelf_txt}</span>
      <span class="count-pill" id="f-count">0</span>
    </div>
    <div id="pc-files"><div class="empty">{loading_txt}</div></div>
    <a id="dl-all-btn" href="/download-all?t={token}" download="Bento_Drop_Files.zip" style="display:none; margin-top:10px; text-align:center; background:rgba(122,162,247,0.14); border:1px solid rgba(122,162,247,0.35); color:#7AA2F7; padding:10px; border-radius:11px; font-size:13px; font-weight:600; text-decoration:none;">↓ ZIP</a>
  </div>
  <div class="card">
    <div class="sec-head">
      <span class="sec-title">Text / Link → PC</span>
    </div>
    <form id="txt-form" style="display:flex; gap:8px;">
      <input id="txt-input" type="text" maxlength="32768" placeholder="https://..." style="flex:1; background:#16181E; border:1px solid rgba(255,255,255,0.08); border-radius:10px; padding:10px 12px; color:#F3F4F6; font-size:13px; outline:none;">
      <button type="submit" id="txt-send" style="background:#7AA2F7; color:#12141A; border:none; border-radius:10px; padding:0 14px; font-size:13px; font-weight:700; cursor:pointer;">→</button>
    </form>
  </div>
</div>
<script>
const TOKEN = "{token}";
const TXT_EMPTY = "{empty_txt}";
const TXT_DONE = "{done_txt}";
const picker = document.getElementById('picker');
const st = document.getElementById('st');
const progBox = document.getElementById('prog-box');
const progName = document.getElementById('prog-name');
const progPct = document.getElementById('prog-pct');
const barFill = document.getElementById('bar-fill');
const pcFiles = document.getElementById('pc-files');
const fCount = document.getElementById('f-count');

function fmtSize(bytes) {{
  if (bytes < 1024) return bytes + ' B';
  if (bytes < 1024 * 1024) return (bytes / 1024).toFixed(1) + ' KB';
  if (bytes < 1024 * 1024 * 1024) return (bytes / (1024 * 1024)).toFixed(1) + ' MB';
  return (bytes / (1024 * 1024 * 1024)).toFixed(2) + ' GB';
}}

function sendFile(file, idx, total) {{
  return new Promise((resolve) => {{
    const xhr = new XMLHttpRequest();
    xhr.open('POST', `/upload?t=${{TOKEN}}&name=${{encodeURIComponent(file.name)}}`);
    xhr.upload.onprogress = (e) => {{
      if (e.lengthComputable) {{
        const pct = Math.round((e.loaded / e.total) * 100);
        barFill.style.width = pct + '%';
        progName.textContent = `(${{idx}}/${{total}}) ${{file.name}}`;
        progPct.textContent = pct + '%';
      }}
    }};
    xhr.onload = () => resolve(xhr.status === 200);
    xhr.onerror = () => resolve(false);
    xhr.send(file);
  }});
}}

picker.addEventListener('change', async () => {{
  const files = Array.from(picker.files || []);
  if (!files.length) return;
  st.textContent = '';
  progBox.style.display = 'block';
  barFill.style.width = '0%';
  let okCount = 0;
  for (let i = 0; i < files.length; i++) {{
    const ok = await sendFile(files[i], i + 1, files.length);
    if (ok) okCount++;
  }}
  progBox.style.display = 'none';
  st.textContent = `✓ ${{TXT_DONE}}: ${{okCount}}/${{files.length}}`;
  picker.value = '';
}});

async function refreshList() {{
  try {{
    const res = await fetch(`/api/files?t=${{TOKEN}}`);
    if (!res.ok) return;
    const list = await res.json();
    fCount.textContent = list.length;
    if (!list.length) {{
      pcFiles.innerHTML = `<div class="empty">${{TXT_EMPTY}}</div>`;
      return;
    }}
    pcFiles.innerHTML = list.map(f => {{
      return `<a class="file-row" href="/download/${{f.id}}?t=${{TOKEN}}" download="${{f.name}}">
        <div class="f-info">
          <div class="f-name">${{f.name}}</div>
          <div class="f-size">${{fmtSize(f.size)}}</div>
        </div>
        <span class="dl-btn">↓</span>
      </a>`;
    }}).join('');
  }} catch (_) {{}}
}}

const txtInput = document.getElementById('txt-input');
const txtSend = document.getElementById('txt-send');
if (txtSend && txtInput) {{
  txtSend.addEventListener('click', async () => {{
    const val = txtInput.value.trim();
    if (!val) return;
    const res = await fetch(`/api/text?t=${{TOKEN}}`, {{ method: 'POST', body: val }});
    if (res.ok) {{
      txtInput.value = '';
      st.textContent = `✓ ${{TXT_DONE}}`;
    }}
  }});
}}

refreshList();
setInterval(refreshList, 2000);
</script>
</body>
</html>"#
    )
}

fn handle_client(app: AppHandle, state: Arc<Mutex<DropState>>, mut request: tiny_http::Request) {
    let url_str = request.url().to_string();
    let method = request.method().clone();
    let client_ip = request
        .remote_addr()
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|| "unknown".to_string());

    let expected_token = {
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((fails, blocked_until)) = st.failed_auth.get(&client_ip).cloned() {
            if let Some(until) = blocked_until {
                if Instant::now() < until {
                    let _ = request.respond(
                        Response::from_string("Too many invalid PIN attempts. Try again in 60s.")
                            .with_status_code(429),
                    );
                    return;
                } else {
                    st.failed_auth.remove(&client_ip);
                }
            } else if fails >= 5 {
                st.failed_auth.insert(client_ip.clone(), (fails, Some(Instant::now() + Duration::from_secs(60))));
                let _ = request.respond(
                    Response::from_string("Too many invalid PIN attempts. Try again in 60s.")
                        .with_status_code(429),
                );
                return;
            }
        }
        st.token.clone()
    };

    let req_token = extract_query_param(&url_str, "t").unwrap_or_default();
    if req_token != expected_token {
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        let entry = st.failed_auth.entry(client_ip).or_insert((0, None));
        entry.0 = entry.0.saturating_add(1);
        if entry.0 >= 5 {
            entry.1 = Some(Instant::now() + Duration::from_secs(60));
        }
        let _ = request.respond(Response::from_string("Unauthorized: scan QR code").with_status_code(401));
        return;
    } else {
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        st.failed_auth.remove(&client_ip);
    }

    let path_only = url_str.split('?').next().unwrap_or("/");
    if method == Method::Get && path_only == "/" {
        let lang = load_lang();
        let html = mobile_html(&expected_token, &lang);
        let header = Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]).unwrap();
        let _ = request.respond(Response::from_string(html).with_header(header));
    } else if method == Method::Get && path_only == "/api/files" {
        let json = {
            let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
            st.last_ping = Some(Instant::now());
            serde_json::to_string(&st.shared_files).unwrap_or_else(|_| "[]".to_string())
        };
        let header = Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
        let _ = request.respond(Response::from_string(json).with_header(header));
    } else if method == Method::Post && path_only == "/api/text" {
        let mut body = String::new();
        if std::io::Read::read_to_string(request.as_reader(), &mut body).is_ok() {
            let trimmed = body.trim().to_string();
            if !trimmed.is_empty() && trimmed.len() <= 32768 {
                {
                    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                    st.last_text = Some(trimmed.clone());
                }
                // Копируем в буфер обмена Windows через скрытый clip.exe (UTF-16LE)
                if let Ok(mut child) = Command::new("cmd")
                    .args(["/C", "clip"])
                    .creation_flags(0x08000000)
                    .stdin(Stdio::piped())
                    .spawn()
                {
                    if let Some(mut stdin) = child.stdin.take() {
                        let _ = stdin.write_all(trimmed.as_bytes());
                    }
                    let _ = child.wait();
                }
                let _ = app.emit("text-received", trimmed);
                let _ = request.respond(Response::from_string("OK"));
                return;
            }
        }
        let _ = request.respond(Response::from_string("Bad text").with_status_code(400));
    } else if method == Method::Get && path_only == "/download-all" {
        let files_snapshot = { state.lock().unwrap_or_else(|e| e.into_inner()).shared_files.clone() };
        let total_bundle_size: u64 = files_snapshot.iter().map(|f| f.size).sum();
        if total_bundle_size > 2 * 1024 * 1024 * 1024 {
            let _ = request.respond(Response::from_string("Bundle exceeds 2 GB limit").with_status_code(413));
            return;
        }
        if files_snapshot.is_empty() {
            let _ = request.respond(Response::from_string("No files").with_status_code(404));
            return;
        }
        let tmp_zip = std::env::temp_dir().join(format!(
            "bento_drop_bundle_{}.zip",
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis()
        ));
        let built = (|| -> std::io::Result<()> {
            let zf = File::create(&tmp_zip)?;
            let mut zw = ZipWriter::new(zf);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            let mut used_names = std::collections::HashSet::new();
            for item in &files_snapshot {
                if let Ok(mut src) = File::open(&item.path) {
                    let mut entry_name = item.name.clone();
                    let mut n = 2usize;
                    while !used_names.insert(entry_name.clone()) {
                        entry_name = format!("{}_{}", n, item.name);
                        n += 1;
                    }
                    zw.start_file(entry_name, opts)?;
                    std::io::copy(&mut src, &mut zw)?;
                }
            }
            zw.finish()?;
            Ok(())
        })();

        if built.is_ok() {
            if let Ok(zf) = File::open(&tmp_zip) {
                let disp = Header::from_bytes(&b"Content-Disposition"[..], &b"attachment; filename=\"Bento_Drop_Files.zip\""[..]).unwrap();
                let ctype = Header::from_bytes(&b"Content-Type"[..], &b"application/zip"[..]).unwrap();
                let _ = request.respond(Response::from_file(zf).with_header(disp).with_header(ctype));
                let _ = fs::remove_file(&tmp_zip);
                return;
            }
        }
        let _ = fs::remove_file(&tmp_zip);
        let _ = request.respond(Response::from_string("ZIP failed").with_status_code(500));
    } else if method == Method::Post && path_only == "/upload" {
        let decoded = extract_query_param(&url_str, "name").unwrap_or_else(|| "file.bin".to_string());
        let mut safe_name = PathBuf::from(&decoded)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "uploaded_file".to_string());

        // Защита от случайного сохранения исполняемых скриптов с телефона
        let lower_name = safe_name.to_lowercase();
        let dangerous_exts = [".bat", ".cmd", ".ps1", ".vbs", ".scr", ".pif", ".hta"];
        if dangerous_exts.iter().any(|ext| lower_name.ends_with(ext)) {
            safe_name.push_str(".txt");
        }

        let save_dir = { state.lock().unwrap_or_else(|e| e.into_inner()).save_dir.clone() };
        let _ = fs::create_dir_all(&save_dir);
        let mut dest = save_dir.join(&safe_name);
        let mut idx = 2usize;
        while dest.exists() {
            let stem = PathBuf::from(&safe_name)
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let ext = PathBuf::from(&safe_name)
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy()))
                .unwrap_or_default();
            dest = save_dir.join(format!("{}_{}{}", stem, idx, ext));
            idx += 1;
        }

        // Атомарная запись через временный .bentopart (защита от гонки с Bento Cleaner)
        let part_path = dest.with_extension(
            dest.extension()
                .map(|e| format!("{}.bentopart", e.to_string_lossy()))
                .unwrap_or_else(|| "bentopart".to_string()),
        );

        let mut ok = false;
        let mut written = 0u64;
        if let Ok(mut file) = File::create(&part_path) {
            let reader = request.as_reader();
            let mut buf = [0u8; 65536];
            ok = true;
            loop {
                match std::io::Read::read(reader, &mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if file.write_all(&buf[..n]).is_err() {
                            ok = false;
                            break;
                        }
                        written += n as u64;
                        if written > 10 * 1024 * 1024 * 1024 { ok = false; break; }
                    }
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            let _ = file.flush();
        }

        if ok && fs::rename(&part_path, &dest).is_ok() {
            let rec = ReceivedFile {
                name: dest.file_name().unwrap_or_default().to_string_lossy().to_string(),
                path: dest.to_string_lossy().to_string(),
                size: written,
            };
            {
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                st.received_files.insert(0, rec.clone());
                st.received_files.truncate(20);
            }
            let _ = app.emit("file-received", rec);
            let _ = request.respond(Response::from_string("OK"));
        } else {
            let _ = fs::remove_file(&part_path);
            let _ = fs::remove_file(&dest);
            let _ = request.respond(Response::from_string("ERR").with_status_code(500));
        }
    } else if (method == Method::Get || method == Method::Head) && path_only.starts_with("/download/") {
        let id_str = path_only.trim_start_matches("/download/");
        let target = if let Ok(id) = id_str.parse::<usize>() {
            state
                .lock()
                .unwrap()
                .shared_files
                .iter()
                .find(|f| f.id == id)
                .cloned()
        } else {
            None
        };
        if let Some(item) = target {
            if let Ok(mut file) = File::open(&item.path) {
                let total_len = file.metadata().map(|m| m.len()).unwrap_or(item.size);
                let mime = if item.name.to_lowercase().ends_with(".mp4") {
                    "video/mp4"
                } else {
                    "application/octet-stream"
                };

                let ascii_name: String = item
                    .name
                    .chars()
                    .map(|c| if c.is_ascii() && c != '"' { c } else { '_' })
                    .collect();
                let encoded_name: String = item
                    .name
                    .as_bytes()
                    .iter()
                    .map(|b| format!("%{:02X}", b))
                    .collect();
                let disp = format!(
                    "attachment; filename=\"{}\"; filename*=UTF-8''{}",
                    ascii_name, encoded_name
                );

                let h_disp = Header::from_bytes(&b"Content-Disposition"[..], disp.as_bytes()).unwrap();
                let h_type = Header::from_bytes(&b"Content-Type"[..], mime.as_bytes()).unwrap();
                let h_ranges = Header::from_bytes(&b"Accept-Ranges"[..], &b"bytes"[..]).unwrap();

                if method == Method::Head {
                    let h_len = Header::from_bytes(&b"Content-Length"[..], total_len.to_string().as_bytes()).unwrap();
                    let _ = request.respond(
                        Response::empty(200)
                            .with_header(h_disp)
                            .with_header(h_type)
                            .with_header(h_ranges)
                            .with_header(h_len),
                    );
                    return;
                }

                let range_hdr = request
                    .headers()
                    .iter()
                    .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case("Range"))
                    .map(|h| h.value.as_str().to_string());

                if let Some(r_val) = range_hdr {
                    if let Some(spec) = r_val.strip_prefix("bytes=") {
                        let mut parts = spec.splitn(2, '-');
                        let start = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
                        let end = parts
                            .next()
                            .and_then(|s| if s.is_empty() { None } else { s.parse::<u64>().ok() })
                            .unwrap_or_else(|| total_len.saturating_sub(1))
                            .min(total_len.saturating_sub(1));

                        if start <= end && total_len > 0 && file.seek(SeekFrom::Start(start)).is_ok() {
                            let chunk_len = end - start + 1;
                            let cr = format!("bytes {}-{}/{}", start, end, total_len);
                            let h_cr = Header::from_bytes(&b"Content-Range"[..], cr.as_bytes()).unwrap();
                            let limited = file.take(chunk_len);
                            let _ = request.respond(
                                Response::new(
                                    tiny_http::StatusCode(206),
                                    vec![h_disp, h_type, h_ranges, h_cr],
                                    limited,
                                    Some(chunk_len as usize),
                                    None,
                                ),
                            );
                            return;
                        }
                    }
                }

                let _ = request.respond(
                    Response::from_file(file)
                        .with_header(h_disp)
                        .with_header(h_type)
                        .with_header(h_ranges),
                );
                return;
            }
        }
        let _ = request.respond(Response::from_string("Not found").with_status_code(404));
    } else {
        let _ = request.respond(Response::from_string("Not found").with_status_code(404));
    }
}

fn start_http_server(app: AppHandle, state: Arc<Mutex<DropState>>, server: Server) {
    let active_workers = Arc::new(AtomicUsize::new(0));
    for request in server.incoming_requests() {
        if active_workers.load(Ordering::Relaxed) >= 24 {
            let _ = request.respond(Response::from_string("Server busy").with_status_code(503));
            continue;
        }
        active_workers.fetch_add(1, Ordering::Relaxed);
        let workers_c = active_workers.clone();
        let app_c = app.clone();
        let st_c = state.clone();
        thread::spawn(move || {
            handle_client(app_c, st_c, request);
            workers_c.fetch_sub(1, Ordering::Relaxed);
        });
    }
}

fn urlencoding_decode(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

#[tauri::command]
fn get_drop_info(state: tauri::State<'_, Arc<Mutex<DropState>>>) -> DropInfo {
    let st = state.lock().unwrap_or_else(|e| e.into_inner());
    DropInfo {
        url: st.current_url(),
        qr_svg: st.build_qr(),
        ips: st.ips.clone(),
        current_ip: st.current_ip(),
        port: st.port,
        token: st.token.clone(),
        save_dir: st.save_dir.to_string_lossy().to_string(),
        lang: load_lang(),
        phone_connected: st.last_ping.map(|t| t.elapsed() < Duration::from_secs(8)).unwrap_or(false),
        last_text: st.last_text.clone(),
    }
}

#[tauri::command]
fn cycle_ip(state: tauri::State<'_, Arc<Mutex<DropState>>>) -> DropInfo {
    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
    if st.ips.len() > 1 {
        st.ip_idx = (st.ip_idx + 1) % st.ips.len();
    }
    DropInfo {
        url: st.current_url(),
        qr_svg: st.build_qr(),
        ips: st.ips.clone(),
        current_ip: st.current_ip(),
        port: st.port,
        token: st.token.clone(),
        save_dir: st.save_dir.to_string_lossy().to_string(),
        lang: load_lang(),
        phone_connected: st.last_ping.map(|t| t.elapsed() < Duration::from_secs(8)).unwrap_or(false),
        last_text: st.last_text.clone(),
    }
}

#[tauri::command]
fn set_drop_lang(app: AppHandle, lang: String) {
    save_lang(&lang);
    let _ = app.emit("language-changed", lang);
}

#[tauri::command]
async fn pick_and_share_files(
    app: AppHandle,
    state: tauri::State<'_, Arc<Mutex<DropState>>>,
) -> Result<Vec<SharedFile>, String> {
    let picked = app.dialog().file().blocking_pick_files();
    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(files) = picked {
        for fp in files {
            if let Ok(p) = fp.into_path() {
                if p.is_file() {
                    let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                    let size = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                    let id = st.next_id;
                    st.next_id += 1;
                    st.shared_files.push(SharedFile {
                        id,
                        name,
                        path: p.to_string_lossy().to_string(),
                        size,
                    });
                }
            }
        }
    }
    Ok(st.shared_files.clone())
}

#[tauri::command]
fn add_shared_files(
    state: tauri::State<'_, Arc<Mutex<DropState>>>,
    paths: Vec<String>,
) -> Vec<SharedFile> {
    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
    for raw in paths {
        let p = PathBuf::from(&raw);
        if p.is_file() {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            let size = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            let id = st.next_id;
            st.next_id += 1;
            st.shared_files.push(SharedFile {
                id,
                name,
                path: p.to_string_lossy().to_string(),
                size,
            });
        }
    }
    st.shared_files.clone()
}

#[tauri::command]
fn remove_shared_file(state: tauri::State<'_, Arc<Mutex<DropState>>>, id: usize) -> Vec<SharedFile> {
    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
    st.shared_files.retain(|f| f.id != id);
    st.shared_files.clone()
}

#[tauri::command]
fn open_save_dir(state: tauri::State<'_, Arc<Mutex<DropState>>>) {
    let dir = state.lock().unwrap_or_else(|e| e.into_inner()).save_dir.clone();
    let _ = Command::new("explorer").arg(dir).spawn();
}

#[tauri::command]
fn reveal_file(path: String) {
    let p = Path::new(&path);
    if p.exists() {
        let _ = Command::new("explorer")
            .arg(format!("/select,{}", path))
            .spawn();
    }
}

#[tauri::command]
fn show_main_win(app: AppHandle) {
    if let Some(m) = app.get_webview_window("menu") {
        let _ = m.hide();
    }
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}

#[tauri::command]
fn hide_or_quit(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
}

#[tauri::command]
fn quit_drop(app: AppHandle) {
    app.exit(0);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    ensure_bento_drop_layout();
    let ips = detect_lan_ips();
    let server = Server::http("0.0.0.0:58420").or_else(|_| Server::http("0.0.0.0:0")).expect("Failed to bind local server");
    let port = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(8080);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    let token = format!("{:04}", nanos % 10000);
    let downloads = dirs::download_dir().unwrap_or_else(|| PathBuf::from("C:\\"));
    let state = Arc::new(Mutex::new(DropState {
        ips,
        ip_idx: 0,
        port,
        token,
        save_dir: downloads,
        shared_files: Vec::new(),
        received_files: Vec::new(),
        next_id: 1,
        failed_auth: HashMap::new(),
        last_ping: None,
        last_text: None,
    }));
    let server_state = state.clone();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.show();
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec![])))
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            get_drop_info,
            cycle_ip,
            set_drop_lang,
            pick_and_share_files,
            add_shared_files,
            remove_shared_file,
            open_save_dir,
            reveal_file,
            show_main_win,
            hide_or_quit,
            quit_drop])
        .setup(move |app| {
            let hub_mode = std::env::args().any(|a| a == "--hub-mode");
            let handle = app.handle().clone();
            if !hub_mode {
                let tray_icon = app.default_window_icon().cloned().unwrap();
                let _tray = TrayIconBuilder::new()
                    .icon(tray_icon)
                    .tooltip("Bento Drop")
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button,
                            button_state: MouseButtonState::Up,
                            position,
                            ..
                        } = event
                        {
                            let app = tray.app_handle();
                            match button {
                                MouseButton::Left => {
                                    if let Some(m) = app.get_webview_window("menu") {
                                        let _ = m.hide();
                                    }
                                    if let Some(win) = app.get_webview_window("main") {
                                        if win.is_visible().unwrap_or(false) {
                                            let _ = win.hide();
                                        } else {
                                            let _ = win.show();
                                            let _ = win.unminimize();
                                            let _ = win.set_focus();
                                        }
                                    }
                                }
                                MouseButton::Right => {
                                    if let Some(menu_win) = app.get_webview_window("menu") {
                                        if menu_win.is_visible().unwrap_or(false) {
                                            let _ = menu_win.hide();
                                        } else {
                                            if let Ok(Some(monitor)) = menu_win.primary_monitor() {
                                                let scale = monitor.scale_factor();
                                                let scr_w = monitor.size().width as i32;
                                                let scr_h = monitor.size().height as i32;
                                                let w = (196.0 * scale) as i32;
                                                let h = (148.0 * scale) as i32;
                                                let x = (position.x as i32 - w / 2)
                                                    .clamp(10, scr_w - w - 10);
                                                let y = if position.y as i32 > scr_h / 2 {
                                                    (position.y as i32 - h - (10.0 * scale) as i32)
                                                        .max(10)
                                                } else {
                                                    (position.y as i32 + (10.0 * scale) as i32)
                                                        .min(scr_h - h - 10)
                                                };
                                                let _ = menu_win
                                                    .set_position(PhysicalPosition::new(x, y));
                                            }
                                            let _ = app.emit_to("menu", "refresh-menu", ());
                                            let _ = menu_win.show();
                                            let _ = menu_win.set_focus();
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    })
                    .build(app)?;
            }
            if let Some(menu_win) = app.get_webview_window("menu") {
                let m_clone = menu_win.clone();
                menu_win.on_window_event(move |event| {
                    if let WindowEvent::Focused(false) = event {
                        let _ = m_clone.hide();
                    }
                });
            }
            if let Some(main_win) = app.get_webview_window("main") {
                let win_clone = main_win.clone();
                main_win.on_window_event(move |event| {
                    if let WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = win_clone.hide();
                    }
                });
            }
            thread::spawn(move || start_http_server(handle, server_state, server));
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Bento Drop");
}
