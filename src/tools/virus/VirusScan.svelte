<!--
  Virus scan: checks the Downloads or home folder with ClamAV and lists
  anything it flags. Scanning changes nothing; a flagged file moves to the
  Trash only when asked, so it can still be restored. The options cover all
  of ClamAV's scan settings. Scheduled scans and quarantine are ClamUI's, which this page opens.
-->
<script lang="ts">
  import { onDestroy } from "svelte";
  import InstallPrompt from "$lib/InstallPrompt.svelte";
  import ScanOptions from "./ScanOptions.svelte";
  import PageHeader from "$lib/PageHeader.svelte";
  import { api, parseError, type VirusScan, type VirusStatus, type VirusTarget } from "$lib/api";

  let status = $state<VirusStatus | null>(null);
  let scan = $state<VirusScan | null>(null);
  let running = $state<VirusTarget | null>(null);
  let started = $state(0);
  let now = $state(Date.now());
  let error = $state("");
  let busy = $state("");

  const refresh = async () => (status = await api.virusStatus());
  refresh();
  api.virusLast().then((s) => (scan ??= s.last));

  const timer = setInterval(() => (now = Date.now()), 1000);
  let later: ReturnType<typeof setTimeout> | undefined;
  onDestroy(() => {
    clearInterval(timer);
    clearTimeout(later);
  });

  async function run(target: VirusTarget) {
    running = target;
    started = Date.now();
    error = "";
    try {
      scan = await api.virusScan(target);
    } catch (e) {
      const err = parseError(e);
      if (err.kind === "missing-tool") await refresh();
      else if (err.message !== "Stopped.") error = err.message;
    } finally {
      running = null;
    }
  }

  async function trash(path: string) {
    if (!confirm(`Move this file to the Trash?\n\n${path}\n\nYou can restore it from the Trash if it turns out to be safe.`)) return;
    busy = path;
    try {
      scan = (await api.virusTrash(path)).last;
    } catch (e) {
      error = parseError(e).message;
    } finally {
      busy = "";
    }
  }

  async function updates(action: "on" | "off" | "now") {
    busy = action;
    try {
      await api.virusUpdates(action);
      await refresh();
      // The service downloads in the background; look again once it has had time to.
      if (action !== "off") later = setTimeout(refresh, 15_000);
    } catch (e) {
      const message = parseError(e).message;
      if (message !== "Cancelled.") error = message;
    } finally {
      busy = "";
    }
  }

  async function openClamui() {
    try {
      await api.virusOpenClamui();
    } catch (e) {
      error = parseError(e).message;
    }
  }

  const elapsed = $derived(Math.max(0, Math.round((now - started) / 1000)));
  const ageDays = $derived(status?.definitions.length ? Math.max(0, Math.floor((now - status.definitions[0].published) / 86_400_000)) : null);
  const when = (t: number) => new Date(t).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
  const duration = (s: number) => (s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${s % 60} s`);
  const place = (t: VirusTarget) => ({ home: "home folder", downloads: "Downloads", folder: "chosen folder" })[t];
  /** Which limit a skipped file went past, from ClamAV's name for it. */
  const limits: Record<string, string> = {
    MaxFileSize: "over the size limit",
    MaxScanSize: "more data inside than the limit",
    MaxFiles: "more files inside than the limit",
    MaxRecursion: "too many archives inside archives",
    MaxScanTime: "took longer than the limit",
  };
  const why = (name: string) => limits[name.split(".").pop() ?? ""] ?? name;
</script>

<PageHeader title="Virus scan" subtitle="Your files checked against known malware by ClamAV">
  {#snippet actions()}
    {#if running}
      <button class="btn" onclick={() => api.virusCancel()}>Stop</button>
    {/if}
    {#if status?.clamui}
      <button class="btn" onclick={openClamui}>Open ClamUI</button>
    {/if}
    {#if status?.installed}
      <button class="btn" onclick={() => run("home")} disabled={running != null}>Scan home folder</button>
      <button class="btn primary" onclick={() => run("downloads")} disabled={running != null}>Scan Downloads</button>
    {/if}
  {/snippet}
</PageHeader>

{#if status && !status.installed}
  <InstallPrompt
    program="clamscan"
    name="ClamAV"
    why="Virus scans are done by ClamAV, the free, open source antivirus engine."
    oninstalled={refresh}
  />
{/if}
{#if status?.installed && !status.clamui}
  <InstallPrompt
    program="clamui"
    name="ClamUI"
    compact
    why="ClamUI adds scheduled scans, scanning any folder, and quarantine."
    oninstalled={refresh}
  />
{/if}
{#if error}<div class="notice bad">{error}</div>{/if}

{#if status?.installed}
  <section class="card health">
    <div>
      <b>Virus definitions</b>
      <p class="muted">
        {#if ageDays == null}
          None found. ClamAV can't recognise anything until they have been downloaded.
        {:else}
          {#if status.updated}Last updated {when(status.updated)}.{/if}
          {#if ageDays > 3}<span class="warn">Out of date: the newest are {ageDays} days old, and new threats appear daily.</span>{/if}
        {/if}
      </p>
      {#if status.definitions.length}
        <table>
          <thead><tr><th>Set</th><th>Version</th><th>Signatures</th><th>Published</th></tr></thead>
          <tbody>
            {#each status.definitions as d (d.name)}
              <tr>
                <td>{d.name}</td>
                <td>{d.version}</td>
                <td>{d.signatures.toLocaleString()}</td>
                <td>{new Date(d.published).toLocaleDateString(undefined, { dateStyle: "medium" })}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
    </div>
    <div>
      <b>Automatic updates</b>
      <p class="muted">
        {#if status.updater}
          On: ClamAV checks for new definitions through the day.
        {:else}
          Off.
        {/if}
      </p>
      <p class="buttons">
        <button class="btn" disabled={busy !== ""} onclick={() => updates("now")}>{busy === "now" ? "Updating…" : "Update now"}</button>
        <button class="btn" disabled={busy !== ""} onclick={() => updates(status?.updater ? "off" : "on")}>
          {busy === "on" || busy === "off" ? "Changing…" : status.updater ? "Turn off" : "Turn on"}
        </button>
        <span class="faint">asks for your password</span>
      </p>
    </div>
    <div>
      <b>Scanner</b>
      <p class="muted">
        ClamAV{status.engine ? ` ${status.engine}` : ""}. Each scan first spends a few seconds loading the definitions.
        {#if status.daemon}The ClamAV service is running too; the options below can have scans use it.{/if}
      </p>
    </div>
  </section>
{/if}

{#if running}
  <section class="card running">
    <span class="spinner"></span>
    <div>
      <b>Scanning your {place(running)}… {duration(elapsed)}</b>
      <p class="muted">
        {running === "home"
          ? "A whole home folder can take from a few minutes to an hour, depending on how much is in it."
          : running === "downloads"
            ? "Downloads usually takes seconds."
            : "How long it takes depends on how much is in it."}
        You can keep using the computer meanwhile.
      </p>
    </div>
  </section>
{/if}

{#if status?.installed}
  <ScanOptions busy={running != null} onscan={() => run("folder")} onerror={(m) => (error = m)} />
{/if}

{#if scan && !running}
  {@const clean = scan.found.length === 0}
  <section class="card verdict" class:clean>
    <div class="big">{clean ? "Nothing found" : `${scan.found.length} ${scan.found.length === 1 ? "file" : "files"} flagged`}</div>
    <p class="muted">
      Your {place(scan.target)} ({scan.folder}){scan.scanned != null ? `, ${scan.scanned.toLocaleString()} files` : ""},
      scanned {when(scan.time)} in {duration(scan.seconds)}.
      {#if scan.errors}{scan.errors} {scan.errors === 1 ? "file" : "files"} couldn't be read.{/if}
    </p>
    {#if scan.skippedCount}
      <details>
        <summary>
          {scan.skippedCount.toLocaleString()}
          {scan.skippedCount === 1 ? "file" : "files"} not fully checked, because of the limits in Scan options
        </summary>
        <ul>
          {#each scan.skipped as f, i (i)}
            <li class="detail">{f.path} · {why(f.name)}</li>
          {/each}
        </ul>
        {#if scan.skippedCount > scan.skipped.length}<p class="muted">The first {scan.skipped.length} are listed.</p>{/if}
      </details>
    {/if}
    {#if !clean}
      <p class="muted">
        A flagged file isn't always harmful: game cracks, password tools and some installers are flagged for what they could
        do. If you didn't expect it, move it to the Trash.
      </p>
    {/if}
  </section>
  {#if scan.found.length}
    <div class="list">
      {#each scan.found as f (f.path)}
        <section class="card item">
          <div class="body">
            <h3>{f.path.split("/").pop()}</h3>
            <span class="detail">{f.name} · {f.path}</span>
          </div>
          <button class="btn" onclick={() => api.openFolder(f.path.slice(0, f.path.lastIndexOf("/")) || "/")}>Open folder</button>
          <button class="btn primary" disabled={busy !== ""} onclick={() => trash(f.path)}>
            {busy === f.path ? "Moving…" : "Move to Trash"}
          </button>
        </section>
      {/each}
    </div>
  {/if}
{:else if !running && status?.installed}
  <section class="card intro">
    <h3>No scan yet</h3>
    <p>
      ClamAV checks files against millions of known viruses, trojans and other malware. Linux itself is rarely targeted,
      but files you download — Windows programs, documents, archives — can carry malware you'd pass on or run through
      Wine.
    </p>
    <p>
      <b>Scan Downloads</b> checks where new files arrive, in seconds. <b>Scan home folder</b> checks everything you own.
      Neither changes anything; nothing leaves your computer.
    </p>
  </section>
{/if}

<style>
  .health {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
    gap: 16px;
    margin-bottom: 14px;
  }
  .health p {
    margin: 4px 0 0;
  }
  .warn {
    color: var(--warn);
  }
  .health table {
    margin-top: 8px;
    font-size: 12px;
    border-spacing: 0;
  }
  .health th {
    font-weight: 500;
    text-align: left;
    color: var(--muted);
  }
  .health th,
  .health td {
    padding: 2px 14px 2px 0;
  }
  .buttons {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  details {
    margin-top: 10px;
  }
  summary {
    cursor: pointer;
    color: var(--warn);
  }
  details ul {
    max-height: 240px;
    overflow: auto;
    padding-left: 18px;
  }
  .running {
    display: flex;
    align-items: flex-start;
    gap: 14px;
    margin-bottom: 14px;
  }
  .running p,
  .verdict p {
    margin: 6px 0 0;
  }
  .verdict {
    margin-bottom: 14px;
    border-left: 3px solid var(--bad);
  }
  .verdict.clean {
    border-left-color: var(--ok);
  }
  .verdict .big {
    font-size: 22px;
  }
  .intro p {
    max-width: 75ch;
    line-height: 1.55;
  }
  .list {
    display: grid;
    gap: 10px;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .item .body {
    flex: 1;
    min-width: 0;
  }
  .item h3 {
    color: var(--text);
    font-size: 14px;
    text-transform: none;
    letter-spacing: normal;
  }
  .detail {
    font-size: 12px;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
</style>
