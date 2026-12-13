pub fn render_s3_browser_html() -> &'static str {
    r##"<!doctype html>
<html lang="ca">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width,initial-scale=1" />
  <title>Bitxu S3 Vault — Navegador d'Objectes</title>
  <style>
    :root { --bg:#0b1220; --panel:#0f172a; --card:#111c33; --border:#1e293b; --text:#e2e8f0; --muted:#94a3b8; --accent:#10b981; --accent2:#38bdf8; --danger:#f43f5e; --warn:#f59e0b; }
    * { box-sizing: border-box; }
    body { margin:0; font-family: system-ui, -apple-system, sans-serif; background:var(--bg); color:var(--text); }
    header { padding:16px 24px; border-bottom:1px solid var(--border); display:flex; align-items:center; justify-content:space-between; gap:12px; flex-wrap:wrap; background:var(--panel); }
    h1 { margin:0; font-size:18px; display:flex; align-items:center; gap:10px; }
    .badge { font-size:12px; padding:3px 10px; border-radius:999px; background:#064e3b; color:#6ee7b7; border:1px solid #047857; }
    main { max-width:1180px; margin:20px auto; padding:0 16px; display:grid; grid-template-columns:280px 1fr; gap:16px; }
    @media (max-width: 820px) { main { grid-template-columns:1fr; } }
    .card { background:var(--card); border:1px solid var(--border); border-radius:12px; padding:16px; }
    .card h2 { margin:0 0 12px 0; font-size:15px; color:var(--accent2); }
    .row { display:flex; gap:8px; align-items:center; flex-wrap:wrap; }
    input, button { padding:8px 12px; border-radius:8px; border:1px solid var(--border); background:var(--bg); color:var(--text); font-size:13px; }
    input { flex:1; min-width:120px; }
    button { background:var(--accent); color:#042f2e; font-weight:600; cursor:pointer; border:none; }
    button.sec { background:#1e293b; color:var(--text); border:1px solid #334155; }
    button.del { background:#4c0519; color:#fda4af; border:1px solid #881337; }
    .bucket-item { padding:10px 12px; border-radius:8px; border:1px solid var(--border); margin-bottom:8px; cursor:pointer; display:flex; justify-content:space-between; align-items:center; }
    .bucket-item.active { border-color:var(--accent); background:#052e16; }
    .muted { color:var(--muted); font-size:12px; }
    .breadcrumbs { display:flex; gap:6px; flex-wrap:wrap; align-items:center; margin-bottom:12px; font-size:13px; }
    .breadcrumbs a { color:var(--accent2); text-decoration:none; cursor:pointer; }
    table { width:100%; border-collapse:collapse; font-size:13px; }
    th, td { text-align:left; padding:10px 8px; border-bottom:1px solid var(--border); }
    th { color:var(--muted); font-weight:600; }
    .mono { font-family: ui-monospace, SFMono-Regular, monospace; font-size:12px; }
    .tag-enc { background:#1e1b4b; color:#c7d2fe; padding:2px 7px; border-radius:999px; font-size:11px; margin-left:6px; }
    .disk-wrap { max-width:1180px; margin:20px auto 0; padding:0 16px; }
    .disk-grid { display:grid; grid-template-columns:repeat(auto-fit, minmax(290px, 1fr)); gap:12px; margin-top:12px; }
    .disk-box { background:var(--bg); border:1px solid var(--border); border-radius:10px; padding:12px; }
    .status { font-size:12px; color:#6ee7b7; min-height:18px; margin-top:8px; }
    .err { color:#fda4af; }
  </style>
</head>
<body>
  <header>
    <div>
      <h1>Bitxu S3 Vault <span class="badge">Rack Pluggable + Discs USB</span></h1>
      <div class="muted">Endpoint S3 sobirà: <span class="mono" id="s3-ep"></span></div>
    </div>
    <div class="row">
      <input id="ak" type="text" placeholder="Access Key (si configurada)" style="width:160px;" />
      <input id="sk" type="password" placeholder="Secret Key" style="width:160px;" />
      <button class="sec" onclick="saveCreds()">Desar Claus</button>
    </div>
  </header>

  <section class="disk-wrap">
    <div class="card">
      <div class="row" style="justify-content:space-between; margin-bottom:10px;">
        <div>
          <h2 style="margin:0;">Controlador de Discs Durs (USB / SATA / NVMe)</h2>
          <div class="muted">Detecta discs connectats al rack, munta'ls i publica'ls com a Pool del clúster + Sistema de Backup registrat.</div>
        </div>
        <div class="row">
          <button onclick="scanDisks()">Escanejar Discs USB/SATA</button>
        </div>
      </div>
      <div class="row" style="margin-bottom:8px;">
        <input id="vd-model" type="text" placeholder="Simular disc (ex: SSD USB Casa 4TB)" />
        <input id="vd-size" type="number" value="4000" style="max-width:110px;" placeholder="GB" />
        <button class="sec" onclick="attachVirtualDisk()">+ Simular Disc USB</button>
      </div>
      <div id="disks-list" class="disk-grid"></div>
    </div>
  </section>

  <main>
    <aside class="card">
      <h2>Buckets</h2>
      <div class="row" style="margin-bottom:12px;">
        <input id="new-bucket" type="text" placeholder="bitxu-backups" />
        <button onclick="createBucket()">+ Bucket</button>
      </div>
      <div id="buckets-list"></div>
    </aside>

    <section class="card">
      <div class="row" style="justify-content:space-between; margin-bottom:10px;">
        <h2 style="margin:0;" id="cur-title">Selecciona o crea un bucket</h2>
        <div class="row">
          <input id="prefix-filter" type="text" placeholder="Cerca per prefix (ex: mediateca/)" style="width:210px;" />
          <button class="sec" onclick="loadObjects()">Actualitzar</button>
        </div>
      </div>

      <div class="breadcrumbs" id="breadcrumbs"></div>

      <div class="row" style="margin-bottom:14px; padding:10px; border:1px dashed var(--border); border-radius:8px;">
        <input id="upload-file" type="file" />
        <input id="upload-key" type="text" placeholder="Clau opcional (ex: docs/nota.txt)" />
        <button onclick="uploadSelected()">Pujar Objecte</button>
      </div>

      <table>
        <thead>
          <tr><th>Nom / Carpetes</th><th>Mida</th><th>Modificat</th><th>Accions</th></tr>
        </thead>
        <tbody id="objects-body"></tbody>
      </table>
      <div id="status-bar" class="status"></div>
    </section>
  </main>

  <script>
    document.getElementById('s3-ep').textContent = window.location.origin;
    let currentBucket = null;
    let currentPrefix = '';

    function authHeaders() {
      const h = { 'Accept': 'application/json' };
      const ak = localStorage.getItem('bitxu_s3_ak') || '';
      const sk = localStorage.getItem('bitxu_s3_sk') || '';
      if (ak && sk) {
        h['X-Bitxu-Access-Key'] = ak;
        h['X-Bitxu-Secret-Key'] = sk;
      }
      return h;
    }

    function saveCreds() {
      localStorage.setItem('bitxu_s3_ak', document.getElementById('ak').value.trim());
      localStorage.setItem('bitxu_s3_sk', document.getElementById('sk').value.trim());
      loadBuckets();
    }

    function setStatus(msg, isErr) {
      const el = document.getElementById('status-bar');
      el.textContent = msg;
      el.className = isErr ? 'status err' : 'status';
    }

    function fmtBytes(b) {
      if (b < 1024) return b + ' B';
      if (b < 1048576) return (b / 1024).toFixed(1) + ' KB';
      if (b < 1073741824) return (b / 1048576).toFixed(2) + ' MB';
      return (b / 1073741824).toFixed(2) + ' GB';
    }

    async function loadBuckets() {
      const r = await fetch('/ui/api/buckets', { headers: authHeaders() });
      if (!r.ok) { setStatus('Cal Access Key / Secret Key vàlids (' + r.status + ')', true); return; }
      const d = await r.json();
      const box = document.getElementById('buckets-list');
      box.innerHTML = '';
      if (!d.buckets.length) {
        box.innerHTML = '<div class="muted">Cap bucket creat encara.</div>';
        return;
      }
      if (!currentBucket) { currentBucket = d.buckets[0].name; }
      for (const b of d.buckets) {
        const div = document.createElement('div');
        div.className = 'bucket-item' + (b.name === currentBucket ? ' active' : '');
        div.onclick = () => { currentBucket = b.name; currentPrefix = ''; loadBuckets(); loadObjects(); };
        div.innerHTML = '<div><strong>' + b.name + '</strong><div class="muted">' + b.object_count + ' objectes</div></div><span class="mono">' + fmtBytes(b.total_bytes) + '</span>';
        box.appendChild(div);
      }
      loadObjects();
    }

    async function createBucket() {
      const name = document.getElementById('new-bucket').value.trim();
      if (!name) return;
      const r = await fetch('/' + encodeURIComponent(name), { method: 'PUT', headers: authHeaders() });
      if (!r.ok) { const t = await r.text(); setStatus('Error: ' + t, true); return; }
      document.getElementById('new-bucket').value = '';
      currentBucket = name;
      currentPrefix = '';
      setStatus('Bucket "' + name + '" creat', false);
      loadBuckets();
    }

    function renderBreadcrumbs() {
      const bc = document.getElementById('breadcrumbs');
      bc.innerHTML = '';
      if (!currentBucket) return;
      const rootLink = document.createElement('a');
      rootLink.textContent = currentBucket + ' /';
      rootLink.onclick = () => { currentPrefix = ''; loadObjects(); };
      bc.appendChild(rootLink);
      const parts = currentPrefix.split('/').filter(Boolean);
      let acc = '';
      for (const part of parts) {
        acc += part + '/';
        const snap = acc;
        const a = document.createElement('a');
        a.textContent = part + ' /';
        a.onclick = () => { currentPrefix = snap; loadObjects(); };
        bc.appendChild(a);
      }
    }

    async function loadObjects() {
      if (!currentBucket) return;
      document.getElementById('cur-title').textContent = 'Bucket: ' + currentBucket;
      const qPfx = document.getElementById('prefix-filter').value.trim();
      const effectivePrefix = qPfx || currentPrefix;
      renderBreadcrumbs();
      const url = '/ui/api/objects/' + encodeURIComponent(currentBucket) + '?prefix=' + encodeURIComponent(effectivePrefix) + '&delimiter=/';
      const r = await fetch(url, { headers: authHeaders() });
      if (!r.ok) { setStatus('Error carregant objectes (' + r.status + ')', true); return; }
      const d = await r.json();
      const body = document.getElementById('objects-body');
      body.innerHTML = '';
      for (const pfx of (d.common_prefixes || [])) {
        const tr = document.createElement('tr');
        const label = pfx.slice(effectivePrefix.length);
        tr.innerHTML = '<td><a href="#" style="color:var(--accent2);font-weight:600;" onclick="enterPrefix(\'' + pfx.replace(/'/g, "\\'") + '\');return false;">[DIR] ' + label + '</a></td><td>—</td><td>—</td><td></td>';
        body.appendChild(tr);
      }
      for (const obj of (d.objects || [])) {
        const tr = document.createElement('tr');
        const name = obj.key.slice(effectivePrefix.length) || obj.key;
        const enc = obj.key.endsWith('.bitxubak') ? '<span class="tag-enc">Zero-Knowledge</span>' : '';
        tr.innerHTML = '<td class="mono">' + name + enc + '</td><td>' + fmtBytes(obj.size_bytes) + '</td><td class="muted">' + obj.last_modified + '</td><td class="row"><button class="sec" onclick="downloadObj(\'' + obj.key.replace(/'/g, "\\'") + '\')">Descarregar</button><button class="del" onclick="deleteObj(\'' + obj.key.replace(/'/g, "\\'") + '\')">Esborrar</button></td>';
        body.appendChild(tr);
      }
      if (!(d.common_prefixes || []).length && !(d.objects || []).length) {
        body.innerHTML = '<tr><td colspan="4" class="muted">Aquest prefix és buit.</td></tr>';
      }
    }

    function enterPrefix(p) { currentPrefix = p; document.getElementById('prefix-filter').value = ''; loadObjects(); }

    async function uploadSelected() {
      if (!currentBucket) return;
      const fileInput = document.getElementById('upload-file');
      const keyInput = document.getElementById('upload-key').value.trim();
      const f = fileInput.files[0];
      if (!f) { setStatus('Selecciona un fitxer per pujar', true); return; }
      const key = keyInput || (currentPrefix + f.name);
      const buf = await f.arrayBuffer();
      const r = await fetch('/' + encodeURIComponent(currentBucket) + '/' + key, { method: 'PUT', headers: authHeaders(), body: buf });
      if (!r.ok) { setStatus('Error pujant objecte (' + r.status + ')', true); return; }
      setStatus('Objecte "' + key + '" pujat correctament', false);
      fileInput.value = '';
      document.getElementById('upload-key').value = '';
      loadBuckets();
    }

    async function downloadObj(key) {
      const r = await fetch('/' + encodeURIComponent(currentBucket) + '/' + key, { headers: authHeaders() });
      if (!r.ok) { setStatus('Error descarregant (' + r.status + ')', true); return; }
      const blob = await r.blob();
      const a = document.createElement('a');
      a.href = URL.createObjectURL(blob);
      a.download = key.split('/').pop() || 'object';
      a.click();
    }

    async function deleteObj(key) {
      const r = await fetch('/' + encodeURIComponent(currentBucket) + '/' + key, { method: 'DELETE', headers: authHeaders() });
      if (!r.ok) { setStatus('Error esborrant (' + r.status + ')', true); return; }
      setStatus('Objecte "' + key + '" esborrat', false);
      loadBuckets();
    }

    document.getElementById('ak').value = localStorage.getItem('bitxu_s3_ak') || '';
    document.getElementById('sk').value = localStorage.getItem('bitxu_s3_sk') || '';

    async function loadDisks() {
      const r = await fetch('/api/disks', { headers: authHeaders() });
      if (!r.ok) return;
      const d = await r.json();
      const box = document.getElementById('disks-list');
      const disks = d.disks || [];
      if (!disks.length) {
        box.innerHTML = '<div class="muted">Cap disc USB/SATA extern detectat. Prem Escanejar o simula un disc per provar.</div>';
        return;
      }
      box.innerHTML = '';
      for (const disk of disks) {
        const div = document.createElement('div');
        div.className = 'disk-box';
        const gb = Math.max(1, Math.round((disk.size_bytes || 0) / 1073741824));
        const stBadge = disk.published_to_cluster
          ? '<span class="badge">Publicat · ' + (disk.cluster_storage_class || 'cluster') + '</span>'
          : (disk.mounted ? '<span class="badge">Muntat</span>' : '<span class="muted">Detectat</span>');
        div.innerHTML =
          '<div class="row" style="justify-content:space-between;"><strong>[' + disk.transport.toUpperCase() + '] ' + disk.model + '</strong>' + stBadge + '</div>' +
          '<div class="muted mono" style="margin:4px 0;">' + disk.device_path + ' · ' + gb + ' GB</div>' +
          (disk.published_bucket ? '<div class="muted">Bucket S3: <span class="mono">' + disk.published_bucket + '</span></div>' : '') +
          (disk.backup_system_id ? '<div class="muted">Sistema Backup: <span class="mono">' + disk.backup_system_id + '</span></div>' : '') +
          '<div class="row" style="margin-top:8px;">' +
            '<button onclick="publishDisk(\'' + disk.id + '\')">Muntar i Publicar al Clúster</button>' +
            (disk.published_bucket ? '<button class="sec" onclick="openDiskBucket(\'' + disk.published_bucket + '\')">Navegar Fitxers</button>' : '') +
            (disk.mounted ? '<button class="del" onclick="unmountDisk(\'' + disk.id + '\')">Desmuntar</button>' : '') +
          '</div>';
        box.appendChild(div);
      }
    }

    async function scanDisks() {
      await fetch('/api/disks/scan', { method: 'POST', headers: authHeaders() });
      loadDisks();
      loadBuckets();
    }

    async function attachVirtualDisk() {
      const model = document.getElementById('vd-model').value.trim() || 'USB Drive Bitxu';
      const size_gb = Number(document.getElementById('vd-size').value || 1000);
      await fetch('/api/disks/virtual', {
        method: 'POST',
        headers: Object.assign({ 'Content-Type': 'application/json' }, authHeaders()),
        body: JSON.stringify({ model, size_gb, transport: 'usb' })
      });
      document.getElementById('vd-model').value = '';
      loadDisks();
    }

    async function publishDisk(id) {
      const r = await fetch('/api/disks/' + encodeURIComponent(id) + '/publish', {
        method: 'POST',
        headers: Object.assign({ 'Content-Type': 'application/json' }, authHeaders()),
        body: JSON.stringify({ share_in_cluster: true, register_backup_system: true })
      });
      const d = await r.json().catch(() => ({}));
      if (!r.ok) { setStatus('Error publicant disc: ' + (d.error || r.status), true); return; }
      setStatus('Disc "' + id + '" muntat i publicat com a StorageClass + Bucket "' + d.disk.published_bucket + '"', false);
      loadDisks();
      loadBuckets();
    }

    async function unmountDisk(id) {
      await fetch('/api/disks/' + encodeURIComponent(id) + '/unmount', { method: 'POST', headers: authHeaders() });
      setStatus('Disc "' + id + '" desmuntat de forma segura', false);
      loadDisks();
      loadBuckets();
    }

    function openDiskBucket(b) {
      currentBucket = b; currentPrefix = ''; loadBuckets(); loadObjects();
    }

    loadDisks();
    loadBuckets();
  </script>
</body>
</html>"##
}

pub fn render_s3_onboarding_html(default_ak: &str) -> String {
    format!(
        r##"<!doctype html>
<html lang="ca">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width,initial-scale=1" />
  <title>Configuració Inicial — Bitxu S3 Vault</title>
  <style>
    body {{ font-family: system-ui, sans-serif; background:#0b1220; color:#e2e8f0; display:flex; justify-content:center; align-items:center; min-height:100vh; margin:0; }}
    .card {{ background:#111c33; border:1px solid #1e293b; border-radius:14px; padding:24px; width:min(480px, 92vw); }}
    h1 {{ margin-top:0; font-size:20px; color:#6ee7b7; }}
    label {{ display:block; font-size:13px; color:#94a3b8; margin:10px 0 4px; }}
    input {{ width:100%; padding:10px; border-radius:8px; border:1px solid #334155; background:#0b1220; color:#e2e8f0; box-sizing:border-box; }}
    button {{ margin-top:18px; width:100%; padding:11px; border:none; border-radius:8px; background:#10b981; color:#042f2e; font-weight:700; cursor:pointer; }}
  </style>
</head>
<body>
  <div class="card">
    <h1>Bitxu S3 Vault — Setup Inicial</h1>
    <p style="font-size:13px;color:#94a3b8;">Configura les credencials locals del teu node S3 al rack i crea el bucket per defecte per a còpies de seguretat.</p>
    <form method="post" action="/setup">
      <label>Access Key</label>
      <input name="access_key" value="{default_ak}" required />
      <label>Secret Key</label>
      <input name="secret_key" placeholder="clau-secreta-s3-sobirana" required />
      <label>Bucket per defecte</label>
      <input name="default_bucket" value="bitxu-backups" required />
      <label>Límit suau local (GB)</label>
      <input name="max_storage_gb" type="number" value="20" min="1" />
      <button type="submit">Desar configuració i completar onboarding</button>
    </form>
  </div>
</body>
</html>"##
    )
}
