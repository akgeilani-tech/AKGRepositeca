/* AKG Repositeca — interfaz Tauri */
const T = window.__TAURI__;
const invoke = T?.core?.invoke;
const listen = T?.event?.listen;
const convertFileSrc = T?.core?.convertFileSrc;

const state = {
  repos: [],
  settings: null,
  appInfo: null,
  daemonStatus: null,
  selectedRepoId: null,
  searchQuery: "",
  filterType: null,
  filterValue: null,
  sortField: "name",
  sortDirection: "asc",
  readmeViewMode: "preview",
  currentReadme: null,
  consoleCollapsed: false,
  syncing: false,
  operationId: null,
  lastProgressLogAt: 0,
  progressStartedAt: 0,
  progressRepo: null,
  backgroundOperation: false,
  setupOpen: false,
  hasLibrary: false,
  tokenLoaded: false,
  libraryName: null,
  libraryPath: null,
  checkingOnOpen: false,
};

const $ = (id) => document.getElementById(id);

function escapeHtml(value) {
  return String(value ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#039;");
}

function toast(message, type = "info") {
  const container = $("toastContainer");
  if (!container) return;
  const colors = {
    success: "bg-emerald-950/95 border-emerald-500/50 text-emerald-200",
    warning: "bg-amber-950/95 border-amber-500/50 text-amber-200",
    error: "bg-rose-950/95 border-rose-500/50 text-rose-200",
    info: "bg-[#252528]/95 border-blue-500/50 text-gray-100",
  };
  const icons = { success: "check-circle-2", warning: "alert-circle", error: "x-circle", info: "info" };
  const el = document.createElement("div");
  el.className = `pointer-events-auto flex items-center gap-2.5 px-3.5 py-2.5 rounded-lg border shadow-xl text-xs font-medium transition-all duration-200 ${colors[type] || colors.info}`;
  el.innerHTML = `<i data-lucide="${icons[type] || "info"}" class="w-4 h-4 shrink-0"></i><span>${escapeHtml(message)}</span>`;
  container.appendChild(el);
  if (window.lucide) window.lucide.createIcons();
  setTimeout(() => {
    el.style.opacity = "0";
    el.style.transform = "translateY(6px)";
    setTimeout(() => el.remove(), 220);
  }, 3500);
}

function log(message, level = "info") {
  const out = $("activityConsoleOutput");
  if (!out) return;
  const colors = { info: "text-gray-300", success: "text-emerald-400", warn: "text-amber-300", error: "text-rose-400" };
  const line = document.createElement("div");
  line.className = colors[level] || colors.info;
  const ts = new Date().toLocaleTimeString();
  line.innerHTML = `<span class="text-gray-500">[${ts}]</span> ${escapeHtml(message)}`;
  out.appendChild(line);
  out.scrollTop = out.scrollHeight;
}

function appendProgressLog(message) {
  const out = $("cloneTerminalOutput");
  if (!out) return;
  const line = document.createElement("div");
  line.textContent = message;
  out.appendChild(line);
  while (out.children.length > 200) out.removeChild(out.firstChild);
  out.scrollTop = out.scrollHeight;
}

function formatDuration(seconds) {
  const total = Math.max(0, Math.floor(seconds));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  return h > 0
    ? `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`
    : `${m}:${String(s).padStart(2, "0")}`;
}

function fmtDate(value) {
  if (!value) return "—";
  try {
    return new Date(value).toLocaleDateString("es-ES", { year: "numeric", month: "2-digit", day: "2-digit" });
  } catch {
    return value;
  }
}

function statusInfo(repo) {
  switch (repo.syncState) {
    case "up_to_date":
      return { label: "Sí", color: "emerald", title: "Sincronizado" };
    case "update_available":
      return { label: "Actualizable", color: "amber", title: "Hay una actualización disponible" };
    case "checking":
      return { label: "Verificando", color: "blue", title: "Comprobando..." };
    case "error":
      return { label: "Error", color: "rose", title: repo.lastError || "Error" };
    case "unknown_offline":
      return { label: "Sin verificar", color: "gray", title: "No se pudo comprobar; sin conexión" };
    default:
      return { label: "No", color: "rose", title: "Sin instantánea local" };
  }
}

function selectedRepo() {
  return state.repos.find((r) => r.id === state.selectedRepoId) || null;
}

function getFilteredRepos() {
  let repos = [...state.repos];
  if (state.filterType === "favorite") repos = repos.filter((r) => r.favorite);
  if (state.filterType === "author") repos = repos.filter((r) => r.owner === state.filterValue);
  if (state.filterType === "tag") repos = repos.filter((r) => r.tags.includes(state.filterValue));
  const q = state.searchQuery.toLowerCase().trim();
  if (q) {
    repos = repos.filter((r) => {
      const status = statusInfo(r).label;
      const haystack = [r.name, r.owner, r.language || "", r.url, (r.tags || []).join(" "), status, r.favorite ? "favorito" : ""].join(" ").toLowerCase();
      return haystack.includes(q);
    });
  }
  repos.sort((a, b) => {
    if (Boolean(a.favorite) !== Boolean(b.favorite)) return a.favorite ? -1 : 1;
    const field = state.sortField;
    let av = field === "updatedAt" ? (a.remoteUpdatedAt || a.updatedAt) : a[field];
    let bv = field === "updatedAt" ? (b.remoteUpdatedAt || b.updatedAt) : b[field];
    if (typeof av === "string") av = av.toLowerCase();
    if (typeof bv === "string") bv = bv.toLowerCase();
    if (av < bv) return state.sortDirection === "asc" ? -1 : 1;
    if (av > bv) return state.sortDirection === "asc" ? 1 : -1;
    return 0;
  });
  return repos;
}

function renderAll() {
  renderSidebar();
  renderTable();
  renderFooter();
  renderReadme();
  if (window.lucide) window.lucide.createIcons();
}

function renderSidebar() {
  const authors = {};
  const tags = {};
  let synced = 0;
  let favorites = 0;
  let updates = 0;
  for (const repo of state.repos) {
    authors[repo.owner] = (authors[repo.owner] || 0) + 1;
    for (const tag of repo.tags || []) tags[tag] = (tags[tag] || 0) + 1;
    if (repo.syncState === "up_to_date") synced++;
    if (repo.favorite) favorites++;
    if (repo.syncState === "update_available" || repo.syncState === "not_downloaded") updates++;
  }
  $("favoritesTotalCount").textContent = favorites;
  $("authorsTotalCount").textContent = Object.keys(authors).length;
  $("tagsTotalCount").textContent = Object.keys(tags).length;
  $("syncedStatsCount").textContent = synced;
  $("unsyncedStatsCount").textContent = state.repos.length - synced;

  const authorEntries = Object.entries(authors).sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  $("authorsList").innerHTML = authorEntries
    .map(([author, count]) => {
      const active = state.filterType === "author" && state.filterValue === author;
      return `<li><button type="button" data-filter-author="${escapeHtml(author)}" class="w-full px-3 py-1.5 flex items-center justify-between text-left transition-colors ${active ? "bg-blue-600 text-white font-medium" : "text-gray-300 hover:bg-white/5"}"><span class="truncate pr-2 flex items-center gap-1.5"><i data-lucide="user" class="w-3 h-3 shrink-0 ${active ? "text-blue-200" : "text-gray-500"}"></i><span class="truncate">${escapeHtml(author)}</span></span><span class="font-mono text-[10px] px-1.5 rounded ${active ? "bg-blue-800 text-blue-100" : "bg-black/40 text-gray-400"}">${count}</span></button></li>`;
    })
    .join("");

  const tagEntries = Object.entries(tags).sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  $("tagsList").innerHTML = tagEntries
    .map(([tag, count]) => {
      const active = state.filterType === "tag" && state.filterValue === tag;
      return `<li><button type="button" data-filter-tag="${escapeHtml(tag)}" class="w-full px-3 py-1.5 flex items-center justify-between text-left transition-colors ${active ? "bg-blue-600 text-white font-medium" : "text-gray-300 hover:bg-white/5"}"><span class="truncate pr-2 flex items-center gap-1.5"><i data-lucide="hash" class="w-3 h-3 shrink-0 ${active ? "text-blue-200" : "text-emerald-500/80"}"></i><span class="truncate">${escapeHtml(tag)}</span></span><span class="font-mono text-[10px] px-1.5 rounded ${active ? "bg-blue-800 text-blue-100" : "bg-black/40 text-gray-400"}">${count}</span></button></li>`;
    })
    .join("");

  const favBtn = $("btnFilterFavorites");
  favBtn.className = state.filterType === "favorite"
    ? "w-full px-3 py-2 bg-amber-600/25 border-l-2 border-amber-400 flex items-center justify-between text-xs font-semibold text-amber-200 transition-colors"
    : "w-full px-3 py-2 bg-[#27272a] hover:bg-[#2f2f33] flex items-center justify-between text-xs font-semibold text-gray-200 transition-colors";

  const badge = $("activeFilterBadge");
  if (state.filterType && state.filterValue) {
    badge.classList.remove("hidden");
    badge.classList.add("flex");
    $("activeFilterText").textContent = state.filterType === "favorite" ? "Solo favoritos" : `${state.filterType === "author" ? "Autor" : "Etiqueta"}: ${state.filterValue}`;
  } else {
    badge.classList.add("hidden");
    badge.classList.remove("flex");
  }
  $("localPathDisplay").textContent = state.libraryPath || "Sin biblioteca";
  if (updates > 0) {
    log(`${updates} repositorio(s) pendientes o actualizables.`, "warn");
  }
}

function renderTable() {
  const filtered = getFilteredRepos();
  const body = $("repoTableBody");
  const empty = $("emptyTableState");
  ["name", "updatedAt", "stars", "synced"].forEach((field) => {
    const el = $(`sort-icon-${field}`);
    if (el) el.textContent = state.sortField === field ? (state.sortDirection === "asc" ? "▲" : "▼") : "";
  });
  if (filtered.length === 0) {
    body.innerHTML = "";
    empty.classList.remove("hidden");
    empty.classList.add("flex");
    return;
  }
  empty.classList.add("hidden");
  empty.classList.remove("flex");
  const hasPinned = filtered.some((r) => r.favorite);
  const hasRegular = filtered.some((r) => !r.favorite);
  body.innerHTML = filtered
    .map((repo, index) => {
      const isSelected = repo.id === state.selectedRepoId;
      const isLastPinned = hasPinned && hasRegular && repo.favorite && !filtered[index + 1]?.favorite;
      const bg = isSelected
        ? "bg-blue-600 text-white"
        : repo.favorite
          ? "bg-amber-500/[0.06] hover:bg-amber-500/[0.12] text-gray-100"
          : index % 2 === 0
            ? "bg-calibre-bg hover:bg-calibre-rowHover text-gray-200"
            : "bg-calibre-rowAlt hover:bg-calibre-rowHover text-gray-200";
      const separator = isLastPinned ? "border-b-2 border-amber-500/45" : "border-b border-calibre-border/30";
      const star = repo.favorite
        ? `<button type="button" data-toggle-fav="${repo.id}" class="p-1 rounded hover:bg-white/10 ${isSelected ? "text-amber-200" : "text-amber-400"}" title="Quitar de favoritos"><i data-lucide="star" class="w-3.5 h-3.5 fill-current"></i></button>`
        : `<button type="button" data-toggle-fav="${repo.id}" class="p-1 rounded hover:bg-white/10 ${isSelected ? "text-blue-200/70 hover:text-white" : "text-gray-600 hover:text-amber-400"}" title="Marcar como favorito"><i data-lucide="star" class="w-3.5 h-3.5"></i></button>`;
      const st = statusInfo(repo);
      const statusCls = {
        emerald: isSelected ? "bg-emerald-950/80 text-emerald-300 border-emerald-400/50" : "bg-emerald-500/15 text-emerald-400 border-emerald-500/30",
        amber: isSelected ? "bg-amber-950/80 text-amber-200 border-amber-400/50" : "bg-amber-500/15 text-amber-300 border-amber-500/30",
        rose: isSelected ? "bg-rose-950/80 text-rose-200 border-rose-400/50" : "bg-rose-500/15 text-rose-400 border-rose-500/30",
        blue: "bg-blue-500/15 text-blue-300 border-blue-500/30",
        gray: "bg-white/5 text-gray-400 border-white/10",
      }[st.color];
      const dot = { emerald: "bg-emerald-400", amber: "bg-amber-400", rose: "bg-rose-500", blue: "bg-blue-400", gray: "bg-gray-500" }[st.color];
      return `<tr data-repo-id="${repo.id}" class="${bg} ${separator} cursor-pointer transition-colors">
        <td class="py-1.5 px-2 text-center border-r border-calibre-border/40">${star}</td>
        <td class="py-2 px-2.5 text-center font-mono text-[11px] ${isSelected ? "text-blue-100" : "text-gray-500"} border-r border-calibre-border/40">${index + 1}</td>
        <td class="py-2 px-3 font-medium border-r border-calibre-border/40"><div class="flex items-center gap-2"><i data-lucide="git-fork" class="w-3.5 h-3.5 shrink-0 ${isSelected ? "text-blue-200" : "text-gray-400"}"></i><span class="truncate">${escapeHtml(repo.name)}</span>${repo.favorite ? `<span class="inline-flex items-center gap-0.5 text-[10px] px-1.5 rounded ${isSelected ? "bg-amber-400/20 text-amber-200" : "bg-amber-500/15 text-amber-300 border border-amber-500/30"}"><i data-lucide="pin" class="w-2.5 h-2.5"></i></span>` : ""}<span class="hidden xl:inline-block text-[10px] px-1.5 rounded ${isSelected ? "bg-blue-700 text-blue-100" : "bg-white/5 text-gray-400"}">${escapeHtml(repo.language || "—")}</span></div></td>
        <td class="py-2 px-3 font-mono text-[11px] ${isSelected ? "text-blue-100" : "text-gray-400"} border-r border-calibre-border/40">${fmtDate(repo.remoteUpdatedAt || repo.updatedAt)}</td>
        <td class="py-2 px-3 text-right font-mono text-[11px] border-r border-calibre-border/40"><span class="inline-flex items-center justify-end gap-1 ${isSelected ? "text-amber-200" : "text-amber-400"}"><i data-lucide="star" class="w-3 h-3 fill-current"></i>${Number(repo.stars || 0).toLocaleString("es-ES")}</span></td>
        <td class="py-2 px-3 text-center"><span title="${escapeHtml(st.title)}" class="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full text-[11px] font-semibold border ${statusCls}"><span class="w-2 h-2 rounded-full ${dot}"></span>${escapeHtml(st.label)}</span></td>
      </tr>`;
    })
    .join("");
}

function renderFooter() {
  const filtered = getFilteredRepos();
  const repo = selectedRepo();
  const visible = repo && filtered.some((r) => r.id === repo.id);
  const total = filtered.length === state.repos.length ? `${state.repos.length} repos` : `${filtered.length} de ${state.repos.length} repos`;
  $("footerRepoCounter").textContent = `[${total}, ${visible ? 1 : 0} seleccionado]`;
  $("footerSelectedName").textContent = repo ? `Seleccionado: ${repo.name} (${repo.owner})` : "Ningún repositorio seleccionado";
}

async function renderReadme() {
  const repo = selectedRepo();
  const rendered = $("readmeRendered");
  const raw = $("readmeRawView");
  if (!repo) {
    $("readmeHeaderFilename").textContent = "Sin selección";
    rendered.innerHTML = `<p class="text-gray-500 text-xs italic">Selecciona un repositorio de la tabla para ver su README.md.</p>`;
    raw.textContent = "";
    $("metaAuthor").textContent = "—";
    $("metaStars").textContent = "0";
    $("metaLang").textContent = "—";
    $("metaLocalPath").textContent = "";
    $("readmeGithubLink").href = "#";
    $("readmeSyncBadge").textContent = "Sin selección";
    $("readmeSyncBadge").className = "text-[10px] px-1.5 py-0.5 rounded-full font-medium bg-white/5 text-gray-400 border border-white/10 shrink-0";
    state.currentReadme = null;
    return;
  }
  $("readmeHeaderFilename").textContent = `${repo.name} / README.md`;
  $("readmeGithubLink").href = repo.url;
  $("metaAuthor").textContent = repo.owner;
  $("metaStars").textContent = Number(repo.stars || 0).toLocaleString("es-ES");
  $("metaLang").textContent = repo.language || "—";
  $("metaLocalPath").textContent = repo.localPath || `${state.settings?.libraryRoot || ""}/${repo.owner}/${repo.name}`;
  const badge = $("readmeSyncBadge");
  const st = statusInfo(repo);
  badge.textContent = st.title;
  badge.className = `text-[10px] px-1.5 py-0.5 rounded-full font-medium shrink-0 border ${
    st.color === "emerald" ? "bg-emerald-500/15 text-emerald-400 border-emerald-500/30" :
    st.color === "amber" ? "bg-amber-500/15 text-amber-300 border-amber-500/30" :
    st.color === "blue" ? "bg-blue-500/15 text-blue-300 border-blue-500/30" :
    st.color === "gray" ? "bg-white/5 text-gray-400 border-white/10" :
    "bg-rose-500/15 text-rose-400 border-rose-500/30"
  }`;

  try {
    const payload = await invoke("get_readme", { id: repo.id });
    state.currentReadme = payload;
    applyReadmeMode();
  } catch (err) {
    state.currentReadme = null;
    rendered.innerHTML = `<p class="text-rose-400 text-xs">${escapeHtml(String(err))}</p>`;
    raw.textContent = "";
  }
}

function applyReadmeMode() {
  const rendered = $("readmeRendered");
  const raw = $("readmeRawView");
  const previewTab = $("tabReadmePreview");
  const rawTab = $("tabReadmeMarkdown");
  if (state.readmeViewMode === "raw") {
    previewTab.className = "text-[11px] px-2 py-0.5 rounded text-gh-muted hover:text-gray-200 transition-colors";
    rawTab.className = "text-[11px] px-2 py-0.5 rounded bg-white/10 text-white font-medium transition-colors";
    rendered.classList.add("hidden");
    raw.classList.remove("hidden");
  } else {
    previewTab.className = "text-[11px] px-2 py-0.5 rounded bg-white/10 text-white font-medium transition-colors";
    rawTab.className = "text-[11px] px-2 py-0.5 rounded text-gh-muted hover:text-gray-200 transition-colors";
    rendered.classList.remove("hidden");
    raw.classList.add("hidden");
  }
  const payload = state.currentReadme;
  if (!payload) return;
  raw.textContent = payload.raw || "";
  const sanitized = window.DOMPurify
    ? window.DOMPurify.sanitize(payload.html || "", {
        ALLOWED_URI_REGEXP: /^(?:(?:https?|mailto|tel|akgasset):|[^a-z]|[a-z+.\-]+(?:[^a-z+.\-:]|$))/i,
        FORBID_TAGS: ["iframe", "object", "embed", "form", "input", "button"],
        FORBID_ATTR: ["style", "onerror", "onload", "onclick"],
      })
    : escapeHtml(payload.html || "");
  rendered.innerHTML = sanitized;
  // Rewrite akgasset://N placeholders to Tauri asset URLs.
  const assets = payload.assets || [];
  const rewrite = (value) => {
    if (!value) return value;
    return value.replace(/akgasset:\/\/(\d+)/g, (_, n) => {
      const abs = assets[Number(n)];
      return abs ? convertFileSrc(abs) : "";
    });
  };
  rendered.querySelectorAll("[src],[poster]").forEach((el) => {
    for (const attr of ["src", "poster"]) {
      if (el.hasAttribute(attr)) el.setAttribute(attr, rewrite(el.getAttribute(attr)));
    }
  });
  rendered.querySelectorAll("[srcset]").forEach((el) => {
    const parts = el.getAttribute("srcset").split(",").map((part) => rewrite(part.trim()));
    el.setAttribute("srcset", parts.join(", "));
  });
  rendered.querySelectorAll("a[href]").forEach((a) => {
    const href = a.getAttribute("href");
    if (/^https?:\/\//i.test(href)) {
      a.setAttribute("target", "_blank");
      a.setAttribute("rel", "noopener noreferrer");
    }
  });
  if (window.lucide) window.lucide.createIcons();
}

const modalStack = [];

function focusModal(id) {
  const modal = $(id);
  if (!modal) return;
  const focusable = [...modal.querySelectorAll('input:not([disabled]), select:not([disabled]), textarea:not([disabled]), button:not([disabled]), a[href]')].filter(
    (el) => el.offsetParent !== null,
  );
  if (focusable.length > 0) {
    focusable[0].focus();
  } else {
    modal.setAttribute("tabindex", "-1");
    modal.focus();
  }
}

function syncModalState() {
  const anyOpen = modalStack.length > 0;
  for (const el of [document.querySelector("header"), $("mobileTabs"), $("workspaceContainer"), document.querySelector("footer")]) {
    if (!el) continue;
    el.inert = anyOpen;
    el.classList.toggle("pointer-events-none", anyOpen);
  }
  const top = modalStack[modalStack.length - 1];
  document.querySelectorAll(".fixed.inset-0").forEach((modal) => {
    if (!modal.id) return;
    modal.inert = anyOpen && modal.id !== top;
  });
  if (anyOpen) focusModal(top);
}

function openModal(id) {
  const modal = $(id);
  if (!modal) return;
  if (!modalStack.includes(id)) modalStack.push(id);
  modal.classList.remove("hidden");
  modal.classList.add("flex");
  syncModalState();
  if (window.lucide) window.lucide.createIcons();
}

function closeModal(id) {
  const modal = $(id);
  if (!modal) return;
  modal.classList.add("hidden");
  modal.classList.remove("flex");
  const index = modalStack.indexOf(id);
  if (index >= 0) modalStack.splice(index, 1);
  if (id === "setupModal") state.setupOpen = false;
  syncModalState();
}

function applyAppState(payload) {
  state.repos = payload.repos || [];
  state.settings = payload.settings;
  state.appInfo = payload.appInfo;
  state.daemonStatus = payload.daemonStatus;
  state.hasLibrary = Boolean(payload.hasLibrary);
  state.tokenLoaded = Boolean(payload.githubTokenLoaded);
  state.libraryName = payload.libraryName || null;
  state.libraryPath = payload.libraryPath || null;
  if (!state.selectedRepoId || !state.repos.some((r) => r.id === state.selectedRepoId)) {
    state.selectedRepoId = state.repos[0]?.id || null;
  }
  $("localPathDisplay").textContent = state.libraryPath || "Sin biblioteca";
  const closeLibraryBtn = $("btnCloseLibraryToolbar");
  if (closeLibraryBtn) {
    closeLibraryBtn.disabled = !state.hasLibrary;
    closeLibraryBtn.classList.toggle("opacity-40", !state.hasLibrary);
  }
}

async function loadAppState() {
  const payload = await invoke("get_app_state");
  applyAppState(payload);
  renderAll();
  if (!state.hasLibrary) {
    showSetup();
  } else {
    setTimeout(() => checkLibraryOnOpen(), 400);
  }
  if (payload.syncNow) {
    setTimeout(() => syncAll(), 300);
  }
}

async function refreshRepos() {
  state.repos = await invoke("list_repos");
  if (!state.selectedRepoId || !state.repos.some((r) => r.id === state.selectedRepoId)) {
    state.selectedRepoId = state.repos[0]?.id || null;
  }
  renderAll();
}

function showSetup() {
  if (state.setupOpen) return;
  state.setupOpen = true;
  $("setupPath").value = state.libraryPath || "";
  $("setupError").classList.add("hidden");
  openModal("setupModal");
}

async function inspectLibrary(path) {
  return invoke("inspect_library", { path });
}

async function applyLibraryPayload(payload) {
  applyAppState(payload);
  await refreshRepos();
  renderAll();
  state.setupOpen = false;
  closeModal("setupModal");
  closeModal("settingsModal");
  if (state.hasLibrary) {
    setTimeout(() => checkLibraryOnOpen(), 400);
  } else {
    showSetup();
  }
}

async function openLibraryFromPath(path, confirmSwitch = true) {
  const inspection = await inspectLibrary(path);
  if (!inspection.hasDb) {
    toast(`No se encontró repositeca.db en ${inspection.path}. Usa “Crear biblioteca”.`, "warning");
    return false;
  }
  const current = state.libraryName ? `Se cerrará la biblioteca actual "${state.libraryName}" y se abrirá "${inspection.name}". ` : "";
  if (confirmSwitch && !window.confirm(`${current}¿Abrir la biblioteca "${inspection.name}"?`)) {
    return false;
  }
  const payload = await invoke("open_library", {
    input: { path: inspection.path, create: false },
  });
  await applyLibraryPayload(payload);
  toast(`Biblioteca "${inspection.name}" abierta.`, "success");
  log(`Biblioteca abierta: ${inspection.path}`, "info");
  return true;
}

async function createLibraryFromPath(path) {
  if (!path) {
    toast("Selecciona una carpeta para la nueva biblioteca.", "warning");
    return false;
  }
  const inspection = await inspectLibrary(path);
  if (inspection.hasDb) {
    return openLibraryFromPath(inspection.path, true);
  }
  const warning = inspection.empty
    ? ""
    : "La carpeta no está vacía. ";
  if (!window.confirm(`${warning}¿Crear la biblioteca "${inspection.name}" en ${inspection.path}?`)) {
    return false;
  }
  const payload = await invoke("open_library", {
    input: { path: inspection.path, create: true },
  });
  await applyLibraryPayload(payload);
  toast(`Biblioteca "${inspection.name}" creada.`, "success");
  log(`Biblioteca creada: ${inspection.path}`, "info");
  return true;
}

async function chooseLibrary(kind = "open") {
  const path = await invoke("pick_folder", { defaultPath: state.libraryPath || null });
  if (!path) return false;
  return kind === "create"
    ? createLibraryFromPath(path)
    : openLibraryFromPath(path, true);
}

async function closeLibrary() {
  if (!state.hasLibrary) return;
  if (!window.confirm(`¿Cerrar la biblioteca "${state.libraryName}"? No se borrarán archivos.`)) {
    return;
  }
  const payload = await invoke("close_library");
  applyAppState(payload);
  renderAll();
  closeModal("settingsModal");
  showSetup();
  toast("Biblioteca cerrada. Puedes abrir otra.", "info");
}

async function checkLibraryOnOpen() {
  if (!state.hasLibrary || state.checkingOnOpen) return;
  state.checkingOnOpen = true;
  try {
    const summary = await invoke("check_updates");
    const pending = (summary.updates || 0) + (summary.notDownloaded || 0);
    if (pending > 0) {
      const yes = window.confirm(
        `Hay ${pending} repositorio(s) sin sincronizar o actualizables. ¿Sincronizar ahora?`,
      );
      if (yes) await syncAll();
      else log("El usuario decidió no sincronizar al abrir la biblioteca.", "info");
    }
  } catch (err) {
    log(`No se pudo comprobar el estado de la biblioteca: ${err}`, "warn");
  } finally {
    state.checkingOnOpen = false;
  }
}

async function saveSetup() {
  const path = $("setupPath").value.trim();
  if (!path) {
    $("setupError").textContent = "Elige una carpeta.";
    $("setupError").classList.remove("hidden");
    return;
  }
  try {
    const ok = await createLibraryFromPath(path);
    if (!ok) return;
    await addQuickFolder(state.libraryPath);
    openAddModal();
  } catch (err) {
    $("setupError").textContent = String(err);
    $("setupError").classList.remove("hidden");
  }
}

async function setupOpenLibrary() {
  const path = $("setupPath").value.trim();
  if (!path) {
    $("setupError").textContent = "Elige una carpeta.";
    $("setupError").classList.remove("hidden");
    return;
  }
  try {
    await openLibraryFromPath(path, false);
  } catch (err) {
    $("setupError").textContent = String(err);
    $("setupError").classList.remove("hidden");
  }
}

async function syncAll() {
  if (state.syncing) {
    openModal("cloneProgressModal");
    return;
  }
  state.syncing = true;
  state.operationId = null;
  state.lastProgressLogAt = 0;
  state.progressStartedAt = Date.now();
  state.progressRepo = null;
  state.backgroundOperation = false;
  openModal("cloneProgressModal");
  $("cloneModalTitle").textContent = "Sincronizando biblioteca...";
  $("cloneTerminalOutput").innerHTML = "";
  $("cloneProgressBar").classList.remove("indeterminate");
  $("cloneProgressBar").style.width = "0%";
  $("clonePercentLabel").textContent = "0%";
  $("cloneStepLabel").textContent = "Preparando...";
  try {
    const summary = await invoke("sync_all");
    const failed = summary.failed || 0;
    const updated = summary.updated || 0;
    $("cloneProgressBar").classList.remove("indeterminate");
    $("cloneProgressBar").style.width = "100%";
    $("clonePercentLabel").textContent = "100%";
    $("cloneStepLabel").textContent = summary.cancelled
      ? "Sincronización cancelada"
      : "Sincronización finalizada";
    log(
      summary.cancelled
        ? "Sincronización cancelada."
        : `Sincronización completada: ${updated} actualizados, ${failed} errores.`,
      summary.cancelled ? "warn" : failed ? "warn" : "success",
    );
    toast(
      summary.cancelled
        ? "Sincronización cancelada."
        : `Sincronización completada: ${updated} actualizados${failed ? `, ${failed} errores` : ""}.`,
      summary.cancelled ? "info" : failed ? "warning" : "success",
    );
    await refreshRepos();
    setTimeout(() => closeModal("cloneProgressModal"), 900);
  } catch (err) {
    $("cloneProgressBar").classList.remove("indeterminate");
    log(String(err), "error");
    toast(String(err), "error");
    $("cloneStepLabel").textContent = "Error";
  } finally {
    state.syncing = false;
    state.operationId = null;
    state.backgroundOperation = false;
  }
}

async function downloadSelected() {
  const repo = selectedRepo();
  if (!repo) {
    toast("Selecciona un repositorio.", "warning");
    return;
  }
  openCloneModal(repo);
}

function renderQuickFolders() {
  const folders = state.settings?.quickFolders || [];
  const container = $("quickFoldersList");
  container.innerHTML = folders
    .map(
      (folder) =>
        `<div class="flex items-center gap-1"><button type="button" data-folder-path="${escapeHtml(folder)}" class="flex-1 flex items-center gap-2 px-2.5 py-1.5 rounded border text-left font-mono text-[11px] truncate transition-colors bg-[#222225] border-calibre-border/80 text-gray-300 hover:bg-white/5 hover:border-gray-500" title="${escapeHtml(folder)}"><i data-lucide="folder" class="w-3.5 h-3.5 shrink-0 text-gray-400"></i><span class="truncate">${escapeHtml(folder)}</span></button><button type="button" data-remove-folder="${escapeHtml(folder)}" class="p-1.5 rounded border border-calibre-border/80 bg-[#222225] text-gray-500 hover:text-rose-400 hover:border-rose-500/40" title="Quitar de la lista"><i data-lucide="trash-2" class="w-3.5 h-3.5"></i></button></div>`,
    )
    .join("");
  $("simulatedFolderBrowser")?.classList.toggle("hidden", folders.length === 0);
  if (window.lucide) window.lucide.createIcons();
}

async function addQuickFolder(path) {
  if (!path) return;
  try {
    state.settings = await invoke("add_quick_folder", { path });
    renderQuickFolders();
  } catch {
    /* la clonación no debe fallar por no guardar una sugerencia */
  }
}

function openCloneModal(repo) {
  $("cloneSourceAuthor").textContent = `@${repo.owner}`;
  $("cloneSourceName").textContent = repo.name;
  $("cloneSourceUrl").textContent = repo.url;
  $("cloneTargetBaseDir").value = "";
  $("cloneCreateSubfolder").checked = true;
  $("cloneCreateSubfolder").disabled = false;
  const shallowLabel = $("cloneShallowDepth")?.closest("label");
  if (shallowLabel) shallowLabel.classList.add("hidden");
  const sourceMode = $("cloneSourceMode");
  sourceMode.value = "remote";
  const localOption = sourceMode.querySelector('option[value="local"]');
  const hasLocal = Boolean(repo.localPath);
  localOption.disabled = !hasLocal;
  $("cloneSourceHint").textContent = hasLocal
    ? "Desde GitHub clona con historial completo; desde la biblioteca local crea un clon Git a partir de la instantánea (un commit)."
    : "No hay instantánea local todavía; usa el repositorio de origen.";
  renderQuickFolders();
  updateClonePreview();
  openModal("cloneDirectoryModal");
}

function updateClonePreview() {
  const repo = selectedRepo();
  const base = ($("cloneTargetBaseDir").value || "").trim().replace(/[\\/]+$/, "");
  const preview = $("cloneFullDestinationPreview");
  if (!base) {
    preview.textContent = "Selecciona un directorio base";
    return;
  }
  const createSub = $("cloneCreateSubfolder").checked;
  preview.textContent = repo && createSub ? `${base}/${repo.owner}/${repo.name}` : base;
}

async function startGitClone(repo, { baseDir, createSubfolder, source }) {
  state.operationId = null;
  state.lastProgressLogAt = 0;
  state.progressStartedAt = Date.now();
  state.progressRepo = null;
  openModal("cloneProgressModal");
  $("cloneModalTitle").textContent = `Clonando ${repo.name}...`;
  $("cloneTerminalOutput").innerHTML = "";
  $("cloneProgressBar").classList.remove("indeterminate");
  $("cloneProgressBar").style.width = "0%";
  $("clonePercentLabel").textContent = "0%";
  $("cloneStepLabel").textContent = source === "local" ? "Preparando git clone desde la biblioteca local..." : "Ejecutando git clone desde GitHub...";
  try {
    const result = await invoke("git_clone", {
      input: { id: repo.id, baseDir, createSubfolder, source },
    });
    toast(`"${repo.name}" clonado en ${result.path}.`, "success");
    log(`Clonación Git (${result.source}): ${result.message}`, "success");
    await addQuickFolder(baseDir);
    state.operationId = null;
    setTimeout(() => closeModal("cloneProgressModal"), 800);
  } catch (err) {
    log(String(err), "error");
    toast(String(err), "error");
    $("cloneStepLabel").textContent = "Error";
  }
}

async function autoSyncSnapshot(repo) {
  if (state.syncing) {
    toast("Ya hay una sincronización en curso.", "warning");
    return;
  }
  state.syncing = true;
  state.operationId = null;
  state.lastProgressLogAt = 0;
  state.progressStartedAt = Date.now();
  state.progressRepo = null;
  state.backgroundOperation = false;
  openModal("cloneProgressModal");
  $("cloneModalTitle").textContent = `Sincronizando ${repo.name}...`;
  $("cloneTerminalOutput").innerHTML = "";
  $("cloneProgressBar").classList.remove("indeterminate");
  $("cloneProgressBar").style.width = "0%";
  $("clonePercentLabel").textContent = "0%";
  $("cloneStepLabel").textContent = "Descargando ZIP desde GitHub...";
  try {
    const summary = await invoke("download_repo", { id: repo.id });
    if (summary.cancelled) {
      $("cloneProgressBar").classList.remove("indeterminate");
      $("cloneStepLabel").textContent = "Descarga cancelada";
      toast(`"${repo.name}" cancelado.`, "info");
      log(`Sincronización de ${repo.name} cancelada.`, "warn");
    } else {
      const result = summary.results?.[0];
      $("cloneProgressBar").classList.remove("indeterminate");
      $("cloneProgressBar").style.width = "100%";
      $("clonePercentLabel").textContent = "100%";
      if (result?.updated) {
        toast(`"${repo.name}" sincronizado.`, "success");
        log(`Sincronización de ${repo.name}: ${result.message}`, "success");
      } else {
        toast(result?.message || "Sin cambios.", "info");
      }
      await refreshRepos();
      if (!state.backgroundOperation) {
        state.selectedRepoId = repo.id;
        renderAll();
      }
    }
    setTimeout(() => closeModal("cloneProgressModal"), 900);
  } catch (err) {
    const message = String(err);
    if (/cancel/i.test(message)) {
      $("cloneStepLabel").textContent = "Descarga cancelada";
      toast(`"${repo.name}" cancelado.`, "info");
      log(`Sincronización de ${repo.name} cancelada.`, "warn");
    } else {
      $("cloneProgressBar").classList.remove("indeterminate");
      log(message, "error");
      toast(message, "error");
      $("cloneStepLabel").textContent = "Error";
    }
  } finally {
    state.syncing = false;
    state.operationId = null;
    state.backgroundOperation = false;
  }
}

async function submitDownload(event) {
  event.preventDefault();
  const repo = selectedRepo();
  if (!repo) return;
  const baseDir = $("cloneTargetBaseDir").value.trim();
  if (!baseDir) {
    toast("Selecciona un directorio base para clonar.", "warning");
    $("cloneTargetBaseDir").focus();
    return;
  }
  const createSubfolder = $("cloneCreateSubfolder").checked;
  const source = $("cloneSourceMode").value;
  closeModal("cloneDirectoryModal");
  await startGitClone(repo, { baseDir, createSubfolder, source });
}

async function toggleFavorite(id) {
  const repo = state.repos.find((r) => r.id === id);
  if (!repo) return;
  try {
    const updated = await invoke("update_repo", { input: { id, tags: repo.tags || [], favorite: !repo.favorite } });
    state.repos = state.repos.map((r) => (r.id === updated.id ? updated : r));
    renderAll();
    log(updated.favorite ? `"${repo.name}" anclado en favoritos.` : `"${repo.name}" desanclado.`, "info");
  } catch (err) {
    toast(String(err), "error");
  }
}

async function openAddModal() {
  if (!state.hasLibrary) {
    const opened = await chooseLibrary("create");
    if (!opened) return;
  }
  $("addRepoForm").reset();
  $("addStars").value = "0";
  $("addLanguage").value = "";
  $("addAbout").value = "";
  $("addSynced").value = "false";
  $("addSynced").disabled = true;
  $("addReadme").disabled = true;
  $("addReadme").placeholder = "El README se obtiene del repositorio al descargarlo.";
  for (const id of ["addName", "addAuthor", "addStars", "addLanguage"]) {
    $(id).readOnly = true;
  }
  openModal("addRepoModal");
}

async function autofill() {
  const url = $("addUrl").value.trim();
  if (!url) {
    toast("Ingresa una URL de GitHub.", "warning");
    return;
  }
  try {
    const meta = await invoke("fetch_github_metadata", { url, readme: false });
    $("addName").value = meta.name || "";
    $("addAuthor").value = meta.owner || "";
    $("addStars").value = meta.stars ?? 0;
    $("addLanguage").value = meta.language || "";
    $("addAbout").value = meta.description || "";
    if (Array.isArray(meta.topics) && meta.topics.length > 0) {
      $("addTags").value = meta.topics.join(", ");
    }
    $("addReadme").value = meta.readme || "";
    toast("Datos obtenidos desde GitHub.", "success");
  } catch (err) {
    toast(String(err), "error");
  }
}

async function submitAdd(event) {
  event.preventDefault();
  const url = $("addUrl").value.trim();
  const tags = $("addTags").value.split(",").map((t) => t.trim()).filter(Boolean);
  const favorite = $("addFavorite").checked;
  try {
    const repo = await invoke("add_repo", { input: { url, tags, favorite } });
    closeModal("addRepoModal");
    state.selectedRepoId = repo.id;
    await refreshRepos();
    toast(`"${repo.name}" agregado a la biblioteca.`, "success");
    log(`Agregado ${repo.owner}/${repo.name}.`, "success");
    if (repo.lastError) log(`Aviso: ${repo.lastError}`, "warn");
    setTimeout(() => autoSyncSnapshot(repo), 300);
  } catch (err) {
    toast(String(err), "error");
  }
}

function openEditModal() {
  const repo = selectedRepo();
  if (!repo) {
    toast("Selecciona un repositorio.", "warning");
    return;
  }
  $("editName").value = repo.name;
  $("editAuthor").value = repo.owner;
  $("editUrl").value = repo.url;
  $("editAbout").value = repo.description || "";
  $("editStars").value = repo.stars || 0;
  $("editUpdatedAt").value = (repo.remoteUpdatedAt || repo.updatedAt || "").slice(0, 10);
  $("editLanguage").value = repo.language || "";
  $("editSynced").value = repo.syncState === "up_to_date" ? "true" : "false";
  $("editSynced").disabled = true;
  $("editTags").value = (repo.tags || []).join(", ");
  $("editFavorite").checked = Boolean(repo.favorite);
  $("editReadme").value = repo.readmePreview || "";
  for (const id of ["editName", "editAuthor", "editUrl", "editStars", "editUpdatedAt", "editLanguage", "editReadme"]) {
    $(id).readOnly = true;
  }
  openModal("editMetaModal");
}

async function editAutoFill() {
  const repo = selectedRepo();
  if (!repo) return;
  try {
    const meta = await invoke("fetch_github_metadata", { url: repo.url, readme: true });
    $("editName").value = meta.name || repo.name;
    $("editAuthor").value = meta.owner || repo.owner;
    $("editUrl").value = meta.url || repo.url;
    $("editStars").value = meta.stars ?? repo.stars ?? 0;
    $("editLanguage").value = meta.language || repo.language || "";
    $("editAbout").value = meta.description || repo.description || "";
    $("editUpdatedAt").value = (meta.updatedAt || "").slice(0, 10);
    if (Array.isArray(meta.topics) && meta.topics.length > 0) {
      $("editTags").value = meta.topics.join(", ");
    }
    $("editReadme").value = meta.readme || repo.readmePreview || "";
    toast("Datos obtenidos desde GitHub. Pulsa Aplicar cambios.", "success");
  } catch (err) {
    toast(String(err), "error");
  }
}

async function submitEdit(event) {
  event.preventDefault();
  const repo = selectedRepo();
  if (!repo) return;
  const tags = $("editTags").value.split(",").map((t) => t.trim()).filter(Boolean);
  try {
    const updated = await invoke("update_repo", {
      input: {
        id: repo.id,
        tags,
        favorite: $("editFavorite").checked,
        stars: Number($("editStars").value) || 0,
        language: $("editLanguage").value,
        description: $("editAbout").value,
        readmePreview: $("editReadme").value,
        remoteUpdatedAt: $("editUpdatedAt").value || null,
      },
    });
    state.repos = state.repos.map((r) => (r.id === updated.id ? updated : r));
    closeModal("editMetaModal");
    renderAll();
    toast("Metadatos actualizados.", "success");
  } catch (err) {
    toast(String(err), "error");
  }
}

function openDeleteModal() {
  const repo = selectedRepo();
  if (!repo) {
    toast("Selecciona un repositorio.", "warning");
    return;
  }
  $("deleteRepoTargetName").textContent = repo.name;
  $("deleteModalPathDisplay").textContent = repo.localPath || `${state.settings?.libraryRoot || ""}/${repo.owner}/${repo.name}`;
  ensureDeleteCheckbox();
  $("deleteFromDisk").checked = false;
  openModal("deleteRepoModal");
}

function ensureDeleteCheckbox() {
  if ($("deleteFromDisk")) return;
  const modal = $("deleteRepoModal");
  const buttons = modal.querySelector(".pt-2.flex.items-center.justify-end");
  const wrapper = document.createElement("label");
  wrapper.className = "flex items-start gap-2 p-2.5 rounded-lg bg-rose-500/10 border border-rose-500/30 cursor-pointer";
  wrapper.innerHTML = `<input id="deleteFromDisk" type="checkbox" class="mt-0.5 rounded accent-rose-500" /><span class="text-gray-200 font-medium">Eliminar también del disco<span class="block text-[10.5px] text-gray-400 font-normal">Se borrará README, medios, ZIP y metadata. Esta acción no se puede deshacer.</span></span>`;
  buttons?.parentElement?.insertBefore(wrapper, buttons);
}

async function confirmDelete() {
  const repo = selectedRepo();
  if (!repo) return;
  const fromDisk = Boolean($("deleteFromDisk")?.checked);
  if (fromDisk) {
    const path = repo.localPath || `${state.settings?.libraryRoot || ""}/${repo.owner}/${repo.name}`;
    if (!window.confirm(`¿Eliminar definitivamente la carpeta local?\n\n${path}\n\nEsta acción no se puede deshacer.`)) return;
  }
  try {
    await invoke("delete_repo", { input: { id: repo.id, deleteFromDisk: fromDisk } });
    closeModal("deleteRepoModal");
    state.selectedRepoId = null;
    await refreshRepos();
    toast(fromDisk ? "Repositorio eliminado de la biblioteca y del disco." : "Repositorio eliminado de la biblioteca. La carpeta local se conserva.", "info");
  } catch (err) {
    toast(String(err), "error");
  }
}

async function exportSelected() {
  const repo = selectedRepo();
  if (!repo) {
    toast("Selecciona un repositorio.", "warning");
    return;
  }
  try {
    const destination = await invoke("pick_save_file", { defaultName: `${repo.name}.zip` });
    if (!destination) return;
    const result = await invoke("export_package", {
      input: { id: repo.id, mode: state.settings?.zipMode || "full", destination },
    });
    toast(`Exportado en ${result.path}`, "success");
    log(`Paquete ${result.mode} exportado a ${result.path}.`, "success");
  } catch (err) {
    toast(String(err), "error");
  }
}

function openSettingsModal() {
  $("settingLocalPath").value = state.libraryPath || "Sin biblioteca";
  $("settingLocalPath").readOnly = true;
  $("settingGithubToken").value = "";
  $("settingGithubToken").placeholder = state.tokenLoaded
    ? "Token cargado; deja vacío para conservarlo"
    : state.settings?.githubTokenSaved
      ? "Token guardado; vuelve a introducirlo si no se cargó"
      : "ghp_... (opcional)";
  renderTokenStatus();
  checkTokenStatus();
  $("settingZipMode").value = state.settings?.zipMode || "full";
  ensureDaemonFields();
  $("settingDaemon").checked = Boolean(state.settings?.daemonEnabled);
  $("settingDailyTime").value = state.settings?.dailySyncTime || "09:00";
  $("settingNotifyOnlyUpdates").checked = state.settings?.notifyOnlyUpdates !== false;
  $("daemonStatusText").textContent = state.daemonStatus?.message || "";
  openModal("settingsModal");
}

function renderTokenStatus() {
  const el = $("settingTokenStatus");
  if (!el) return;
  const login = state.settings?.githubLogin;
  if (state.tokenLoaded) {
    el.textContent = login ? `Token cargado (${login})` : "Token cargado en el llavero";
    el.className = "text-[11px] mt-1 text-emerald-400";
  } else if (state.settings?.githubTokenSaved) {
    el.textContent = "Token guardado, pero no cargado en esta sesión";
    el.className = "text-[11px] mt-1 text-amber-400";
  } else {
    el.textContent = "Sin token cargado";
    el.className = "text-[11px] mt-1 text-gray-500";
  }
}

async function checkTokenStatus() {
  const el = $("settingTokenStatus");
  if (!el || !state.tokenLoaded) return;
  el.textContent = "Comprobando token...";
  el.className = "text-[11px] mt-1 text-gray-400";
  try {
    const status = await invoke("get_token_status");
    if (status.valid) {
      el.textContent = status.login ? `Token válido (${status.login})` : "Token válido";
      el.className = "text-[11px] mt-1 text-emerald-400";
    } else if (status.present) {
      el.textContent = status.message || "Token caducado o inválido";
      el.className = "text-[11px] mt-1 text-amber-400";
    } else {
      el.textContent = "Sin token cargado";
      el.className = "text-[11px] mt-1 text-gray-500";
    }
  } catch (err) {
    el.textContent = "Token cargado; no se pudo verificar";
    el.className = "text-[11px] mt-1 text-amber-400";
  }
}

function ensureDaemonFields() {
  if ($("settingDaemon")) return;
  const form = $("settingsForm");
  const buttons = form.querySelector(".pt-3.flex.items-center.justify-end");
  const block = document.createElement("div");
  block.className = "space-y-3 p-2.5 rounded-lg bg-[#1e1e20] border border-calibre-border";
  block.innerHTML = `
    <label class="flex items-start gap-2.5 cursor-pointer">
      <input id="settingDaemon" type="checkbox" class="mt-0.5 rounded accent-emerald-500" />
      <span><span class="block font-medium text-gray-200">Iniciar demonio de sincronización al iniciar sesión</span><span class="block text-[10.5px] text-gray-400">Timer de usuario systemd con aviso diario. No funciona dentro de Flatpak.</span></span>
    </label>
    <div class="flex items-center gap-2">
      <label class="text-gray-300 font-medium">Hora diaria</label>
      <input id="settingDailyTime" type="time" value="09:00" class="bg-[#181819] border border-calibre-border rounded px-2 py-1 text-gray-100 font-mono" />
      <label class="flex items-center gap-1.5 ml-auto text-gray-300"><input id="settingNotifyOnlyUpdates" type="checkbox" class="rounded accent-emerald-500" /> Notificar solo si hay cambios</label>
    </div>
    <p id="daemonStatusText" class="text-[10.5px] text-gray-500"></p>
  `;
  buttons?.parentElement?.insertBefore(block, buttons);
}

async function submitSettings(event) {
  event.preventDefault();
  if (!state.hasLibrary) {
    toast("Abre una biblioteca antes de guardar la configuración.", "warning");
    return;
  }
  const token = $("settingGithubToken").value.trim();
  try {
    const settings = await invoke("save_settings", {
      input: {
        libraryRoot: state.libraryPath || "",
        syncOnStart: false,
        daemonEnabled: $("settingDaemon").checked,
        dailySyncTime: $("settingDailyTime").value || "09:00",
        notifyOnlyUpdates: $("settingNotifyOnlyUpdates").checked,
        zipMode: $("settingZipMode").value,
        githubToken: token ? token : null,
        clearToken: false,
      },
    });
    state.settings = settings;
    state.tokenLoaded = Boolean(settings.githubTokenSaved) || Boolean(token) || state.tokenLoaded;
    state.daemonStatus = await invoke("get_daemon_status");
    closeModal("settingsModal");
    $("localPathDisplay").textContent = state.libraryPath || "Sin biblioteca";
    toast("Configuración guardada.", "success");
    log(`Configuración actualizada. Biblioteca: ${state.libraryPath || "—"}.`, "info");
  } catch (err) {
    toast(String(err), "error");
  }
}

async function browseCloneBase() {
  const path = await invoke("pick_folder", { defaultPath: $("cloneTargetBaseDir").value || null });
  if (path) {
    $("cloneTargetBaseDir").value = path;
    updateClonePreview();
    await addQuickFolder(path);
  }
}

function clearFilters() {
  state.searchQuery = "";
  state.filterType = null;
  state.filterValue = null;
  $("searchInput").value = "";
  renderAll();
}

function toggleFilter(type, value) {
  if (state.filterType === type && state.filterValue === value) {
    state.filterType = null;
    state.filterValue = null;
  } else {
    state.filterType = type;
    state.filterValue = value;
  }
  renderAll();
}

function sortBy(field) {
  if (state.sortField === field) {
    state.sortDirection = state.sortDirection === "asc" ? "desc" : "asc";
  } else {
    state.sortField = field;
    state.sortDirection = field === "stars" || field === "updatedAt" ? "desc" : "asc";
  }
  renderAll();
}

function bindEvents() {
  $("btnOpenLibraryToolbar").addEventListener("click", () => chooseLibrary("open"));
  $("btnCloseLibraryToolbar").addEventListener("click", closeLibrary);
  $("btnCreateLibraryToolbar").addEventListener("click", () => chooseLibrary("create"));
  $("btnAddRepo").addEventListener("click", openAddModal);
  $("btnEditMeta").addEventListener("click", openEditModal);
  $("btnCloneRepo").addEventListener("click", downloadSelected);
  $("btnDeleteRepo").addEventListener("click", openDeleteModal);
  $("btnSyncAll").addEventListener("click", syncAll);
  $("btnSaveZip").addEventListener("click", exportSelected);
  $("btnSettings").addEventListener("click", openSettingsModal);
  $("btnLocalPathBadge").addEventListener("click", openSettingsModal);
  $("btnAutoFillUrl").addEventListener("click", autofill);
  $("btnEditAutoFill").addEventListener("click", editAutoFill);
  $("addRepoForm").addEventListener("submit", submitAdd);
  $("editMetaForm").addEventListener("submit", submitEdit);
  $("btnConfirmDelete").addEventListener("click", confirmDelete);
  $("cloneDirectoryForm").addEventListener("submit", submitDownload);
  $("btnBrowseDirectory").addEventListener("click", browseCloneBase);
  $("cloneTargetBaseDir").addEventListener("input", updateClonePreview);
  $("cloneCreateSubfolder").addEventListener("change", updateClonePreview);
  $("cloneSourceMode").addEventListener("change", updateClonePreview);
  $("btnBackgroundDownload").addEventListener("click", () => {
    state.backgroundOperation = true;
    closeModal("cloneProgressModal");
    toast("La operación continúa en segundo plano.", "info");
  });
  $("btnCancelDownload").addEventListener("click", async () => {
    if (!state.operationId) {
      toast("Todavía no hay una operación activa que cancelar.", "warning");
      return;
    }
    try {
      await invoke("cancel_operation", { operationId: state.operationId });
      $("cloneStepLabel").textContent = "Cancelando...";
      appendProgressLog("Cancelación solicitada.");
    } catch (err) {
      toast(String(err), "error");
    }
  });
  $("quickFoldersList").addEventListener("click", async (event) => {
    const remove = event.target.closest("[data-remove-folder]");
    if (remove) {
      event.stopPropagation();
      try {
        state.settings = await invoke("remove_quick_folder", { path: remove.dataset.removeFolder });
        renderQuickFolders();
      } catch (err) {
        toast(String(err), "error");
      }
      return;
    }
    const button = event.target.closest("[data-folder-path]");
    if (button) {
      $("cloneTargetBaseDir").value = button.dataset.folderPath;
      updateClonePreview();
    }
  });
  $("settingsForm").addEventListener("submit", submitSettings);
  $("setupBrowse").addEventListener("click", async () => {
    const path = await invoke("pick_folder", { defaultPath: $("setupPath").value || null });
    if (path) $("setupPath").value = path;
  });
  $("setupSave").addEventListener("click", saveSetup);
  $("setupOpen").addEventListener("click", setupOpenLibrary);
  $("btnOpenLibrary").addEventListener("click", () => chooseLibrary("open"));
  $("btnCloseLibrary").addEventListener("click", closeLibrary);

  $("searchInput").addEventListener("input", (e) => {
    state.searchQuery = e.target.value;
    renderAll();
  });
  for (const id of ["btnClearSearch", "btnResetAllFilters", "btnEmptyReset", "btnSidebarClear", "btnClearCategoryFilter"]) {
    $(id)?.addEventListener("click", clearFilters);
  }
  $("btnFilterFavorites").addEventListener("click", () => toggleFilter("favorite", "true"));
  $("authorsList").addEventListener("click", (e) => {
    const btn = e.target.closest("[data-filter-author]");
    if (btn) toggleFilter("author", btn.dataset.filterAuthor);
  });
  $("tagsList").addEventListener("click", (e) => {
    const btn = e.target.closest("[data-filter-tag]");
    if (btn) toggleFilter("tag", btn.dataset.filterTag);
  });
  document.querySelectorAll(".sort-header").forEach((th) => th.addEventListener("click", () => sortBy(th.dataset.sort)));
  $("repoTableBody").addEventListener("click", (e) => {
    const fav = e.target.closest("[data-toggle-fav]");
    if (fav) {
      e.stopPropagation();
      toggleFavorite(fav.dataset.toggleFav);
      return;
    }
    const row = e.target.closest("[data-repo-id]");
    if (row) {
      state.selectedRepoId = row.dataset.repoId;
      renderAll();
    }
  });
  $("repoTableBody").addEventListener("dblclick", (e) => {
    const row = e.target.closest("[data-repo-id]");
    if (row) {
      state.selectedRepoId = row.dataset.repoId;
      renderAll();
      openEditModal();
    }
  });
  $("tabReadmePreview").addEventListener("click", () => {
    state.readmeViewMode = "preview";
    applyReadmeMode();
  });
  $("tabReadmeMarkdown").addEventListener("click", () => {
    state.readmeViewMode = "raw";
    applyReadmeMode();
  });
  $("btnCopyReadme").addEventListener("click", async () => {
    if (!state.currentReadme?.raw) return toast("No hay README para copiar.", "warning");
    try {
      await invoke("copy_text", { text: state.currentReadme.raw });
      toast("README copiado.", "success");
    } catch (err) {
      toast(String(err), "error");
    }
  });
  $("btnQuickEditReadme").addEventListener("click", openEditModal);
  $("readmeGithubLink").addEventListener("click", async (e) => {
    e.preventDefault();
    const href = $("readmeGithubLink").getAttribute("href");
    if (href && href !== "#") {
      try { await invoke("open_url", { url: href }); } catch (err) { toast(String(err), "error"); }
    }
  });
  $("btnToggleConsole").addEventListener("click", toggleConsole);
  $("btnCollapseConsole").addEventListener("click", toggleConsole);
  $("btnClearConsole").addEventListener("click", () => { $("activityConsoleOutput").innerHTML = ""; });
  $("btnToggleAuthors").addEventListener("click", () => {
    $("authorsList").classList.toggle("hidden");
    $("authorsChevron").classList.toggle("-rotate-90");
  });
  $("btnToggleTags").addEventListener("click", () => {
    $("tagsList").classList.toggle("hidden");
    $("tagsChevron").classList.toggle("-rotate-90");
  });
  document.querySelectorAll("[data-close-modal]").forEach((btn) => btn.addEventListener("click", () => closeModal(btn.dataset.closeModal)));
  document.querySelectorAll(".fixed.inset-0").forEach((modal) => {
    modal.addEventListener("mousedown", (event) => {
      if (event.target === modal) {
        event.preventDefault();
        event.stopPropagation();
        if (modalStack.length > 0) focusModal(modalStack[modalStack.length - 1]);
      }
    });
  });
  document.addEventListener("keydown", (event) => {
    if (modalStack.length === 0) return;
    const topId = modalStack[modalStack.length - 1];
    if (event.key === "Escape") {
      event.preventDefault();
      if (topId !== "setupModal") closeModal(topId);
      return;
    }
    if (event.key !== "Tab") return;
    const modal = $(topId);
    if (!modal) return;
    const focusable = [...modal.querySelectorAll('button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), a[href]')].filter(
      (el) => el.offsetParent !== null,
    );
    if (focusable.length === 0) {
      event.preventDefault();
      modal.focus();
      return;
    }
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first.focus();
    }
  });
  document.querySelectorAll(".mob-tab-btn").forEach((btn) => btn.addEventListener("click", () => switchMobilePane(btn.dataset.mobTab)));
  initResizers();
  listen("sync-progress", (event) => {
    const p = event.payload || {};
    if (p.operationId) state.operationId = p.operationId;
    if (p.repoName && state.progressRepo !== p.repoName) {
      state.progressRepo = p.repoName;
      state.progressStartedAt = Date.now();
    }
    if (p.phase === "download") {
      const mb = (p.current || 0) / 1048576;
      const totalMb = p.total ? p.total / 1048576 : null;
      const shownPercent = p.percent != null
        ? p.estimated
          ? Math.min(99, Math.max(0, p.percent))
          : Math.min(100, Math.max(0, p.percent))
        : null;
      if (shownPercent != null) {
        $("cloneProgressBar").classList.remove("indeterminate");
        $("cloneProgressBar").style.width = `${shownPercent}%`;
        $("clonePercentLabel").textContent = p.estimated
          ? `~${Math.round(shownPercent)}%`
          : `${Math.round(shownPercent)}%`;
      } else {
        $("cloneProgressBar").classList.add("indeterminate");
        $("clonePercentLabel").textContent = "…";
      }
      const sizeLabel = totalMb
        ? `${mb.toFixed(1)} MB de ${p.estimated ? "~" : ""}${totalMb.toFixed(1)} MB`
        : `${mb.toFixed(1)} MB`;
      const elapsed = state.progressStartedAt
        ? (Date.now() - state.progressStartedAt) / 1000
        : 0;
      const speed = elapsed >= 1 ? mb / elapsed : 0;
      const rateLabel = speed > 0 ? ` · ${speed.toFixed(1)} MB/s` : "";
      const timeLabel = elapsed > 0 ? ` · ${formatDuration(elapsed)}` : "";
      $("cloneStepLabel").textContent = `Descargando ${sizeLabel}${rateLabel}${timeLabel}${p.estimated ? " (aprox.)" : ""}`;
      if (p.repoName) $("cloneModalTitle").textContent = `Descargando ${p.repoName}...`;
      const now = Date.now();
      if (now - state.lastProgressLogAt >= 800) {
        state.lastProgressLogAt = now;
        const pct = shownPercent != null ? ` (${p.estimated ? "~" : ""}${Math.round(shownPercent)}%)` : "";
        const progressLine = `Descargando ${sizeLabel}${pct}${rateLabel}${timeLabel}`;
        appendProgressLog(progressLine);
        log(progressLine, "info");
      }
    } else {
      if (p.message) {
        $("cloneStepLabel").textContent = p.message;
        appendProgressLog(p.message);
        log(p.message, "info");
      }
    }
  }).catch(() => {});
  listen("sync-finished", () => refreshRepos().catch(() => {})).catch(() => {});
  listen("open-sync", () => syncAll()).catch(() => {});
}

function toggleConsole() {
  state.consoleCollapsed = !state.consoleCollapsed;
  const panel = $("activityConsolePanel");
  const output = $("activityConsoleOutput");
  const icon = $("btnCollapseConsole")?.querySelector("svg");
  if (state.consoleCollapsed) {
    panel.classList.remove("h-36");
    panel.classList.add("h-7");
    output.classList.add("hidden");
    icon?.classList.add("rotate-180");
  } else {
    panel.classList.remove("h-7");
    panel.classList.add("h-36");
    output.classList.remove("hidden");
    icon?.classList.remove("rotate-180");
  }
}

function switchMobilePane(pane) {
  const panes = { tags: $("paneTags"), table: $("paneTable"), readme: $("paneReadme") };
  const tabs = { tags: $("mobTabTags"), table: $("mobTabTable"), readme: $("mobTabReadme") };
  for (const [key, el] of Object.entries(panes)) {
    if (!el) continue;
    if (key === pane) {
      el.classList.remove("hidden");
      el.classList.add("flex");
    } else {
      el.classList.add("hidden");
      el.classList.remove("flex");
    }
  }
  for (const [key, tab] of Object.entries(tabs)) {
    if (!tab) continue;
    if (key === pane) tab.className = "mob-tab-btn flex-1 py-2 text-center border-b-2 border-blue-500 text-blue-400 bg-white/5";
    else tab.className = "mob-tab-btn flex-1 py-2 text-center border-b-2 border-transparent text-gray-400";
  }
}

function initResizers() {
  const workspace = $("workspaceContainer");
  const paneTags = $("paneTags");
  const paneReadme = $("paneReadme");
  const left = $("resizerLeft");
  const right = $("resizerRight");
  let active = null;
  left?.addEventListener("mousedown", () => { active = "left"; left.classList.add("resizing"); document.body.style.cursor = "col-resize"; });
  right?.addEventListener("mousedown", () => { active = "right"; right.classList.add("resizing"); document.body.style.cursor = "col-resize"; });
  document.addEventListener("mousemove", (e) => {
    if (!active) return;
    const rect = workspace.getBoundingClientRect();
    if (active === "left") paneTags.style.width = `${Math.max(200, Math.min(420, e.clientX - rect.left))}px`;
    if (active === "right") paneReadme.style.width = `${Math.max(250, Math.min(680, rect.right - e.clientX))}px`;
  });
  document.addEventListener("mouseup", () => {
    if (!active) return;
    left?.classList.remove("resizing");
    right?.classList.remove("resizing");
    document.body.style.cursor = "";
    active = null;
  });
}

async function init() {
  window.addEventListener("error", (event) => {
    log(`Error JS: ${event.message}`, "error");
  });
  window.addEventListener("unhandledrejection", (event) => {
    log(`Error JS: ${event.reason}`, "error");
  });
  if (!invoke) {
    document.body.innerHTML = `<div style="padding:2rem;color:#f87171;font-family:system-ui">AKG Repositeca debe ejecutarse dentro de Tauri. No se encontró la API de Tauri.</div>`;
    return;
  }
  bindEvents();
  try {
    await loadAppState();
    log("AKG Repositeca v1.1.6 inicializada.", "info");
  } catch (err) {
    toast(String(err), "error");
    log(String(err), "error");
  }
  if (window.lucide) window.lucide.createIcons();
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", init);
} else {
  init();
}
