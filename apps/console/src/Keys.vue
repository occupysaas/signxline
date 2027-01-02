<script setup lang="ts">
import { words as section, locale } from "./i18n";
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { keyRequest, LostSession, type IntegrationKey } from "./api";
import { discard } from "./members";
import { editingSettings, resetSettings, settings } from "./queue";
import { common } from "./format";
import { visible } from "./switch";

const words = section("keys");
type Reason = keyof typeof words.reasons;

type Draft = { kind: "key"; name: string; uris: string; scopes: string[] }
  | { kind: "rsa"; id: string; name: string; pem: string }
  // Shown once. It waits here while the person looks for a place to keep it.
  | { kind: "secret"; id: string; name: string; secret: string };
const emit = defineEmits<{ lost: []; close: [] }>();
const scopes = computed(() => [
  { name: "signature", label: words.signature },
  { name: "impersonation", label: words.impersonation },
  { name: "extended", label: words.extended },
]);
const rows = ref<IntegrationKey[]>();
const busy = ref(false);
const status = ref<() => string>();
const error = ref<Reason | "unsure" | { detail: string }>();
const draft = computed(() => settings.value.draft as Draft | undefined);
watch(draft, value => {
  editingSettings.value = !!value && (value.kind === "secret" || JSON.stringify(value) !== settings.value.original);
}, { deep: true, immediate: true, flush: "sync" });
let active = true;
onUnmounted(() => { active = false; });

function open(value: Draft) {
  settings.value = { draft: value, original: JSON.stringify(value) };
  void focus("keys");
}
async function focus(id: string) {
  await nextTick();
  if (active) document.getElementById(id)?.focus();
}
async function run(task: () => Promise<void>) {
  if (busy.value) return;
  busy.value = true;
  error.value = status.value = undefined;
  try { await task(); }
  catch (e) {
    if (!active) return;
    if (e instanceof LostSession) return emit("lost");
    const { status: code = 0, reason = "", detail = "" } = e as { status?: number; reason?: string; detail?: string };
    if (code >= 400 && code < 500) settings.value.unsure = false;
    error.value = Object.hasOwn(words.reasons, reason) ? reason as Reason
      : reason && detail ? { detail }
      : code === 404 ? "missing"
      : "requestFailed";
  } finally {
    busy.value = false;
    await focus(error.value ? "key-error" : "keys");
  }
}
async function load() { rows.value = (await (await keyRequest()).json()).keys; }
function reload() {
  if (!discard()) return;
  resetSettings();
  return run(load);
}
/** Then shows `next` of the answer, unless the person has gone elsewhere. */
async function change(path: string, method: string, body?: object, next?: (answer: { secret: string }) => Draft) {
  const form = settings.value;
  form.unsure = true;
  const answer = await (await keyRequest(path, method, body)).json();
  if (settings.value !== form) return;
  resetSettings();
  if (next) settings.value = { draft: next(answer) };
}
function make(d: Draft & { kind: "key" }) {
  return run(async () => {
    const redirectUris = d.uris.split("\n").map(u => u.trim()).filter(Boolean);
    await change("", "POST", { name: d.name, redirectUris, scopes: d.scopes });
    status.value = () => words.keyMade;
    await load();
  });
}
function addRsa(d: Draft & { kind: "rsa" }) {
  return run(async () => {
    await change("/" + d.id + "/rsa", "POST", { pem: d.pem });
    status.value = () => words.publicKeyAdded;
    await load();
  });
}
function addSecret(k: IntegrationKey) {
  return run(async () => {
    await change("/" + k.id + "/secrets", "POST", undefined, ({ secret }) => ({ kind: "secret", id: k.id, name: k.name, secret }));
    await load();
  });
}
function remove(path: string, question: string, done: () => string) {
  if (!confirm(question)) return;
  return run(async () => {
    await change(path, "DELETE");
    status.value = done;
    await load();
  });
}
/** What a screen reader says for the key. Two can have the same name. */
const label = (k: IntegrationKey) => visible(k.name)
  + (rows.value!.filter(r => visible(r.name) === visible(k.name)).length > 1 ? " " + k.id.slice(0, 8) : "");
const day = (at: string) => new Date(at).toLocaleDateString(locale(), { dateStyle: "medium" });
onMounted(async () => {
  const unsure = settings.value.unsure;
  await run(load);
  if (unsure && active) error.value ||= "unsure";
});
</script>

<template>
  <section>
    <h2 id="keys" tabindex="-1">{{ draft?.kind === "key" ? words.newIntegrationKey : draft?.kind === "rsa" ? words.addAPublicKey
      : draft ? words.newClientSecret : words.integrationKeys }}</h2>
    <p role="status">{{ busy ? common.working : status?.() }}</p>
    <p v-if="error" id="key-error" tabindex="-1" role="alert">{{ error === "unsure" ? common.settingsUnsure : typeof error === "object" ? words.unusable(error) : words.reasons[error] }}
      <button v-if="draft?.kind !== 'secret'" @click="reload">{{ words.loadAgain }}</button>
    </p>
    <fieldset :disabled="busy">
      <form v-if="draft?.kind === 'key'" @submit.prevent="make(draft)">
        <label>{{ words.name }} <input v-model="draft.name" required maxlength="100" aria-describedby="name-help" /></label>
        <p id="name-help">{{ words.nameHelp }}</p>
        <label>{{ words.redirects }}
          <textarea v-model="draft.uris" rows="3" spellcheck="false" aria-describedby="uris-help" /></label>
        <p id="uris-help">{{ words.redirectHelp }}</p>
        <div role="group" aria-labelledby="scopes">
          <p id="scopes">{{ words.theApplicationMay }}</p>
          <label v-for="s in scopes" :key="s.name" class="choice"><input v-model="draft.scopes" type="checkbox" :value="s.name" />
            <span>{{ s.label }} <code>{{ s.name }}</code></span></label>
        </div>
        <button>{{ words.makeKey }}</button>{{ " " }}
        <button type="button" @click="reload">{{ words.cancel }}</button>
      </form>
      <form v-else-if="draft?.kind === 'rsa'" @submit.prevent="addRsa(draft)">
        <p><bdi>{{ words.forKey({ name: visible(draft.name) }) }}</bdi></p>
        <label>{{ words.pem }}
          <textarea v-model="draft.pem" required rows="8" spellcheck="false" aria-describedby="pem-help" /></label>
        <p id="pem-help">{{ words.pemHelp }}</p>
        <button>{{ words.addPublicKey }}</button>{{ " " }}
        <button type="button" @click="reload">{{ words.cancel }}</button>
      </form>
      <template v-else-if="draft?.kind === 'secret'">
        <p><bdi>{{ words.forKey({ name: visible(draft.name) }) }}</bdi> <strong>{{ words.storeNow }}</strong></p>
        <p><code id="secret">{{ draft.secret }}</code></p>
        <button @click="resetSettings(); focus('keys')">{{ words.iHaveStoredIt }}</button>
      </template>
      <template v-else-if="rows">
        <p>{{ words.introduction }}</p>
        <button @click="open({ kind: 'key', name: '', uris: '', scopes: ['signature'] })">{{ words.newKey }}</button>
        <p v-if="!rows.length">{{ words.thereAreNoKeys }}</p>
        <section v-for="k in rows" :key="k.id" :aria-labelledby="'key-' + k.id">
          <h3 :id="'key-' + k.id"><bdi>{{ visible(k.name) }}</bdi></h3>
          <dl>
            <dt>{{ words.integrationKey }}</dt><dd><code>{{ k.id }}</code></dd>
            <dt>{{ words.made }}</dt><dd>{{ k.operator ? words.operatorDate({ date: day(k.created) }) : day(k.created) }}
              <template v-if="k.disabled">. <strong>{{ words.disabled }}</strong></template></dd>
            <dt>{{ words.mayUse }}</dt><dd>{{ k.scopes.join(", ") }}</dd>
            <template v-if="k.redirectUris.length">
              <dt>{{ words.redirectAddresses }}</dt><dd><div v-for="u in k.redirectUris" :key="u"><code>{{ u }}</code></div></dd>
            </template>
            <template v-for="group in [{ rows: k.secrets, path: 'secrets' as const }, { rows: k.rsa, path: 'rsa' as const }]"
              :key="group.path">
              <template v-for="(c, n) in group.rows" :key="c.id">
                <dt>{{ group.rows.length > 1 ? words[group.path].numbered({ index: n + 1 }) : words[group.path].label }}</dt>
                <dd>{{ group.path === 'rsa' ? words.addedRsa({ date: day(c.created), id: c.id }) : words.added({ date: day(c.created) }) }}{{ " " }}
                  <button v-if="!k.operator" :aria-label="words[group.path].remove({ index: n + 1, name: label(k) })"
                    @click="remove(`/${k.id}/${group.path}/${c.id}`, words[group.path].question, () => words[group.path].done)">{{ words.remove }}</button></dd>
              </template>
            </template>
          </dl>
          <template v-if="!k.operator">
            <button :aria-label="words.addSecret({ name: label(k) })" @click="addSecret(k)">{{ words.addClientSecret }}</button>{{ " " }}
            <button :aria-label="words.addPublic({ name: label(k) })"
              @click="open({ kind: 'rsa', id: k.id, name: k.name, pem: '' })">{{ words.addPublicKey }}</button>{{ " " }}
            <button :aria-label="words.deleteNamed({ name: label(k) })"
              @click="remove('/' + k.id, words.deleteKey({ name: label(k) }), () => words.keyDeleted)">{{ words.delete }}</button>
          </template>
        </section>
        <p>{{ words.credentialsHelp }}</p>
        <button @click="emit('close')">{{ words.backToEnvelopes }}</button>
      </template>
    </fieldset>
  </section>
</template>

<style scoped>
fieldset { min-width: 0; }
code { overflow-wrap: anywhere; }
dd code, #secret { user-select: all; }
label, textarea { display: block; max-width: 100%; }
label { margin-block: .4rem; }
.choice { display: flex; align-items: center; gap: .5rem; }
.choice input { flex: none; margin: 0; }
textarea { box-sizing: border-box; width: 40rem; font-family: monospace; }
dd { margin: 0; }
</style>
