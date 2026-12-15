<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import type { WriteController, WriteState } from '../logic/write.js';
  import { CHANGE_SECRET_TEXT, confirmationValid, radioChangeText } from '../logic/write.js';
  import type { Platform } from '../logic/platform.js';
  import type { SessionState } from '../logic/session.js';

  interface Props {
    st: SessionState;
    platform: Platform;
    controller: WriteController;
    /** Another run of the shell (a read or an identify) holds the radio. */
    blocked?: boolean;
  }
  let { st, platform, controller, blocked = false }: Props = $props();

  let w: WriteState = $state.raw(untrack(() => controller.state));
  $effect(() => controller.subscribe((v) => (w = v)));

  // the typed texts and the secret live in this component only; the plan, not this panel, decides what they confirm
  let typedModel = $state('');
  let typedSecret = $state('');
  let secret = $state('');
  // a derived value changes only with the plan itself: a new plan, or none, clears what was typed
  const planRef = $derived(w.plan);
  $effect(() => {
    void planRef;
    typedModel = '';
    typedSecret = '';
  });
  onDestroy(() => {
    secret = '';
  });

  const entries = $derived(controller.entries());
  const active = $derived(w.phase === 'planning' || w.phase === 'running' || w.locked);
  const locked = $derived(active || blocked);
  const plan = $derived(w.plan);
  const typed = $derived({ model: typedModel, secretChange: typedSecret });
  const canLive = $derived(!locked && w.phase === 'planned' && plan !== null && !w.noDigest && confirmationValid(w, typed));

  async function dry(): Promise<void> {
    const given = secret;
    secret = '';
    await controller.dryRun(given);
  }

  async function live(): Promise<void> {
    const given = secret;
    const confirmation = { model: typedModel, secretChange: typedSecret };
    secret = '';
    typedModel = '';
    typedSecret = '';
    await controller.live(confirmation, given);
  }
</script>

<section class="write" aria-label="Write">
  <h2>Write</h2>
  <p class="muted">
    A write starts with a dry run. It sends nothing and shows the plan. A live write then needs the model name typed, saves a full backup first and
    reads the radio back. The core decides; this panel only passes values to it.
  </p>

  {#if entries.length === 0}
    <p class="muted">This product has no radio to write to.</p>
  {:else}
    <div class="row wrap">
      <label>
        Radio
        <select value={w.entryKey} onchange={(e) => controller.setEntry(e.currentTarget.value)} disabled={locked}>
          {#each entries as e (e.key)}<option value={e.key}>{e.label}</option>{/each}
        </select>
      </label>
      <label>
        Secret of this run
        <input
          type="password"
          autocomplete="off"
          spellcheck="false"
          bind:value={secret}
          oninput={() => controller.setHasSecret(secret !== '')}
          disabled={locked}
        />
      </label>
    </div>
    <label class="check">
      <input type="checkbox" checked={w.allowSecretChange} onchange={(e) => controller.setAllowSecretChange(e.currentTarget.checked)} disabled={locked} />
      Allow a change of secret bytes
    </label>
    <div class="row wrap">
      <span>Backup folder: <strong data-field="folder">{w.folder}</strong></span>
      {#if platform.requestBackup}
        <button type="button" onclick={() => controller.chooseBackup()} disabled={locked}>Choose the backup folder…</button>
      {/if}
    </div>
    <div class="row">
      <button type="button" class="primary" onclick={dry} disabled={locked || !st.source}>Dry run</button>
    </div>

    {#if w.message}<p role="status">{w.message}</p>{/if}

    {#if plan}
      <section aria-label="Plan" class="plan">
        <h3>Plan</h3>
        <dl>
          <dt>Model</dt>
          <dd data-field="model">{plan.identity.model}</dd>
          <dt>Firmware</dt>
          <dd data-field="firmware">{plan.identity.firmware}</dd>
          <dt>Size</dt>
          <dd data-field="size">{plan.identity.size}</dd>
          <dt>Image size</dt>
          <dd data-field="image-size">{plan.image_size}</dd>
          <dt>Model status</dt>
          <dd data-field="model-status">{plan.model_status}</dd>
          <dt>Allow secret change</dt>
          <dd data-field="allow-secret-change">{plan.allow_secret_change ? 'yes' : 'no'}</dd>
        </dl>
        <h4>Sessions</h4>
        <ol data-field="sessions">
          {#each plan.sessions as s, i (i)}
            <li>{s.name} ({s.path}): {s.read_blocks} read blocks, {s.write_blocks} write blocks</li>
          {/each}
        </ol>
        {#if plan.missing.length > 0}
          <h4>Missing for a live run</h4>
          <ul data-field="missing">
            {#each plan.missing as m, i (i)}<li>{m}</li>{/each}
          </ul>
        {/if}
        {#if plan.secret_views.length > 0}
          <h4>Secret views</h4>
          <ul data-field="secret-views">
            {#each plan.secret_views as v (v.key)}<li>{v.key}: {v.ranges.map((r) => `${r.size} bytes at ${r.offset}`).join(', ')}</li>{/each}
          </ul>
        {/if}

        {#if w.noDigest}
          <p class="error-text" role="alert">The core gave no plan digest, so no live run can be confirmed.</p>
        {:else}
          <label>
            Type the model name <code>{w.confirmModel}</code> to confirm this plan
            <input type="text" autocomplete="off" bind:value={typedModel} disabled={locked} />
          </label>
          {#if w.hadSecret}
            <p role="status" data-field="secret-again">The plan was made with a secret. Enter the secret again in the field above before the live run.</p>
          {/if}
          {#if w.allowSecretChange}
            <label>
              Type <code>{CHANGE_SECRET_TEXT}</code> to allow a change of secret bytes
              <input type="text" autocomplete="off" bind:value={typedSecret} disabled={locked} />
            </label>
          {/if}
          <div class="row">
            <button type="button" class="primary" onclick={live} disabled={!canLive}>Write to the radio</button>
          </div>
        {/if}
      </section>
    {/if}

    {#if w.phase === 'running' || w.steps.length > 0}
      <section aria-label="Progress">
        <h3>Progress</h3>
        <ol data-field="steps">
          {#each w.steps as s, i (i)}<li>{s}</li>{/each}
        </ol>
      </section>
    {/if}

    {#if w.result}
      <section aria-label="Result" class="result">
        {#if w.result.kind === 'written'}
          <h3>Written</h3>
          <p role="status">Write and read-back matched.</p>
          <dl>
            <dt>Radio</dt>
            <dd>{w.result.identity.model}, firmware {w.result.identity.firmware}, size {w.result.identity.size}</dd>
            <dt>Backup</dt>
            <dd data-field="backup">{w.result.backup}</dd>
            <dt>Backup SHA-256</dt>
            <dd data-field="sha256">{w.result.sha256}</dd>
            <dt>Blocks written</dt>
            <dd data-field="blocks">{w.result.blocks_written}</dd>
          </dl>
        {:else}
          <h3>Unchanged</h3>
          <p role="status">The radio already had this image. Nothing was written.</p>
          <dl>
            <dt>Backup</dt>
            <dd data-field="backup">{w.result.backup}</dd>
          </dl>
        {/if}
      </section>
    {/if}

    {#if w.failure}
      <section aria-label="Failure" class="failure">
        <div role="alert">
        <h3>Write failed</h3>
        <p data-field="code">Code: <code>{w.failure.code ?? 'none'}</code></p>
        <p data-field="message">{w.failure.message}</p>
        <p data-field="radio">{radioChangeText(w.failure.radio)}</p>
        {#if w.failure.backup}<p data-field="backup-note">{w.failure.backup}</p>{/if}
        </div>
        <p class="muted">The only way on is a new dry run.</p>
      </section>
    {/if}
  {/if}
</section>

<style>
  .check {
    display: flex;
    gap: var(--rp-space-2);
    align-items: center;
  }
  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--rp-space-1) var(--rp-space-3);
    margin: 0;
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .failure {
    border: 1px solid var(--rp-color-error);
    padding: var(--rp-space-2) var(--rp-space-3);
  }
</style>
