<!--
  Every setting of a virus scan, saved as it is changed. The settings
  themselves, with their labels and defaults, come from the Rust side
  (virus_scan/options.rs), which also decides what reaches ClamAV.
-->
<script lang="ts">
  import { api, parseError, type VirusOptions, type VirusOptionsPage } from "$lib/api";

  let { busy, onscan, onerror }: { busy: boolean; onscan: () => void; onerror: (message: string) => void } = $props();

  let page = $state<VirusOptionsPage | null>(null);
  let folder = $state("");
  let skip = $state("");

  api.virusOptions().then(
    (p) => {
      page = p;
      folder = p.options.folder;
      skip = p.options.skip.join("\n");
    },
    (e) => onerror(parseError(e).message),
  );

  // One save at a time, so quick changes don't overwrite each other.
  let queue: Promise<unknown> = Promise.resolve();

  /** Saves a change; what comes back is what was kept. */
  function save(change: (o: VirusOptions) => Partial<VirusOptions>): Promise<boolean> {
    const result = queue.then(async () => {
      if (!page) return false;
      const now = $state.snapshot(page.options);
      const part = change(now);
      try {
        page.options = await api.virusOptionsSet({ ...now, ...part });
        // Leaves alone what is still being typed elsewhere.
        if (part.folder != null) folder = page.options.folder;
        if (part.skip) skip = page.options.skip.join("\n");
        return true;
      } catch (e) {
        onerror(parseError(e).message);
        return false;
      }
    });
    queue = result;
    return result;
  }

  const groups = $derived(page ? page.groups : []);
  const changed = $derived(
    page ? Object.keys(page.options.switches).length + Object.keys(page.options.limits).length + page.options.skip.length : 0,
  );

  const setSwitch = (id: string, on: boolean) =>
    save((o) => ({ switches: { ...o.switches, [id]: on } }));

  function setLimit(input: HTMLInputElement, id: string, before: number) {
    const value = input.valueAsNumber;
    if (!Number.isFinite(value) || value < 0) {
      input.value = String(before);
      return;
    }
    void save((o) => ({ limits: { ...o.limits, [id]: Math.round(value) } })).then(() => {
      // Shows the nearest allowed number when it was outside the limits.
      const limit = page!.limits.find((l) => l.id === id)!;
      input.value = String(page!.options.limits[id] ?? limit.default);
    });
  }

  async function scanFolder() {
    if (await save(() => ({ folder }))) onscan();
  }
</script>

{#if page}
  <section class="card">
    <form
      class="folder"
      onsubmit={(e) => {
        e.preventDefault();
        void scanFolder();
      }}
    >
      <label for="virus-folder"><b>Another folder</b></label>
      <input id="virus-folder" class="input" bind:value={folder} placeholder="/run/media/you/Drive or ~/Documents" spellcheck="false" />
      <button class="btn" disabled={busy || !folder.trim()}>Scan folder</button>
    </form>

    <details>
      <summary><b>Scan options</b> <span class="faint">{changed ? `${changed} changed` : "all at their defaults"}</span></summary>

      <div class="cols">
        {#each groups as group (group)}
          <div>
            <h3>{group}</h3>
            {#each page.switches.filter((s) => s.group === group) as s (s.id)}
              <label class="field">
                <span>{s.label}{#if s.hint}<small class="faint">{s.hint}</small>{/if}</span>
                <input
                  type="checkbox"
                  checked={page.options.switches[s.id] ?? s.default}
                  onchange={(e) => setSwitch(s.id, e.currentTarget.checked)}
                />
              </label>
            {/each}
            {#each page.limits.filter((l) => l.group === group) as l (l.id)}
              {@const value = page.options.limits[l.id] ?? l.default}
              <label class="field">
                <span>{l.label}{#if l.hint}<small class="faint">{l.hint}</small>{/if}</span>
                <span class="number">
                  <input class="input" type="number" min={l.min} max={l.max} {value} onchange={(e) => setLimit(e.currentTarget, l.id, value)} />
                  <span class="faint unit">{l.unit}</span>
                </span>
              </label>
            {/each}
          </div>
        {/each}
        <div>
          <h3>Leave out</h3>
          <label class="skip">
            <small class="faint">
              One per line: a full path, a name such as node_modules, or a pattern such as *.iso. Applies to files and folders.
            </small>
            <textarea class="input" rows="5" bind:value={skip} spellcheck="false" onchange={() => save(() => ({ skip: skip.split("\n") }))}></textarea>
          </label>
        </div>
      </div>

      <div class="foot">
        <button class="btn" disabled={!changed} onclick={() => save(() => ({ switches: {}, limits: {}, skip: [] }))}>Back to defaults</button>
        <small class="faint">Changes are saved as you make them and apply to the next scan.</small>
      </div>
    </details>
  </section>
{/if}

<style>
  section {
    margin-bottom: 14px;
  }
  .folder {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }
  .folder .input {
    flex: 1;
    min-width: 220px;
  }
  details {
    margin-top: 14px;
  }
  summary {
    cursor: pointer;
  }
  .cols {
    columns: 340px;
    column-gap: 32px;
    margin-top: 16px;
  }
  .cols > div {
    break-inside: avoid;
    margin-bottom: 22px;
  }
  .field {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    min-height: 32px;
    margin-top: 6px;
    font-size: 13px;
  }
  small {
    display: block;
    font-size: 12px;
  }
  .number {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .number input {
    width: 100px;
    text-align: right;
  }
  .unit {
    width: 38px;
    font-size: 12px;
  }
  .skip textarea {
    width: 100%;
    height: auto;
    margin-top: 8px;
    padding: 8px 10px;
    resize: vertical;
    font: inherit;
    font-size: 13px;
  }
  .foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
    margin-top: 18px;
  }
</style>
