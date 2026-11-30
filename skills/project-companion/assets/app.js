const $ = (selector, root = document) => root.querySelector(selector);
const state = { projects: [], project: null, session: null, info: null, doc: null, diagram: null, tab: 'architecture', guidanceTimer: null, guidanceSocket: null, guidanceSocketKey: '', guidanceSocketRetry: 0, statsLoading: false, mcpStatsLoading: false, serverStats: null, showDashboardPolling: localStorage.getItem('project-companion-show-dashboard-polling') === 'true', showBrowserNoise: localStorage.getItem('project-companion-show-browser-noise') === 'true', showMcpProbes: localStorage.getItem('project-companion-show-mcp-probes') === 'true' };
const annotationState = { path: '', title: '', width: 0, height: 0, strokes: [], active: null, enabled: false };
const esc = (value) => String(value ?? '').replace(/[&<>"']/g, (c) => ({ '&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;' })[c]);
const basePath = location.pathname.startsWith('/experimental') ? '/experimental' : '';
const apiPath = (path) => basePath + path;
const urlFor = (project, route, session = state.session) => apiPath(`/api/project/${encodeURIComponent(project.id)}/${route}${session ? `${route.includes('?') ? '&' : '?'}session=${encodeURIComponent(session.id)}` : ''}`);
function toast(text) { const el = $('#toast'); el.textContent = text; el.classList.add('visible'); clearTimeout(toast.timer); toast.timer = setTimeout(() => el.classList.remove('visible'), 2200); }
async function authorizedFetch(url, options = {}) {
  return fetch(url, options);
}
async function json(url, options) { const response = await authorizedFetch(url, options); const data = await response.json(); if (!response.ok) throw new Error(data.error || response.statusText); return data; }
async function secureImage(img, url) { try { const response = await authorizedFetch(url); if (!response.ok) throw Error('Image unavailable'); img.src = URL.createObjectURL(await response.blob()); } catch (e) { img.alt = e.message; } }
function renderMarkdown(text) {
  const lines = String(text || '').split(/\r?\n/); let out = ''; let inCode = false; let code = []; let list = null; let paragraph = [];
  const flushParagraph = () => { if (paragraph.length) { out += `<p>${inline(paragraph.join(' '))}</p>`; paragraph = []; } };
  const flushList = () => { if (list) { out += `</${list}>`; list = null; } };
  for (const line of lines) {
    if (/^```/.test(line.trim())) { flushParagraph(); flushList(); if (inCode) { out += `<pre><code>${esc(code.join('\n'))}</code></pre>`; code = []; } inCode = !inCode; continue; }
    if (inCode) { code.push(line); continue; }
    const heading = line.match(/^(#{1,4})\s+(.*)$/);
    if (heading) { flushParagraph(); flushList(); const n = Math.min(4, heading[1].length); out += `<h${n}>${inline(heading[2])}</h${n}>`; continue; }
    const bullet = line.match(/^\s*[-*+]\s+(.*)$/); const ordered = line.match(/^\s*\d+\.\s+(.*)$/);
    if (bullet || ordered) { flushParagraph(); const nextList = ordered ? 'ol' : 'ul'; if (list !== nextList) { flushList(); list = nextList; out += `<${list}>`; } out += `<li>${inline((bullet || ordered)[1])}</li>`; continue; }
    if (!line.trim()) { flushParagraph(); flushList(); continue; }
    paragraph.push(line.trim());
  }
  flushParagraph(); flushList(); if (inCode) out += `<pre><code>${esc(code.join('\n'))}</code></pre>`;
  return out;
}
function inline(text) {
  let safe = esc(text);
  safe = safe.replace(/`([^`]+)`/g, '<code>$1</code>');
  safe = safe.replace(/\[([^\]]+)\]\(([^)]+)\)/g, (_m, label, href) => /^https?:|^#|^\/api\//.test(href) ? `<a href="${href}" target="_blank" rel="noreferrer">${label}</a>` : label);
  safe = safe.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
  safe = safe.replace(/\*([^*]+)\*/g, '<em>$1</em>');
  return safe;
}
function setTab(tab) {
  if (tab === 'stats' && state.tab !== 'stats') state.returnTabAfterStats = state.tab;
  if (tab === 'stats' && state.tab === 'stats') tab = state.returnTabAfterStats || 'architecture';
  state.tab = tab;
  document.body.classList.toggle('server-stats-mode', tab === 'stats');
  document.querySelectorAll('.tab').forEach((b) => b.classList.toggle('active', b.dataset.tab === tab));
  document.querySelectorAll('.view').forEach((v) => v.classList.toggle('active', v.id === `view-${tab}`));
  const statsButton = $('#server-stats-button');
  statsButton?.classList.toggle('active', tab === 'stats');
  if (statsButton) {
    statsButton.setAttribute('aria-label', tab === 'stats' ? 'Return to project view' : 'Open server stats');
    statsButton.title = tab === 'stats' ? 'Return to project view' : 'Open server stats';
    statsButton.querySelector('.server-stats-label').textContent = tab === 'stats' ? 'Project view' : 'Server stats';
  }
  $('#session-label').textContent = tab === 'stats' ? 'SERVICE INSPECTION' : (state.session ? `${state.session.label || state.session.branch}  /  ${state.session.root || ''}` : 'SHARED LOCAL WORKSPACE');
  $('#project-title').textContent = tab === 'stats' ? 'Project Companion service' : (state.project?.name || 'Project Companion');
  $('#branch-chip').hidden = tab === 'stats';
  $('#mcp-status').hidden = tab === 'stats';
  updateHash();
  if (tab === 'guidance') loadGuidance();
  if (tab === 'stats') renderStats();
  if (tab === 'mcp-stats') renderMcpStats();
}
function updateHash() {
  if (state.project && state.session) history.replaceState(null, '', `#${encodeURIComponent(state.project.id)}/${encodeURIComponent(state.session.id)}/${state.tab}`);
}
function projectGlyph(name) { return (name || 'P').trim().slice(0, 1).toUpperCase(); }
function projectConnectionState(project) {
  const kinds=(project.sessions||[]).map((session)=>pollView(session).kind);
  if(!kinds.length)return 'red';
  if(kinds.every((kind)=>kind==='connected'))return 'green';
  if(kinds.some((kind)=>['connected','slow','waiting','late'].includes(kind)) || (project.sessions||[]).some((session)=>wakeLabel(session)==='Wake running'))return 'yellow';
  return 'red';
}
function projectConnectionTitle(project) {
  const sessions=project.sessions||[]; const kinds=sessions.map((session)=>pollView(session).kind);
  const connected=kinds.filter((kind)=>kind==='connected').length;
  const delayed=kinds.filter((kind)=>['slow','waiting','late'].includes(kind)).length;
  const disconnected=kinds.length-connected-delayed;
  return `${project.name}: ${connected} connected, ${delayed} delayed or overdue, ${disconnected} disconnected`;
}
function durationLabel(ms) { const seconds=Math.max(0,Math.ceil(ms/1000)); if(seconds<60)return `${seconds}s`; if(seconds<3600)return `${Math.ceil(seconds/60)}m`; return `${Math.floor(seconds/3600)}h ${Math.ceil((seconds%3600)/60)}m`; }
function formatBytes(bytes) { const value=Number(bytes)||0; if(value<1024)return `${value} B`; if(value<1048576)return `${(value/1024).toFixed(1)} KB`; return `${(value/1048576).toFixed(1)} MB`; }
function pollView(session, now=Date.now()) {
  const c=session?.mcpConnection||{}; const connected=c.status==='connected'; const last=Date.parse(c.lastGuidancePoll||''); const rawInterval=Number(c.nextPollAfterMs); const interval=Number.isFinite(rawInterval)?rawInterval:15000;
  if(session?.wake_command && interval===0)return connected?{kind:'connected',primary:'Connected · polling off',secondary:'Wake command ready · no scheduled MCP calls'}:{kind:'disconnected',primary:'Disconnected · wake ready',secondary:'Polling off · command starts a chat turn'};
  const next=Date.parse(c.nextPollAt||'') || (Number.isFinite(last)?last+interval:NaN);
  if(!connected)return {kind:'disconnected',primary:'Disconnected',secondary:Number.isFinite(last)?`Last poll ${durationLabel(now-last)} ago`:'No poll received yet'};
  if(!Number.isFinite(last))return {kind:'waiting',primary:'Connected · waiting for first poll',secondary:'Last poll unavailable'};
  if(!Number.isFinite(next))return {kind:'waiting',primary:'Connected · poll schedule unknown',secondary:`Last poll ${durationLabel(now-last)} ago`};
  const remaining=next-now; const grace=Math.max(10000,interval*.5);
  if(remaining < -grace)return {kind:'failed',primary:`Poll missed · ${durationLabel(-remaining)} late`,secondary:`Last poll ${durationLabel(now-last)} ago`};
  if(remaining < 0)return {kind:'late',primary:`Poll overdue · ${durationLabel(-remaining)}`,secondary:`Last poll ${durationLabel(now-last)} ago`};
  const slow=interval>=120000;
  return {kind:slow?'slow':'connected',primary:`Connected · next poll ${durationLabel(remaining)}`,secondary:`Last poll ${durationLabel(now-last)} ago`};
}
function mcpStatusTitle(session) { const view=pollView(session); const last=session?.mcpConnection?.lastActivity; return `${view.primary} · ${view.secondary}${last?` · last MCP activity ${new Date(last).toLocaleString()}`:''}`; }
function wakeLabel(session) { if(!session?.wake_command)return session?.wake_supported===false?'Wake unsupported':'No wake command'; const result=session.last_wake_result||''; if(result.startsWith('Wake process started'))return 'Wake running'; if(result.startsWith('Wake command accepted')||result.includes('exited successfully'))return 'Wake OK'; if(!result)return 'Wake ready'; return 'Wake failed'; }
function notificationLabel(session) { const sent=Date.parse(session?.last_notification_sent||''); const failed=session?.last_notification_error; if(Number.isFinite(sent))return `MCP notice sent ${durationLabel(Date.now()-sent)} ago`; if(failed?.startsWith('No connected MCP notification stream'))return 'No MCP stream'; if(failed)return 'MCP notice failed'; return 'No MCP notice yet'; }
function renderMcpStatus() { const el=$('#mcp-status'); if(!el||!state.session)return; const view=pollView(state.session); el.className=`mcp-status ${view.kind}`; el.textContent=state.session?.wake_command&&Number(state.session?.mcpConnection?.nextPollAfterMs)===0?(view.kind==='connected'?'MCP · wake on demand':'MCP disconnected · wake ready'):view.kind==='connected'?`MCP · ${view.primary.split('next poll ')[1]}`:view.kind==='slow'?`MCP · ${view.primary.split('next poll ')[1]}`:view.kind==='waiting'?'MCP · waiting':view.kind==='late'?'Poll overdue':view.kind==='failed'?'Poll missed':'MCP disconnected'; el.title=mcpStatusTitle(state.session); }
function updatePollLabels() { document.querySelectorAll('[data-poll-session]').forEach((row)=>{ const project=state.projects.find((p)=>p.id===row.dataset.pollProject); const session=project?.sessions?.find((s)=>s.id===row.dataset.pollSession); if(!session)return; const view=pollView(session); const primary=row.querySelector('.session-poll-primary'); primary.className=`session-poll-primary ${view.kind}`; primary.textContent=view.primary; row.querySelector('.session-poll-secondary').textContent=`${view.secondary} · ${wakeLabel(session)} · ${notificationLabel(session)}`; const dot=row.querySelector('.connection-dot'); if(dot)dot.className=`connection-dot ${view.kind}`; row.title=`${mcpStatusTitle(session)} · ${wakeLabel(session)} · ${notificationLabel(session)}${session.last_notification_error?` · ${session.last_notification_error}`:''}`; }); }
function renderProjectRail() {
  const rail = $('#project-list');
  if (!state.projects.length) { rail.innerHTML = '<div class="project-meta" style="padding:8px 10px;line-height:1.5">No chats registered yet.<br><br>Register one with the skill command.</div>'; return; }
  rail.innerHTML = state.projects.map((project) => {
    const sessions = [...(project.sessions || [])].sort((a,b) => (b.lastSeen || '').localeCompare(a.lastSeen || ''));
    return `<div class="project-group"><button class="project-entry ${state.project?.id === project.id ? 'active' : ''}" data-project="${esc(project.id)}" data-initial="${esc(projectGlyph(project.name))}" data-health="${projectConnectionState(project)}" aria-label="${esc(projectConnectionTitle(project))}" title="${esc(projectConnectionTitle(project))}"><span class="project-name">${esc(project.name)}</span><span class="project-meta">${sessions.length} ${sessions.length === 1 ? 'chat' : 'chats'}</span></button>${state.project?.id === project.id ? `<div class="session-list">${sessions.map((session) => { const view=pollView(session); const label=session.label || session.branch || session.id; return `<button class="session-entry ${state.session?.id === session.id ? 'active' : ''}" data-session="${esc(session.id)}" data-poll-project="${esc(project.id)}" data-poll-session="${esc(session.id)}" title="${esc(mcpStatusTitle(session))}"><span class="session-entry-top"><span class="session-entry-label">${esc(label)}</span><span class="connection-dot ${view.kind}" aria-label="${esc(view.primary)}"></span></span><span class="session-poll-primary ${view.kind}">${esc(view.primary)}</span><span class="session-poll-secondary">${esc(`${view.secondary} · ${wakeLabel(session)}`)}</span></button>`; }).join('')}</div>` : ''}</div>`;
  }).join('');
  rail.querySelectorAll('[data-project]').forEach((b) => b.onclick = () => chooseProject(b.dataset.project));
  rail.querySelectorAll('[data-session]').forEach((b) => b.onclick = () => chooseSession(b.dataset.session));
  updatePollLabels();
}
async function loadRegistry(initialHash = true) {
  const registry = await json(apiPath('/api/projects')); state.projects = registry.projects || [];
  renderProjectRail();
  if (!state.projects.length) { renderEmpty(); return; }
  const parts = initialHash ? decodeURIComponent(location.hash.slice(1)).split('/') : [];
  const p = state.projects.find((x) => x.id === parts[0]) || [...state.projects].sort((a,b) => ((b.sessions?.[0]?.lastSeen || '').localeCompare(a.sessions?.[0]?.lastSeen || '')))[0];
  if (!p) return renderEmpty();
  const sessions = [...(p.sessions || [])].sort((a,b) => (b.lastSeen || '').localeCompare(a.lastSeen || ''));
  const s = sessions.find((x) => x.id === parts[1]) || sessions[0];
  if (s) await chooseProject(p.id, s.id, parts[2] || 'architecture');
}
function renderEmpty() {
  $('#project-title').textContent = 'Project Companion'; $('#session-label').textContent = 'SHARED LOCAL WORKSPACE'; $('#branch-chip').textContent = 'No project registered';
  document.querySelectorAll('.view').forEach((v) => v.innerHTML = '');
  $('#view-architecture').innerHTML = `<div class="empty-project"><div class="brand-mark" style="margin:0 auto 20px">PC</div><h2>Register a project chat</h2><p>Each Codex work session registers its repository once. Projects stay together in the left rail, and each session gets its own guidance inbox and working context.</p><p class="subtle">Run the <span class="kbd">project-companion</span> skill in a project chat to attach it here.</p></div>`;
}
async function chooseProject(projectId, sessionId, tab = state.tab) {
  const project = state.projects.find((p) => p.id === projectId); if (!project) return;
  if (state.project?.id !== projectId || state.session?.id !== sessionId) { clearTimeout(state.guidanceTimer); state.guidanceSocket?.close(); state.guidanceSocket = null; state.guidanceSocketKey = ''; }
  state.project = project;
  const sorted = [...(project.sessions || [])].sort((a,b) => (b.lastSeen || '').localeCompare(a.lastSeen || ''));
  state.session = sorted.find((s) => s.id === sessionId) || sorted[0] || null;
  renderProjectRail();
  if (!state.session) return renderEmpty();
  await loadProject(tab);
}
async function chooseSession(sessionId) { await chooseProject(state.project.id, sessionId, state.tab); }
async function loadProject(tab = state.tab) {
  if (!state.project || !state.session) return;
  try {
    state.info = await json(urlFor(state.project, 'info'));
    $('#project-title').textContent = state.project.name;
    $('#session-label').textContent = `${basePath ? 'EXPERIMENTAL · ' : ''}${state.session.label || state.session.branch}  /  ${state.session.root || ''}`;
    $('#branch-chip').textContent = `${state.info.branch || state.session.branch || 'working copy'} · ${state.info.head || state.session.head || ''}`;
    state.session.mcpConnection=state.info.mcpConnection || state.session.mcpConnection; renderMcpStatus();
    renderArchitecture(); await renderDesign(); await renderTodo();
    if (tab === 'guidance') await loadGuidance();
    setTab(tab); renderProjectRail();
  } catch (error) { toast(`Could not load project: ${error.message}`); }
}
function renderArchitecture() {
  const info = state.info; const docs = info.docs || []; const diagrams = info.diagrams || [];
  const selectedDoc = docs.includes(state.doc) ? state.doc : (docs.find((d) => /ARCHITECTURE_OVERVIEW|ARCHITECTURE\.md/i.test(d)) || docs[0]); state.doc = selectedDoc || '';
  $('#view-architecture').innerHTML = `<div class="view-heading"><div><div class="eyebrow small">SYSTEM ARCHITECTURE</div><h2>Architecture</h2><p>Architecture and key project documents. Select a file to read it; Mermaid diagrams render inline.</p></div><span class="count-pill">${diagrams.filter(d => d.svg).length} SVG diagrams</span></div><article class="card architecture-document"><div class="card-header"><h3>${docs.length ? `<select id="architecture-doc-select" class="select">${docs.map(d => `<option value="${esc(d)}" ${d === state.doc ? 'selected' : ''}>${esc(d)}</option>`).join('')}</select>` : 'Architecture document'}</h3></div><div id="doc-content" class="markdown">Loading…</div></article><article class="card architecture-guidance"><div class="card-header"><h3>Architecture guidance</h3><span class="project-meta">Routed to this chat session</span></div><div class="card-body"><div class="guidance-inline"><input class="text-input" id="architecture-guidance-input" placeholder="Add a design constraint, correction, or question…"><button class="primary-button" id="send-architecture-guidance">Send guidance</button></div><div class="project-meta" style="margin-top:8px">Saved in this session’s local inbox; the Codex chat reads it on its next project turn.</div></div></article>`;
  $('#architecture-doc-select')?.addEventListener('change', async (e) => { state.doc = e.target.value; await loadDoc(); });
  $('#send-architecture-guidance')?.addEventListener('click', () => postGuidance($('#architecture-guidance-input').value, 'architecture').then(() => { $('#architecture-guidance-input').value = ''; toast('Architecture guidance saved'); }));
  loadDoc();
}
async function loadDoc() {
  const target = $('#doc-content'); if (!target || !state.doc) return;
  try { const response = await authorizedFetch(urlFor(state.project, `doc?name=${encodeURIComponent(state.doc)}`)); if (!response.ok) throw Error('Document unavailable'); target.innerHTML = renderArchitectureMarkdown(await response.text(), state.doc); target.querySelectorAll('[data-inline-diagram]').forEach((img) => { const diagram = state.info.diagrams.find(d => d.id === img.dataset.inlineDiagram); if (diagram?.svg) secureImage(img, urlFor(state.project, `diagram?id=${encodeURIComponent(diagram.id)}`)); }); }
  catch (e) { target.textContent = e.message; }
}
function renderArchitectureMarkdown(markdown, doc) {
  const diagrams = (state.info?.diagrams || []).filter(d => d.doc === doc); let index = 0;
  return String(markdown).split(/(```mermaid\s*\n[\s\S]*?```)/g).map((part) => {
    if (!/^```mermaid/i.test(part.trim())) return renderMarkdown(part);
    const diagram = diagrams[index++]; if (!diagram?.svg) return `<pre><code>${esc(part.replace(/^```mermaid\s*\n|```$/g,''))}</code></pre>`;
    return `<figure class="inline-diagram"><img data-inline-diagram="${esc(diagram.id)}" alt="${esc(diagram.title)} diagram"><figcaption>${esc(diagram.title)}</figcaption></figure>`;
  }).join('');
}
async function loadDiagram() {
  const stage = $('#diagram-stage'); if (!stage || !state.diagram) { if (stage) stage.innerHTML = '<div class="empty-state">No Mermaid diagrams in the registered project documentation.</div>'; return; }
  const diagram = state.info.diagrams.find(d => d.id === state.diagram); if (!diagram) return;
  if (diagram.svg) { stage.innerHTML = `<img alt="${esc(diagram.title)} SVG diagram">`; secureImage(stage.querySelector('img'), urlFor(state.project, `diagram?id=${encodeURIComponent(diagram.id)}`)); }
  else { const result = await json(urlFor(state.project, `diagram?id=${encodeURIComponent(diagram.id)}`)); stage.innerHTML = `<pre class="diagram-source">${esc(result.source)}</pre>`; }
}
async function renderDesign() {
  const shots = state.info.screenshots || [];
  let feedback = [];
  let feedbackError = '';
  try {
    const route = apiPath(`/api/project/${encodeURIComponent(state.project.id)}/guidance/${encodeURIComponent(state.session.id)}`);
    const result = await json(route);
    feedback = (result.items || []).filter((item) => item.category === 'ui-design' && item.annotation).sort((a,b) => (b.createdAt || b.created_at || '').localeCompare(a.createdAt || a.created_at || ''));
  } catch (error) { feedbackError = error.message; }
  const requestCards = feedback.map((item) => {
    const parts = String(item.text || '').split(/\n\n/);
    const note = parts.slice(1).join('\n\n').trim() || item.text || 'No written note';
    const date = item.createdAt || item.created_at;
    return `<article class="annotation-request-card"><div class="annotation-request-copy"><div class="annotation-request-meta"><strong>UI feedback</strong><time>${date ? esc(new Date(date).toLocaleString()) : ''}</time></div><p>${esc(note)}</p><div class="shot-path">${esc(item.annotation.path)}</div><button class="secondary-button annotation-open-button" data-open-annotation="${esc(item.id)}">Open marked screenshot</button></div>${renderAnnotationPreview(item.annotation,item.id)}</article>`;
  }).join('');
  const feedbackSection = `<section class="annotation-requests"><div class="annotation-requests-heading"><h3>Annotation requests</h3><span class="count-pill">${feedback.length}</span></div>${feedbackError ? `<div class="empty-state">Could not load annotation requests: ${esc(feedbackError)}</div>` : feedback.length ? `<div class="annotation-request-list">${requestCards}</div>` : '<p class="project-meta annotation-empty">No screenshot annotations yet.</p>'}</section>`;
  $('#view-design').innerHTML = `<div class="view-heading"><div><div class="eyebrow small">REAL BUILD EVIDENCE</div><h2>UI Design</h2><p>Open a screenshot to mark an area and send specific feedback.</p></div><span class="count-pill">${shots.length} screenshots</span></div>${feedbackSection}${shots.length ? `<div class="gallery-toolbar"><span class="subtle">Sorted by file path</span></div><div class="screenshot-grid">${shots.map((s) => `<article class="shot-card" data-shot="${esc(s.path)}" data-title="${esc(s.title)}"><div class="shot-image"><img loading="lazy" data-image-path="${esc(s.path)}" alt="${esc(s.title)}"></div><div class="shot-caption"><div class="shot-title">${esc(s.title)}</div><div class="shot-path">${esc(s.path)}</div></div></article>`).join('')}</div>` : `<div class="empty-state">No screenshots found in this project’s recognized evidence folders. The dashboard will not substitute mockups for actual build screenshots.</div>`}`;
  const view = $('#view-design');
  view.querySelectorAll('[data-image-path]').forEach((img) => secureImage(img, urlFor(state.project, `screenshot?path=${encodeURIComponent(img.dataset.imagePath)}`)));
  view.querySelectorAll('[data-annotation-image]').forEach((img) => secureImage(img, urlFor(state.project, `screenshot?path=${encodeURIComponent(img.dataset.annotationImage)}`)));
  view.querySelectorAll('[data-shot]').forEach((card) => card.onclick = () => openLightbox(card.dataset.shot, card.dataset.title));
  const openFeedback = (id) => { const item = feedback.find((entry) => entry.id === id); if (item?.annotation) openLightbox(item.annotation.path,item.annotation.title || item.annotation.path,item.annotation); };
  view.querySelectorAll('[data-annotation-id]').forEach((preview) => { preview.onclick = () => openFeedback(preview.dataset.annotationId); preview.onkeydown = (event) => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); openFeedback(preview.dataset.annotationId); } }; });
  view.querySelectorAll('[data-open-annotation]').forEach((button) => button.onclick = () => openFeedback(button.dataset.openAnnotation));
  ensureGuidanceSocket();
}
function openLightbox(rel, title, existingAnnotation = null) { const image = $('#lightbox-image'); annotationState.path = rel; annotationState.title = title; annotationState.width = 0; annotationState.height = 0; annotationState.strokes = Array.isArray(existingAnnotation?.strokes) ? existingAnnotation.strokes.map((stroke) => stroke.map((p) => ({x:Number(p.x),y:Number(p.y)})).filter((p) => Number.isFinite(p.x)&&Number.isFinite(p.y))) : []; annotationState.active = null; setAnnotationMode(false); $('#annotation-note').value = ''; image.onload = () => { annotationState.width = image.naturalWidth; annotationState.height = image.naturalHeight; drawAnnotation(); }; $('#lightbox-caption').textContent = `${title} · ${rel}`; $('#lightbox').classList.remove('hidden'); secureImage(image, urlFor(state.project, `screenshot?path=${encodeURIComponent(rel)}`)); }
function closeLightbox() { $('#lightbox').classList.add('hidden'); $('#lightbox-image').src = ''; $('#annotation-note').value = ''; annotationState.path = ''; annotationState.title = ''; annotationState.strokes = []; annotationState.active = null; drawAnnotation(); }
function setAnnotationMode(enabled) { annotationState.enabled = enabled; const lightbox = $('#lightbox'); const button = $('#annotation-mode-toggle'); const hint = $('#annotation-mode-hint'); lightbox.classList.toggle('annotation-mode', enabled); button?.setAttribute('aria-pressed', String(enabled)); if (button) button.textContent = enabled ? 'Drawing on' : 'Draw annotation'; if (hint) hint.textContent = enabled ? 'Draw on the screenshot. Turn drawing off to pinch zoom.' : 'Pinch to zoom. Turn on drawing to mark an area.'; }
function drawAnnotation() {
  const canvas = $('#annotation-canvas'); const stage = $('.annotation-stage'); if (!canvas || !stage) return;
  const rect = stage.getBoundingClientRect(); const dpr = window.devicePixelRatio || 1;
  canvas.width = Math.max(1, Math.round(rect.width * dpr)); canvas.height = Math.max(1, Math.round(rect.height * dpr));
  const ctx = canvas.getContext('2d'); ctx.setTransform(dpr, 0, 0, dpr, 0, 0); ctx.clearRect(0, 0, rect.width, rect.height);
  ctx.strokeStyle = '#ff3038'; ctx.lineWidth = Math.max(3, rect.width / 220); ctx.lineCap = 'round'; ctx.lineJoin = 'round';
  for (const stroke of annotationState.strokes) { if (!stroke.length) continue; ctx.beginPath(); ctx.moveTo(stroke[0].x * rect.width, stroke[0].y * rect.height); for (const point of stroke.slice(1)) ctx.lineTo(point.x * rect.width, point.y * rect.height); if (stroke.length === 1) ctx.lineTo(stroke[0].x * rect.width + .1, stroke[0].y * rect.height + .1); ctx.stroke(); }
}
function annotationPoint(event) { const rect = $('#annotation-canvas').getBoundingClientRect(); return { x: Math.max(0, Math.min(1, (event.clientX - rect.left) / rect.width)), y: Math.max(0, Math.min(1, (event.clientY - rect.top) / rect.height)) }; }
function annotationBounds(strokes) { const points = strokes.flat(); if (!points.length) return null; return {x0:Math.min(...points.map(p=>p.x)),y0:Math.min(...points.map(p=>p.y)),x1:Math.max(...points.map(p=>p.x)),y1:Math.max(...points.map(p=>p.y))}; }
async function sendUIFeedback() {
  const note = $('#annotation-note').value.trim(); if (!note) return toast('Describe the marked area first');
  if (!annotationState.strokes.length) return toast('Draw a mark on the screenshot first');
  const image = $('#lightbox-image'); const width = image.naturalWidth || annotationState.width; const height = image.naturalHeight || annotationState.height; const bounds = annotationBounds(annotationState.strokes);
  const pct = (v) => `${Math.round(v * 100)}%`; const text = `UI feedback on screenshot “${annotationState.title}” (${annotationState.path}). Marked area: x ${pct(bounds.x0)}–${pct(bounds.x1)}, y ${pct(bounds.y0)}–${pct(bounds.y1)}.\n\n${note}`;
  const annotation = { path: annotationState.path, title: annotationState.title, width, height, strokes: annotationState.strokes.map((stroke) => stroke.map((p) => ({x:p.x,y:p.y}))) };
  try { await postGuidance(text, 'ui-design', annotation); closeLightbox(); if (state.tab === 'design') await renderDesign(); toast('UI feedback sent with screenshot mark'); }
  catch (error) { toast(`Could not send UI feedback: ${error.message}`); }
}
function parseLedger(markdown) {
  const activeStart = markdown.indexOf('## Active'); const doneStart = markdown.indexOf('## Done evidence');
  const activeText = activeStart >= 0 ? markdown.slice(activeStart, doneStart > activeStart ? doneStart : undefined) : '';
  const doneText = doneStart >= 0 ? markdown.slice(doneStart) : '';
  const blocks = (section) => {
    const lines = section.split(/\r?\n/); const result = []; let current = null;
    for (const line of lines) {
      if (/^##\s/.test(line)) { if (current) result.push(current); current = null; continue; }
      if (/^-\s/.test(line)) { if (current) result.push(current); current = { lines: [line.slice(2)] }; }
      else if (current && /^\s/.test(line)) current.lines.push(line.trim());
    }
    if (current) result.push(current);
    return result.map((b) => {
      const text = b.lines.join(' ').replace(/\s+/g,' ').trim();
      const titleMatch = text.match(/^\*\*(.+?)\*\*/); const statusMatch = text.match(/Status:\s*`([^`]+)`/i);
      const priorityMatch = text.match(/Priority:\s*`?(P[0-3])`?/i);
      return { title: titleMatch ? titleMatch[1].replace(/\s*\([^)]*\)\s*$/,'') : text.slice(0,100), text, status: statusMatch?.[1]?.toLowerCase() || '', priority: priorityMatch?.[1]?.toUpperCase() || 'P2', next: (text.match(/(?:Remaining|Next):\s*([^.;]+)/i) || [])[1] || '' };
    });
  };
  const active = blocks(activeText); const completed = blocks(doneText).filter(x => x.title || x.text).slice(0,20);
  const doing = active.filter(x => /in progress|review|blocked/.test(x.status));
  const queued = active.filter(x => /queued/.test(x.status));
  const rank = {P0:0,P1:1,P2:2,P3:3};
  const next = [...queued, ...active.filter(x => x.next).map(x => ({...x, sourceTitle:x.title, title:`Next · ${x.title}`, text:x.next, status:'next'}))].sort((a,b)=>(rank[a.priority]??2)-(rank[b.priority]??2));
  const done = [...active.filter(x => x.status === 'done'), ...completed].slice(0,24);
  const unclassified = active.filter(x => !/in progress|review|blocked|queued|done/.test(x.status));
  next.push(...unclassified.map(x => ({...x, status:'needs triage'})));
  return { doing, next, done };
}
function todoCard(item, i, kind) {
  const description = item.next || item.text.replace(/^\*\*.+?\*\*\s*[—-]\s*/, '').slice(0,380);
  return `<article class="todo-card"><div class="todo-title"><span class="status-dot ${kind === 'done' ? 'status-done' : kind === 'next' ? 'status-queued' : ''}"></span>${esc(item.title || `Ledger item ${i + 1}`)}</div><div class="todo-description">${esc(description)}${item.text.length > 380 && !item.next ? '…' : ''}</div><div class="todo-meta"><span>${esc(item.status || kind)}</span>${kind === 'next' ? `<label class="priority-inline">Priority <select class="select priority-select" data-todo-title="${esc(item.sourceTitle || item.title)}"><option value="P0" ${item.priority === 'P0' ? 'selected' : ''}>P0</option><option value="P1" ${item.priority === 'P1' ? 'selected' : ''}>P1</option><option value="P2" ${item.priority === 'P2' ? 'selected' : ''}>P2</option><option value="P3" ${item.priority === 'P3' ? 'selected' : ''}>P3</option></select></label>` : `<span>${esc(item.priority || 'P2')}</span>`}</div></article>`;
}
async function renderTodo() {
  const view = $('#view-todo');
  try {
    const data = await json(urlFor(state.project, 'todos')); const parsed = parseLedger(data.markdown || ''); const counts = [parsed.doing.length, parsed.next.length, parsed.done.length];
    view.innerHTML = `<div class="view-heading"><div><div class="eyebrow small">PROJECT REQUEST LEDGER</div><h2>TODO</h2><p>New notes are saved in the durable project ledger. Next items sort by priority (P0 highest, P3 lowest).</p></div><span class="count-pill">${esc(data.path ? data.path.split('/').slice(-2).join('/') : 'No ledger found')}</span></div><article class="card todo-add-card"><div class="card-header"><h3>Add a TODO note</h3></div><form id="todo-add-form" class="card-body todo-add-form"><input class="text-input" id="todo-title" maxlength="200" placeholder="What should this project do next?" required><textarea class="text-area" id="todo-description" maxlength="4000" placeholder="Details or acceptance notes (optional)"></textarea><div class="todo-add-actions"><label for="todo-priority">Priority</label><select id="todo-priority" class="select"><option value="P0">P0 · Urgent</option><option value="P1">P1 · High</option><option value="P2" selected>P2 · Normal</option><option value="P3">P3 · Low</option></select><button class="primary-button" type="submit">Add to Next</button></div></form></article><div class="todo-summary"><div class="todo-count"><b>${counts[0]}</b> doing</div><div class="todo-count"><b>${counts[1]}</b> next / pending</div><div class="todo-count"><b>${counts[2]}</b> done evidence</div></div><div class="todo-columns">${[['Doing',parsed.doing,'doing'],['Next',parsed.next,'next'],['Done',parsed.done,'done']].map(([title,items,kind]) => `<section class="card todo-column"><div class="todo-column-header"><h3>${title}</h3><span>${items.length}</span></div><div class="todo-list">${items.length ? items.map((item,i)=>todoCard(item,i,kind)).join('') : `<div class="project-meta">No ${title.toLowerCase()} ledger entries.</div>`}</div></section>`).join('')}</div>`;
    $('#todo-add-form').addEventListener('submit', async (event) => { event.preventDefault(); const payload={title:$('#todo-title').value,description:$('#todo-description').value,priority:$('#todo-priority').value}; try { await json(apiPath(`/api/project/${encodeURIComponent(state.project.id)}/todos`),{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify(payload)}); toast('TODO note added to the project ledger'); await renderTodo(); } catch (e) { toast(`Could not add TODO: ${e.message}`); } });
    view.querySelectorAll('.priority-select').forEach((select) => select.addEventListener('change', async () => { try { await json(apiPath(`/api/project/${encodeURIComponent(state.project.id)}/todos/priority`),{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({title:select.dataset.todoTitle,priority:select.value})}); toast('TODO priority updated'); await renderTodo(); } catch(e) { toast(`Could not update priority: ${e.message}`); } }));
  } catch (error) { view.innerHTML = `<div class="empty-state">Could not read project TODO ledger: ${esc(error.message)}</div>`; }
}
function shortTime(timestamp) {
  if (!timestamp) return '—';
  const date = new Date(timestamp);
  return Number.isNaN(date.valueOf()) ? '—' : date.toLocaleString();
}
function ageText(timestamp) {
  if (!timestamp) return '—';
  const elapsed = Date.now() - Date.parse(timestamp);
  return Number.isFinite(elapsed) && elapsed >= 0 ? durationLabel(elapsed) : '—';
}
function statsCell(row, value, className = '') {
  const cell = document.createElement('td');
  if (className) cell.className = className;
  if (value instanceof Node) cell.append(value);
  else cell.textContent = String(value ?? '—');
  row.append(cell);
}
function statsTable(title, hint, headings, values, headerControl = null, showHeaderWhenEmpty = false) {
  const section = document.createElement('section');
  section.className = 'card stats-section';
  const header = document.createElement('div');
  header.className = 'card-header';
  const heading = document.createElement('h3');
  heading.textContent = title;
  const note = document.createElement('span');
  note.className = 'project-meta';
  note.textContent = hint;
  header.append(heading, note);
  if (headerControl) header.append(headerControl);
  section.append(header);
  const wrap = document.createElement('div');
  wrap.className = 'stats-table-wrap';
  if (!values.length && !showHeaderWhenEmpty) {
    const empty = document.createElement('div');
    empty.className = 'stats-empty';
    empty.textContent = 'Nothing active.';
    wrap.append(empty);
  } else {
    const table = document.createElement('table');
    table.className = 'stats-table';
    const thead = document.createElement('thead'), headRow = document.createElement('tr');
    headings.forEach((text) => { const th = document.createElement('th'); th.textContent = text; headRow.append(th); });
    thead.append(headRow); table.append(thead);
    const tbody = document.createElement('tbody');
    if (!values.length) {
      const row = document.createElement('tr'), empty = document.createElement('td');
      empty.className = 'stats-empty'; empty.colSpan = headings.length; empty.textContent = 'No matching chat or MCP traffic.'; row.append(empty); tbody.append(row);
    } else values.forEach((valuesRow) => {
      const row = document.createElement('tr');
      valuesRow.forEach((value) => statsCell(row, value));
      tbody.append(row);
    });
    table.append(tbody); wrap.append(table);
  }
  section.append(wrap);
  return section;
}
function socketStatsSection(sockets) {
  const section = document.createElement('section'); section.className = 'card stats-section';
  const header = document.createElement('div'); header.className = 'card-header';
  const title = document.createElement('h3'); title.textContent = 'Live TCP connections';
  const subtitle = document.createElement('span'); subtitle.className = 'project-meta'; subtitle.textContent = 'Three connection classes · closed sockets omitted';
  header.append(title, subtitle); section.append(header);
  const body = document.createElement('div'); body.className = 'socket-stats-list';
  if (!sockets.length) { const empty = document.createElement('div'); empty.className = 'stats-empty'; empty.textContent = 'No active MCP or browser WebSocket connections.'; body.append(empty); }
  sockets.forEach((socket) => {
    const card = document.createElement('article'); card.className = 'socket-stats-card';
    const top = document.createElement('div'); top.className = 'socket-stats-heading';
    const name = document.createElement('strong'); name.textContent = socket.kind || 'Connection';
    const dot = document.createElement('span'); dot.className = 'stats-live-dot';
    const scope = document.createElement('span'); scope.className = 'socket-stats-scope';
    const chatName = [socket.projectName, socket.chatLabel].filter(Boolean).join(' / ');
    scope.textContent = socket.kind === 'Remote browser WebSocket'
      ? `${socket.projectName || socket.projectId || 'project'} / ${socket.chatLabel || socket.sessionId || 'session'}`
      : `${socket.edition || 'regular'} edition${chatName ? ` · ${chatName}` : ' · chat not identified'}`;
    top.append(dot, name, scope); card.append(top);
    const fields = [
      ['Local endpoint', `${socket.localAddress}:${socket.localPort}`],
      ['Remote endpoint', `${socket.remoteAddress}:${socket.remotePort}`],
      ['Project', socket.projectName || socket.projectId || 'Not matched'],
      ['Chat', socket.chatLabel || 'Not matched'],
      ['Chat ID', socket.chatId || 'Not matched'],
      ['Session ID', socket.sessionId || 'Not matched'],
      ...(socket.kind !== 'Remote browser WebSocket' ? [['MCP Protocol Session', socket.mcpProtocolSessionId || 'New session']] : []),
      ['Opened', shortTime(socket.openedAt)],
      ['Open for', durationLabel(Number(socket.openSeconds || 0) * 1000), socket.openedAt],
      ['Last transfer', shortTime(socket.lastTransferAt)],
      ['Idle for', durationLabel(Number(socket.idleSeconds || 0) * 1000), socket.lastTransferAt],
      ['Received', formatBytes(socket.bytesReceived)],
      ['Sent', formatBytes(socket.bytesSent)],
      ['User agent', socket.userAgent || 'Not reported', null, true]
    ];
    const grid = document.createElement('div'); grid.className = 'socket-stats-fields';
    fields.forEach(([labelText, valueText, elapsedFrom, fullWidth]) => {
      const item = document.createElement('div'); item.className = 'socket-stats-field';
      if (fullWidth) item.classList.add('full-width');
      const label = document.createElement('span'); label.textContent = labelText;
      const value = document.createElement('strong'); value.textContent = valueText;
      if (elapsedFrom) value.dataset.elapsedFrom = elapsedFrom;
      item.append(label, value); grid.append(item);
    });
    card.append(grid); body.append(card);
  });
  section.append(body); return section;
}
function renderStatsRows() {
  const target = $('#view-stats'), data = state.serverStats;
  if (!target || !data) return;
  const service = data.service || {}, chats = data.chats || [], sockets = [...(data.sockets || [])].sort((a, b) => {
    const order = (socket) => socket.kind === 'Remote browser WebSocket' ? 0 : socket.kind === 'Regular MCP' ? 1 : socket.kind === 'Experimental MCP' ? 2 : 3;
    return order(a) - order(b);
  });
  const isDashboardPolling = (request) => request.method === 'GET' && /^(?:\/experimental)?\/api\/(?:stats|projects)$/.test(request.path || '');
  const isChatTraffic = (request) => ['Regular MCP', 'Experimental MCP', 'Guidance UI'].includes(request.origin);
  const isVisibleTrace = (request) => isChatTraffic(request) || (request.origin === 'MCP probe' && state.showMcpProbes) || state.showBrowserNoise || (state.showDashboardPolling && isDashboardPolling(request));
  const active = (data.activeRequests || []).filter(isVisibleTrace);
  const recent = (data.recentRequests || []).filter(isVisibleTrace);
  target.replaceChildren();
  const heading = document.createElement('div');
  heading.className = 'view-heading';
  heading.innerHTML = '<div><div class="eyebrow small">LIVE SERVICE INSPECTION</div><h2>Server stats</h2><p>Live chats, open connections, and requests handled by this Companion instance.</p></div><span class="count-pill">Auto refresh · 2s</span>';
  target.append(heading);
  const summary = document.createElement('div');
  summary.className = 'stats-summary';
  const regular = Number(service.openRegularMcpConnections || 0), experimental = Number(service.openExperimentalMcpConnections || 0), webSockets = Number(service.openWebSockets || 0);
  const summaryData = [
    ['Service', 'PID ' + (service.pid ?? '—') + ' · :' + (service.port ?? '—'), 'Started ' + shortTime(service.startedAt)],
    ['Uptime', durationLabel(Number(service.uptimeSeconds || 0) * 1000), service.lan ? 'LAN enabled' : 'Local only'],
    ['Chats connected', (service.connectedChats ?? 0) + ' / ' + (service.registeredChats ?? 0), 'Registered chat sessions'],
    ['Open connections', String(sockets.length), regular + ' regular MCP · ' + experimental + ' experimental MCP · ' + webSockets + ' browser WebSockets'],
    ['Requests in progress', String(active.length), 'Started but not returned']
  ];
  summaryData.forEach((item) => {
    const card = document.createElement('article'); card.className = 'stats-card';
    const label = document.createElement('span'); label.textContent = item[0];
    const value = document.createElement('strong'); value.textContent = item[1];
    const hint = document.createElement('small'); hint.textContent = item[2];
    card.append(label, value, hint); summary.append(card);
  });
  target.append(summary);
  target.append(socketStatsSection(sockets));
  const chatRows = chats.map((chat) => {
    const label = document.createElement('span');
    label.textContent = (chat.label || chat.chatId || 'Chat') + '\n' + (chat.edition || 'regular') + ' · ' + (chat.projectName || chat.projectId) + ' · ' + (chat.chatId || '');
    const status = document.createElement('span');
    status.className = 'stats-state ' + (chat.status || 'disconnected');
    status.textContent = chat.status || 'disconnected';
    const openAge = document.createElement('span');
    openAge.textContent = chat.connectedAt ? 'Open ' + ageText(chat.connectedAt) : '—';
    if (chat.connectedAt) openAge.dataset.elapsedFrom = chat.connectedAt;
    return [label, status, chat.connectedAt ? shortTime(chat.connectedAt) + '\n' + openAge.textContent : '—', shortTime(chat.lastGuidancePoll), chat.wakeResult || (chat.wakeSupported === false ? 'Wake unsupported' : '—')];
  });
  target.append(statsTable('Registered chats', 'Disconnected sessions stay visible here', ['Chat', 'Connection', 'Connected at / duration', 'Last guidance read', 'Last wake result'], chatRows));
  const activeRows = active.map((request) => {
    const dot = document.createElement('span'); dot.className = 'stats-live-dot';
    const method = document.createElement('span'); method.append(dot, document.createTextNode(request.method || 'HTTP'));
    const path = document.createElement('code'); path.textContent = request.path || '';
    const age = document.createElement('span'); age.dataset.elapsedFrom = request.startedAt || ''; age.textContent = ageText(request.startedAt);
    return [method, path, shortTime(request.startedAt), age];
  });
  target.append(statsTable('Requests still in progress', 'Find requests that started but never returned', ['Method', 'Path', 'Started', 'Running for'], activeRows));
  const recentRows = recent.map((request) => {
    const status = document.createElement('span');
    status.className = 'stats-http-status ' + (Number(request.status) < 400 ? 'ok' : 'error');
    status.textContent = String(request.status ?? '—');
    const chat = document.createElement('span');
    const chatName = [request.projectName, request.chatLabel].filter(Boolean).join(' / ');
    chat.textContent = [chatName, request.chatId ? `Chat ${request.chatId}` : '', request.sessionId ? `Session ${request.sessionId}` : '', request.mcpProtocolSessionId ? `MCP ${request.mcpProtocolSessionId}` : ''].filter(Boolean).join('\n') || '—';
    const socket = document.createElement('span');
    const localEndpoint = request.localAddress && request.localPort ? `${request.localAddress}:${request.localPort}` : '';
    const remoteEndpoint = request.remoteAddress && request.remotePort ? `${request.remoteAddress}:${request.remotePort}` : '';
    socket.textContent = localEndpoint && remoteEndpoint ? `${localEndpoint} ↔ ${remoteEndpoint}` : localEndpoint || remoteEndpoint || '—';
    return [(request.method || 'HTTP') + ' ' + (request.path || ''), request.origin || 'Unknown', request.direction || '—', chat, socket, status, shortTime(request.startedAt), String(request.durationMs ?? '—') + ' ms'];
  });
  const traceFilters = document.createElement('div');
  traceFilters.className = 'stats-trace-filters';
  const addTraceFilter = (labelText, key, storageKey) => {
    const label = document.createElement('label'); label.className = 'stats-trace-toggle';
    const input = document.createElement('input'); input.type = 'checkbox'; input.checked = state[key]; input.setAttribute('aria-label', labelText);
    const text = document.createElement('span'); text.textContent = labelText; label.append(input, text); traceFilters.append(label);
    input.addEventListener('change', () => { state[key] = input.checked; localStorage.setItem(storageKey, String(state[key])); renderStatsRows(); });
  };
  addTraceFilter('Show dashboard polling', 'showDashboardPolling', 'project-companion-show-dashboard-polling');
  addTraceFilter('Show failed MCP probes', 'showMcpProbes', 'project-companion-show-mcp-probes');
  addTraceFilter('Show other browser traffic', 'showBrowserNoise', 'project-companion-show-browser-noise');
  const traceHint = state.showBrowserNoise ? 'Browser traffic shown' : state.showMcpProbes ? 'Chat/MCP + failed probes' : state.showDashboardPolling ? 'Chat/MCP + dashboard polling' : 'Chat/MCP activity only';
  const traceSection = statsTable('Recent request trace', `${traceHint} · ${recent.length} requests`, ['Request', 'Origin', 'Direction', 'Chat / session', 'Socket endpoints', 'HTTP', 'Started', 'Duration'], recentRows, traceFilters, true);
  traceSection.classList.add('request-trace-section');
  traceSection.querySelector('.stats-table')?.classList.add('request-trace-table');
  target.append(traceSection);
  updateStatsDurations();
}
function updateStatsDurations() {
  document.querySelectorAll('[data-elapsed-from]').forEach((el) => { el.textContent = ageText(el.dataset.elapsedFrom); });
  const uptime = $('[data-uptime-from]');
  if (uptime) uptime.textContent = ageText(uptime.dataset.uptimeFrom);
}
async function renderStats() {
  if (state.statsLoading || state.tab !== 'stats') return;
  state.statsLoading = true;
  try {
    state.serverStats = await json(apiPath('/api/stats'));
    renderStatsRows();
  } catch (error) {
    $('#view-stats').innerHTML = `<div class="empty-state">Could not load live server stats: ${esc(error.message)}</div>`;
  } finally { state.statsLoading = false; }
}
async function renderMcpStats() {
  const target = $('#view-mcp-stats');
  if (!target || state.tab !== 'mcp-stats' || !state.project || !state.session || state.mcpStatsLoading) return;
  state.mcpStatsLoading = true;
  try {
    const data = await json(urlFor(state.project, `mcp-stats?session=${encodeURIComponent(state.session.id)}`, null));
    target.replaceChildren();
    const heading = document.createElement('div');
    heading.className = 'view-heading';
    heading.innerHTML = '<div><div class="eyebrow small">THIS CHAT ONLY</div><h2>MCP connection stats</h2><p>Connection, wake delivery, notification, and inbox state for this project chat.</p></div><span class="count-pill">Auto refresh · 2s</span>';
    target.append(heading);
    const connection = data.connection || {}, messages = data.messages || {};
    const pollingOff = Number(data.pollIntervalMs) === 0 && Boolean(data.wakeCommand);
    const details = [
      ['Connection', connection.status || 'disconnected', connection.connectedAt ? 'Connected ' + shortTime(connection.connectedAt) : 'No active MCP connection', connection.connectedAt],
      ['Last activity', shortTime(connection.lastActivity), connection.lastActivity ? 'Updated ' + ageText(connection.lastActivity) + ' ago' : 'No active session'],
      ['Guidance reads', String(data.guidanceReads || 0) + ' reads', 'Last read ' + shortTime(connection.lastGuidancePoll) + (pollingOff ? ' · polling off' : ' · interval ' + durationLabel(Number(data.pollIntervalMs || 0)))],
      ['Next poll', pollingOff ? 'Disabled' : shortTime(connection.nextPollAt), pollingOff ? 'The wake command starts a chat turn when Guidance arrives' : 'Empty polls in a row: ' + (data.pollEmptyStreak || 0), pollingOff ? null : connection.nextPollAt],
      ['Queued guidance', String(messages.pending || 0) + ' pending', (messages.handled || 0) + ' handled · ' + (messages.sent || 0) + ' agent results'],
      ['Wake command', data.wakeSupported === false ? 'Unsupported' : (data.wakeCommand ? 'Configured' : 'Not configured'), (data.wakeAttempts || 0) + ' attempts · last ' + shortTime(data.lastWakeAttempt)],
      ['MCP notification', data.lastNotificationSent ? 'Sent ' + shortTime(data.lastNotificationSent) : 'Not sent', data.lastNotificationError || ('Last attempt ' + shortTime(data.lastNotificationAttempt))]
    ];
    const summary = document.createElement('div');
    summary.className = 'stats-summary';
    details.forEach((item) => {
      const card = document.createElement('article'); card.className = 'stats-card';
      const label = document.createElement('span'); label.textContent = item[0];
      const value = document.createElement('strong'); value.textContent = item[1];
      const hint = document.createElement('small'); hint.textContent = item[2];
      card.append(label, value, hint); summary.append(card);
    });
    target.append(summary);
    const openRows = (data.openMcpConnections || []).map((item) => {
      const age = document.createElement('span'); age.dataset.elapsedFrom = item.openedAt || ''; age.textContent = durationLabel(Number(item.openSeconds || 0) * 1000);
      return [item.id, shortTime(item.openedAt), age, shortTime(item.lastActivity)];
    });
    target.append(statsTable('Open MCP sessions for this chat', 'Closed connections are omitted', ['Connection ID', 'Connected at', 'Open for', 'Last activity'], openRows));
    const result = document.createElement('article');
    result.className = 'card stats-section';
    const content = document.createElement('div'); content.className = 'card-body';
    const label = document.createElement('div'); label.className = 'section-label'; label.textContent = 'Last host wake result';
    const message = document.createElement('div'); message.className = 'stats-result'; message.textContent = data.lastWakeResult || 'No wake attempt recorded.';
    content.append(label, message); result.append(content); target.append(result);
    updateStatsDurations();
  } catch (error) {
    target.innerHTML = `<div class="empty-state">Could not load this chat’s MCP stats: ${esc(error.message)}</div>`;
  } finally { state.mcpStatsLoading = false; }
}
async function postGuidance(text, category = 'guidance', annotation = undefined) {
  if (!text.trim()) return toast('Write a message first');
  const route = apiPath(`/api/project/${encodeURIComponent(state.project.id)}/guidance/${encodeURIComponent(state.session.id)}`);
  await json(route, { method:'POST', headers:{'content-type':'application/json'}, body:JSON.stringify({ text, category, annotation }) });
  if (state.tab === 'guidance') { const input = $('#guidance-input'); if (input) input.value = ''; await loadGuidance(); }
  else if (state.tab === 'design') await renderDesign();
}
function renderAnnotationPreview(annotation, messageId) {
  if (!annotation || typeof annotation.path !== 'string') return '';
  const width = Number(annotation.width), height = Number(annotation.height);
  if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0 || !Array.isArray(annotation.strokes)) return '';
  const paths = annotation.strokes.map((stroke) => {
    const points = Array.isArray(stroke) ? stroke.map((p) => ({x:Number(p.x)*width,y:Number(p.y)*height})).filter((p) => Number.isFinite(p.x)&&Number.isFinite(p.y)) : [];
    return points.length ? `<path d="M ${points.map((p) => `${p.x.toFixed(1)} ${p.y.toFixed(1)}`).join(' L ')}"/>` : '';
  }).join('');
  return `<figure class="annotation-preview" style="aspect-ratio:${width}/${height}" role="button" tabindex="0" aria-label="Open annotated screenshot ${esc(annotation.title || annotation.path)}" data-annotation-id="${esc(messageId)}"><img loading="lazy" data-annotation-image="${esc(annotation.path)}" alt="${esc(annotation.title || 'Screenshot with marked area')}"><svg viewBox="0 0 ${width} ${height}" preserveAspectRatio="none" aria-hidden="true">${paths}</svg></figure>`;
}
async function loadGuidance() {
  if (!state.project || !state.session) return;
  ensureGuidanceSocket();
  const route = apiPath(`/api/project/${encodeURIComponent(state.project.id)}/guidance/${encodeURIComponent(state.session.id)}`);
  try {
    const result = await json(route); const items = result.items || [];
    const mirrorEnabled = Boolean(state.info?.agentUpdatesEnabled ?? state.info?.chatMirrorEnabled);
    const oldList = $('#conversation-list'); const wasAtBottom = !oldList || oldList.scrollHeight - oldList.scrollTop - oldList.clientHeight < 40;
    const draft = $('#guidance-input')?.value || '';
    const messages = items.map((m) => {
      const role = m.category === 'agent-result' ? 'Project Companion' : m.category === 'reconnect' ? 'System' : m.category === 'architecture' ? 'Architecture' : m.category === 'ui-design' ? 'UI feedback' : 'You';
      const date = m.createdAt || m.created_at;
      return `<article class="message ${role === 'You' || role === 'UI feedback' ? 'message-user' : 'message-agent'}"><div class="message-header"><span>${role}</span><span class="message-time">${date ? esc(new Date(date).toLocaleString()) : ''}</span></div><div class="message-text">${esc(m.text)}</div>${renderAnnotationPreview(m.annotation,m.id)}</article>`;
    }).join('');
    const mirrorControl = `<label class="mirror-toggle" title="Off stops agent results. Your Guidance and linked chat messages still appear."><input type="checkbox" id="mirror-chat-toggle" ${mirrorEnabled ? 'checked' : ''}><span>Share agent updates</span></label>`;
    const wakeButton = state.session?.wake_command ? '<button id="wake-agent" class="secondary-button">Wake agent</button>' : '';
    const wakeHint = state.session?.wake_command ? 'A wake command is registered for missed polls.' : state.session?.wake_supported === false ? 'This agent reports no external wake support.' : 'No wake command registered.';
    $('#view-guidance').innerHTML = `<article class="card conversation-card guidance-card ${messages ? '' : 'conversation-empty'}"><div class="card-header guidance-card-header"><h3>Conversation</h3>${mirrorControl}<span class="project-meta">Updates automatically</span></div><div class="message-list" id="conversation-list">${messages || '<div class="empty-state">Send a note to guide this project. Results will appear here after the next work turn.</div>'}</div><div class="card-body conversation-compose"><textarea id="guidance-input" class="text-area" placeholder="Guide this work session…">${esc(draft)}</textarea><div class="conversation-actions"><span class="project-meta">${esc(wakeHint)}</span><div class="conversation-buttons">${wakeButton}<button id="send-guidance" class="primary-button">Send guidance</button></div></div></div></article>`;
    const newList = $('#conversation-list'); if (wasAtBottom) requestAnimationFrame(() => { newList.scrollTop = newList.scrollHeight; });
    newList.querySelectorAll('[data-annotation-image]').forEach((img) => secureImage(img, urlFor(state.project, `screenshot?path=${encodeURIComponent(img.dataset.annotationImage)}`)));
    newList.querySelectorAll('[data-annotation-id]').forEach((preview) => { const item=items.find((m)=>m.id===preview.dataset.annotationId); if(!item?.annotation)return; const open=()=>openLightbox(item.annotation.path,item.annotation.title||item.annotation.path,item.annotation); preview.onclick=open; preview.onkeydown=(event)=>{if(event.key==='Enter'||event.key===' '){event.preventDefault();open();}}; });
    $('#send-guidance').onclick = async () => { const input = $('#guidance-input'); const text = input.value.trim(); if (!text) return; try { await postGuidance(text, 'guidance'); toast('Guidance sent'); } catch (e) { toast(`Could not send: ${e.message}`); } };
    $('#wake-agent')?.addEventListener('click', async (event) => { const button=event.currentTarget; button.disabled=true; try { const route=apiPath(`/api/project/${encodeURIComponent(state.project.id)}/guidance/${encodeURIComponent(state.session.id)}/wake`); const result=await json(route,{method:'POST'}); toast(result.result || result.status || 'Wake command started'); await loadRegistry(false); await loadGuidance(); } catch(e) { toast(`Wake failed: ${e.message}`); button.disabled=false; } });
    $('#mirror-chat-toggle')?.addEventListener('change', async (event) => { const control = event.currentTarget; const enabled = control.checked; control.disabled = true; const mirrorRoute = apiPath(`/api/project/${encodeURIComponent(state.project.id)}/guidance/${encodeURIComponent(state.session.id)}/mirror`); try { await json(mirrorRoute, { method:'POST', headers:{'content-type':'application/json'}, body:JSON.stringify({enabled}) }); state.info.agentUpdatesEnabled = enabled; state.info.chatMirrorEnabled = enabled; toast(enabled ? 'Agent updates on' : 'Agent updates off; Guidance still works'); await loadGuidance(); } catch (e) { control.checked = !enabled; control.disabled = false; toast(`Could not update agent updates: ${e.message}`); } });
  } catch (error) { $('#view-guidance').innerHTML = `<div class="empty-state">Could not load project chat: ${esc(error.message)}</div>`; }
}
function ensureGuidanceSocket() {
  if (!state.project || !state.session) return;
  const key = `${state.project.id}/${state.session.id}`;
  if (state.guidanceSocketKey === key && state.guidanceSocket && state.guidanceSocket.readyState < WebSocket.CLOSING) return;
  clearTimeout(state.guidanceTimer); state.guidanceSocketKey = key;
  const protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
  const socket = new WebSocket(`${protocol}//${location.host}${apiPath(`/api/project/${encodeURIComponent(state.project.id)}/guidance/${encodeURIComponent(state.session.id)}/ws`)}`);
  state.guidanceSocket = socket;
  socket.onopen = () => { if (state.guidanceSocket !== socket) return; state.guidanceSocketRetry = 0; if (state.tab === 'guidance') loadGuidance(); else if (state.tab === 'design') renderDesign(); };
  socket.onmessage = (event) => { if (state.guidanceSocket !== socket) return; try { const message = JSON.parse(event.data); if (message.type === 'guidance-updated' || message.type === 'guidance-resync') { if (state.tab === 'guidance') loadGuidance(); else if (state.tab === 'design') renderDesign(); } } catch {} };
  socket.onclose = () => {
    if (state.guidanceSocket !== socket || state.guidanceSocketKey !== key) return;
    state.guidanceSocket = null;
    const delay = Math.min(30000, 1000 * (2 ** Math.min(state.guidanceSocketRetry++, 5)));
    state.guidanceTimer = setTimeout(() => { if (state.guidanceSocketKey === key) ensureGuidanceSocket(); }, delay);
  };
  socket.onerror = () => socket.close();
}
document.querySelectorAll('.tab').forEach((button) => button.onclick = () => setTab(button.dataset.tab));
$('#server-stats-button').onclick = () => setTab(state.tab === 'stats' ? (state.returnTabAfterStats || 'architecture') : 'stats');
$('#refresh-button').onclick = async () => { const tab = state.tab; await loadRegistry(false); if (state.project) await loadProject(tab); toast('Project view refreshed'); };
$('#reconnect-all').onclick = async (event) => {
  const button=event.currentTarget, status=$('#reconnect-all-status'); button.disabled=true; status.classList.remove('error'); status.textContent='Queuing reconnect requests and waking registered chats…';
  try {
    const result=await json(apiPath('/api/reconnect-all'),{method:'POST'});
    const started=result.wakeStarted||0, running=result.wakeAlreadyRunning||0, pending=result.queuedWithoutWake||0, failed=result.wakeFailed||0, total=result.requested||0;
    status.textContent=`${total} reconnect request${total===1?'':'s'} queued · ${started} wake command${started===1?'':'s'} started · ${running} already running · ${pending} need host wake support · ${failed} failed`;
    toast(`Reconnect requested for ${total} chats`);
    await loadRegistry(false);
  } catch(e) { status.classList.add('error'); status.textContent=`Reconnect failed: ${e.message}`; toast(`Reconnect failed: ${e.message}`); }
  finally { button.disabled=false; }
};
$('#lightbox-close').onclick = closeLightbox; $('#lightbox').onclick = (e) => { if (e.target.id === 'lightbox') closeLightbox(); }; document.addEventListener('keydown', (e) => { if (e.key === 'Escape') closeLightbox(); });
$('#annotation-mode-toggle').onclick = () => setAnnotationMode(!annotationState.enabled);
$('#clear-annotation').onclick = () => { annotationState.strokes = []; annotationState.active = null; drawAnnotation(); };
$('#send-annotation').onclick = sendUIFeedback;
const annotationCanvas = $('#annotation-canvas');
annotationCanvas.addEventListener('pointerdown', (event) => { if (!annotationState.path || !annotationState.enabled) return; event.preventDefault(); annotationCanvas.setPointerCapture(event.pointerId); annotationState.active = []; annotationState.strokes.push(annotationState.active); annotationState.active.push(annotationPoint(event)); drawAnnotation(); });
annotationCanvas.addEventListener('pointermove', (event) => { if (!annotationState.active) return; event.preventDefault(); annotationState.active.push(annotationPoint(event)); drawAnnotation(); });
const finishAnnotationStroke = () => { annotationState.active = null; };
annotationCanvas.addEventListener('pointerup', finishAnnotationStroke); annotationCanvas.addEventListener('pointercancel', finishAnnotationStroke);
window.addEventListener('resize', drawAnnotation);
window.addEventListener('hashchange', () => loadRegistry(true));
setInterval(async () => { try { const registry=await json(apiPath('/api/projects')); const projectId=state.project?.id, sessionId=state.session?.id; state.projects=registry.projects||[]; state.project=state.projects.find(p=>p.id===projectId)||state.project; state.session=state.project?.sessions?.find(s=>s.id===sessionId)||state.session; renderProjectRail(); renderMcpStatus(); } catch {} }, 5000);
setInterval(updatePollLabels, 1000);
setInterval(() => { if (state.tab === 'stats') renderStats(); if (state.tab === 'mcp-stats') renderMcpStats(); updateStatsDurations(); }, 2000);
setInterval(() => { if (state.tab === 'guidance' && document.activeElement?.id !== 'guidance-input') loadGuidance(); }, 5000);
loadRegistry().catch((e) => toast(`Dashboard load failed: ${e.message}`));
