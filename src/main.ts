import { invoke } from "@tauri-apps/api/core";
import { emitTo, listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { enable, disable, isEnabled } from "@tauri-apps/plugin-autostart";

interface DropInfo { url: string; qr_svg: string; ips: string[]; current_ip: string; port: number; token: string; save_dir: string; lang: string; phone_connected: boolean; last_text: string | null; }
interface SharedFile { id: number; name: string; path: string; size: number; }
interface ReceivedFile { name: string; path: string; size: number; }

let lang = "en";
let currentUrl = "";
let lastReceivedPath = "";
let rxCount = 0;
let phoneConnected = false;
let lastText: string | null = null;
let toastTimer = 0;

const dict: Record<string, Record<string, string>> = {
  en: { qrTitle: "QR Connect", hint: "Scan with phone camera", dropTitle: "PC → Phone Shelf", selectBtn: "+ Select", openDir: "Downloads ↗", empty: "Drag & drop files here or click + Select", waiting: "Waiting for connection · Same Wi-Fi required", received: "Received:", copied: "Link copied!", phoneOn: "Phone connected", toastMark: "Copied to clipboard", mSub: "Wi-Fi server active", mOpen: "Open menu", mAutoOn: "Autostart: On", mAutoOff: "Autostart: Off", mQuit: "Quit" },
  ru: { qrTitle: "Подключение", hint: "Наведите камеру телефона", dropTitle: "Полка ПК → Телефон", selectBtn: "+ Выбрать", openDir: "Загрузки ↗", empty: "Перетащите файлы сюда или нажмите + Выбрать", waiting: "Ожидание подключения · ПК и телефон в одной Wi-Fi сети", received: "Получено:", copied: "Ссылка скопирована!", phoneOn: "Телефон подключён", toastMark: "Скопировано в буфер", mSub: "Wi-Fi сервер активен", mOpen: "Открыть меню", mAutoOn: "Автозапуск: вкл", mAutoOff: "Автозапуск: выкл", mQuit: "Выход" },
};

const win = getCurrentWebviewWindow();
const applyTexts = () => {
  const t = dict[lang] || dict.en;
  document.querySelectorAll("[data-i18n]").forEach((el) => { const k = el.getAttribute("data-i18n")!; if (t[k]) el.textContent = t[k]; });
  const mSub = document.getElementById("m-sub"); if (mSub) mSub.textContent = t.mSub;
};

const renderPhoneStatus = () => {
  const box = document.getElementById("phone-status");
  const txt = document.getElementById("phone-txt");
  if (!box || !txt) return;
  const t = dict[lang] || dict.en;
  box.classList.toggle("connected", phoneConnected);
  txt.classList.remove("clickable");
  txt.textContent = phoneConnected ? t.phoneOn : t.waiting;
};

const flashToastMark = () => {
  const mark = document.getElementById("text-toast-mark");
  if (!mark) return;
  mark.textContent = (dict[lang] || dict.en).toastMark;
  mark.classList.remove("mark-flash");
  void mark.offsetWidth;
  mark.classList.add("mark-flash");
};

const showTextToast = (text: string) => {
  if (!text) return;
  lastText = text;
  const toast = document.getElementById("text-toast");
  const body = document.getElementById("text-toast-body");
  if (!toast || !body) return;
  body.textContent = text;
  flashToastMark();
  toast.classList.remove("hidden");
  window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => toast.classList.add("hidden"), 6000);
};

if (win.label === "menu") {
  document.getElementById("view-menu")?.classList.remove("hidden");
  const syncMenu = async () => {
    const info = await invoke<DropInfo>("get_drop_info");
    lang = info.lang || "en";
    applyTexts();
    const on = await isEnabled().catch(() => false);
    const t = dict[lang] || dict.en;
    const autoBtn = document.getElementById("m-auto");
    if (autoBtn) autoBtn.textContent = on ? t.mAutoOn : t.mAutoOff;
  };
  document.getElementById("m-open")?.addEventListener("click", () => invoke("show_main_win"));
  document.getElementById("m-auto")?.addEventListener("click", async () => { (await isEnabled()) ? await disable() : await enable(); await syncMenu(); });
  document.getElementById("m-quit")?.addEventListener("click", () => invoke("quit_drop"));
  listen("refresh-menu", syncMenu);
  window.addEventListener("focus", syncMenu);
  syncMenu();
}
function fmtSize(b: number): string {
  if (b < 1024) return `${b} B`;
  if (b < 1048576) return `${(b / 1024).toFixed(1)} KB`;
  if (b < 1073741824) return `${(b / 1048576).toFixed(1)} MB`;
  return `${(b / 1073741824).toFixed(2)} GB`;
}

if (win.label === "main") {
  document.getElementById("view-main")?.classList.remove("hidden");
  const bindDropInfo = (info: DropInfo) => {
    currentUrl = info.url;
    document.getElementById("qr-box")!.innerHTML = info.qr_svg;
    document.getElementById("qr-url-text")!.textContent = `${info.current_ip}:${info.port}`;
    document.getElementById("pin-badge")!.textContent = `PIN: ${info.token}`;
    phoneConnected = info.phone_connected;
    renderPhoneStatus();
  };
  const applyLang = (anim = false) => {
    const body = document.getElementById("grid-body")!;
    const sw = document.getElementById("lang-switch")!;
    sw.setAttribute("data-active", lang);
    sw.querySelectorAll(".lang-opt").forEach((b) => b.classList.toggle("active", b.getAttribute("data-lang") === lang));
    const finish = () => { applyTexts(); renderPhoneStatus(); if (lastText) flashToastMark(); body.classList.remove("switching"); };
    if (anim) { body.classList.add("switching"); setTimeout(finish, 130); } else finish();
  };
  const createDropIcon = () => {
    const ns = "http://www.w3.org/2000/svg";
    const svg = document.createElementNS(ns, "svg");
    svg.setAttribute("class", "empty-icon");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("fill", "none");
    svg.setAttribute("stroke", "currentColor");
    svg.setAttribute("stroke-width", "1.5");
    svg.setAttribute("stroke-linecap", "round");
    svg.setAttribute("stroke-linejoin", "round");
    svg.setAttribute("aria-hidden", "true");
    for (const d of [
      "M4 14.899A7 7 0 1 1 15.71 8h1.79a4.5 4.5 0 0 1 2.5 8.242",
      "M12 12v9",
      "m16 16-4-4-4 4",
    ]) {
      const path = document.createElementNS(ns, "path");
      path.setAttribute("d", d);
      svg.appendChild(path);
    }
    return svg;
  };
  const renderFiles = (files: SharedFile[]) => {
    const list = document.getElementById("file-list")!;
    list.replaceChildren();
    if (!files.length) {
      const empty = document.createElement("div");
      empty.className = "empty";
      empty.id = "empty-hint";
      const label = document.createElement("span");
      label.setAttribute("data-i18n", "empty");
      label.textContent = (dict[lang] || dict.en).empty;
      empty.append(createDropIcon(), label);
      list.appendChild(empty);
      return;
    }
    for (const f of files) {
      const item = document.createElement("div");
      item.className = "file-item";
      const meta = document.createElement("div");
      meta.className = "file-meta";
      const name = document.createElement("span");
      name.className = "file-name";
      name.textContent = f.name;
      const size = document.createElement("span");
      size.className = "file-size";
      size.textContent = fmtSize(f.size);
      meta.append(name, size);
      const del = document.createElement("button");
      del.className = "del-btn";
      del.type = "button";
      del.textContent = "✕";
      del.title = "Remove";
      del.addEventListener("click", async () => renderFiles(await invoke<SharedFile[]>("remove_shared_file", { id: f.id })));
      item.append(meta, del);
      list.appendChild(item);
    }
  };
  (async () => {
    const info = await invoke<DropInfo>("get_drop_info");
    lang = info.lang || "en"; bindDropInfo(info); applyLang(false);
    if (info.last_text) showTextToast(info.last_text);
    document.getElementById("btn-next-ip")?.addEventListener("click", async () => bindDropInfo(await invoke<DropInfo>("cycle_ip")));
    document.getElementById("btn-select")?.addEventListener("click", async () => renderFiles(await invoke<SharedFile[]>("pick_and_share_files")));
    document.querySelectorAll(".lang-opt").forEach((btn) => btn.addEventListener("click", async () => {
      const next = btn.getAttribute("data-lang")!; if (next === lang) return;
      lang = next; await invoke("set_drop_lang", { lang }); applyLang(true); emitTo("menu", "refresh-menu", {}).catch(() => {});
    }));
    const urlBtn = document.getElementById("qr-url")!, urlText = document.getElementById("qr-url-text")!;
    urlBtn.addEventListener("click", async () => {
      await navigator.clipboard.writeText(currentUrl); const prev = urlText.textContent;
      urlBtn.classList.add("revealed"); urlText.textContent = (dict[lang] || dict.en).copied;
      setTimeout(() => { urlText.textContent = prev; urlBtn.classList.remove("revealed"); }, 1300);
    });
    document.getElementById("btn-close")?.addEventListener("click", () => invoke("hide_or_quit"));
    document.getElementById("btn-open-dir")?.addEventListener("click", () => invoke("open_save_dir"));
    document.getElementById("text-toast")?.addEventListener("click", async () => {
      if (!lastText) return;
      await navigator.clipboard.writeText(lastText);
      flashToastMark();
    });
    const statusBar = document.getElementById("phone-txt")!;
    statusBar.addEventListener("click", () => { if (lastReceivedPath) invoke("reveal_file", { path: lastReceivedPath }); });
    const dropZone = document.getElementById("drop-zone")!;
    await win.onDragDropEvent(async (e) => {
      if (e.payload.type === "over") dropZone.classList.add("dragover");
      else if (e.payload.type === "leave") dropZone.classList.remove("dragover");
      else if (e.payload.type === "drop") { dropZone.classList.remove("dragover"); renderFiles(await invoke<SharedFile[]>("add_shared_files", { paths: e.payload.paths })); }
    });
    listen<ReceivedFile>("file-received", (ev) => {
      rxCount += 1; lastReceivedPath = ev.payload.path;
      statusBar.textContent = `${(dict[lang] || dict.en).received} ${ev.payload.name} ↗`; statusBar.classList.add("clickable");
      const pill = document.getElementById("rx-counter")!; pill.textContent = `↓ ${rxCount}`; pill.classList.remove("hidden");
    });
    listen<string>("text-received", (ev) => showTextToast(ev.payload));
    // Live phone status: poll connection state and pick up texts arriving while window is open
    window.setInterval(async () => {
      try {
        const fresh = await invoke<DropInfo>("get_drop_info");
        if (fresh.phone_connected !== phoneConnected) { phoneConnected = fresh.phone_connected; renderPhoneStatus(); }
        if (fresh.last_text && fresh.last_text !== lastText) showTextToast(fresh.last_text);
      } catch { /* server restarting */ }
    }, 4000);
  })();
}
