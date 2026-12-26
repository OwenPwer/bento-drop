import { invoke } from "@tauri-apps/api/core";
import { emitTo, listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { enable, disable, isEnabled } from "@tauri-apps/plugin-autostart";

interface DropInfo { url: string; qr_svg: string; ips: string[]; current_ip: string; port: number; token: string; save_dir: string; lang: string; }
interface SharedFile { id: number; name: string; path: string; size: number; }
interface ReceivedFile { name: string; path: string; size: number; }

let lang = "en";
let currentUrl = "";
let lastReceivedPath = "";
let rxCount = 0;

const dict: Record<string, Record<string, string>> = {
  en: { hint: "Scan with phone camera", dropTitle: "PC → Phone Shelf", selectBtn: "+ Select", openDir: "Downloads ↗", empty: "Drag & drop files here or click + Select", ready: "Same Wi-Fi required", received: "Received:", copied: "Link copied!", mSub: "Wi-Fi server active", mOpen: "Open menu", mAutoOn: "Autostart: On", mAutoOff: "Autostart: Off", mQuit: "Quit" },
  ru: { hint: "Наведите камеру телефона", dropTitle: "Полка ПК → Телефон", selectBtn: "+ Выбрать", openDir: "Загрузки ↗", empty: "Перетащите файлы сюда или нажмите + Выбрать", ready: "Нужна одна Wi-Fi сеть", received: "Получено:", copied: "Ссылка скопирована!", mSub: "Wi-Fi сервер активен", mOpen: "Открыть меню", mAutoOn: "Автозапуск: вкл", mAutoOff: "Автозапуск: выкл", mQuit: "Выход" },
};

const win = getCurrentWebviewWindow();
const applyTexts = () => {
  const t = dict[lang] || dict.en;
  document.querySelectorAll("[data-i18n]").forEach((el) => { const k = el.getAttribute("data-i18n")!; if (t[k]) el.textContent = t[k]; });
  const mSub = document.getElementById("m-sub"); if (mSub) mSub.textContent = t.mSub;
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
    document.getElementById("btn-next-ip")!.classList.toggle("hidden", info.ips.length <= 1);
  };
  const applyLang = (anim = false) => {
    const body = document.getElementById("grid-body")!;
    const sw = document.getElementById("lang-switch")!;
    sw.setAttribute("data-active", lang);
    sw.querySelectorAll(".lang-opt").forEach((b) => b.classList.toggle("active", b.getAttribute("data-lang") === lang));
    if (anim) { body.classList.add("switching"); setTimeout(() => { applyTexts(); body.classList.remove("switching"); }, 130); } else { applyTexts(); }
  };
  const renderFiles = (files: SharedFile[]) => {
    const list = document.getElementById("file-list")!;
    const t = dict[lang] || dict.en;
    if (!files.length) { list.innerHTML = `<div class="empty" id="empty-hint" data-i18n="empty">${t.empty}</div>`; return; }
    list.innerHTML = files.map((f) => `<div class="file-item"><div class="file-meta"><span class="file-name">${f.name}</span><span class="file-size">${fmtSize(f.size)}</span></div><button class="del-btn" data-id="${f.id}">✕</button></div>`).join("");
    list.querySelectorAll(".del-btn").forEach((btn) => btn.addEventListener("click", async () => renderFiles(await invoke<SharedFile[]>("remove_shared_file", { id: Number(btn.getAttribute("data-id")) }))));
  };
  (async () => {
    const info = await invoke<DropInfo>("get_drop_info");
    lang = info.lang || "en"; bindDropInfo(info); applyLang(false);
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
    const statusBar = document.getElementById("status-bar")!;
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
  })();
}