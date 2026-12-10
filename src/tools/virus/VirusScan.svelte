<!--
  Virus scan: checks the Downloads or home folder with ClamAV and lists
  anything it flags. Scanning changes nothing; a flagged file moves to the
  Trash only when asked, so it can still be restored. Scheduled scans, other
  folders and quarantine are ClamUI's, which this page opens.
-->
<script lang="ts">
  import { onDestroy } from "svelte";
  import InstallPrompt from "$lib/InstallPrompt.svelte";
  import PageHeader from "$lib/PageHeader.svelte";
  import { api, parseError, type VirusScan, type VirusStatus } from "$lib/api";

  let status = $state<VirusStatus | null>(null);
  let scan = $state<VirusScan | null>(null);
  let running = $state<"downloads" | "home" | null>(null);
  let started = $state(0);
  let now = $state(Date.now());
  let error = $state("");
  let busy = $state("");

  const refresh = async () => (status = await api.virusStatus());
  refresh();
  api.virusLast().then((s) => (scan ??= s.last));

  const timer = setInterval(() => (now = Date.now()), 1000);
  onDestroy(() => clearInterval(timer));

  async function run(target: "downloads" | "home") {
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

  async function enableUpdates() {
    busy = "updates";
    try {
      await api.virusEnableUpdates();
      await refresh();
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
  const ageDays = $derived(status?.definitions ? Math.floor((now - status.definitions) / 86_400_000) : null);
  const when = (t: number) => new Date(t).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
  const duration = (s: number) => (s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${s % 60} s`);
  const place = (t: string) => (t === "home" ? "home folder" : "Downloads");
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
          None found. ClamAV can't recognise anything until freshclam has downloaded them.
        {:else}
          Published {when(status.definitions!)}{ageDays >= 1 ? `, ${ageDays} ${ageDays === 1 ? "day" : "days"} ago` : ""}.
          {#if ageDays > 3}<span class="warn">Out of date: new threats appear daily.</span>{/if}
        {/if}
      </p>
    </div>
    <div>
      <b>Automatic updates</b>
      <p class="muted">
        {#if status.updater}
          On: freshclam checks for new definitions every few hours.
        {:else}
          Off.
          <button class="btn" disabled={busy !== ""} onclick={enableUpdates}>
            {busy === "updates" ? "Turning on…" : "Turn on"}
          </button>
          <span class="faint">asks for your password</span>
        {/if}
      </p>
    </div>
    <div>
      <b>Scanner</b>
      <p class="muted">
        {status.daemon
          ? "The ClamAV service is running, so scans start at once."
          : "The ClamAV service isn't running; each scan first spends about half a minute loading the definitions."}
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
          : "Downloads usually takes seconds."}
        You can keep using the computer meanwhile.
      </p>
    </div>
  </section>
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
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 16px;
    margin-bottom: 14px;
  }
  .health p {
    margin: 4px 0 0;
  }
  .warn {
    color: var(--warn);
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
