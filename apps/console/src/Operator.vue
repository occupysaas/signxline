<script setup lang="ts">
import { words as section, locale, number } from "./i18n";
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { LostSession, operatorRequest, type HostedAccount, type HostedRow } from "./api";
import { localInstant } from "./display";
import { discard } from "./members";
import { editingSettings, resetSettings, settings } from "./queue";
import { common } from "./format";
import { visible } from "./switch";

const words = section("operator");
type Reason = keyof typeof words.reasons;

type Mode = "default" | "unlimited" | "limit";
interface Limit { field: string; mode: Mode; value: string }
type Draft = { kind: "limits"; id: string; limits: Limit[] }
  | { kind: "suspend"; id: string; level: "" | "sending" | "all"; reason: string };
const emit = defineEmits<{ lost: []; close: [] }>();
const names: Record<string, string> = words.names;
const levels = words.levels;
const size = 50;
const rows = ref<HostedRow[]>();
const total = ref(0);
const offset = ref(0);
const filter = ref({ search: "", suspended: false });
const typed = ref({ search: "", suspended: false });
const account = ref<HostedAccount>();
const busy = ref(false);
const status = ref<() => string>();
const error = ref<Reason | "unsure">();
const draft = computed(() => settings.value.draft as Draft | undefined);
watch(draft, value => {
  editingSettings.value = !!value && JSON.stringify(value) !== settings.value.original;
}, { deep: true, immediate: true, flush: "sync" });
let active = true;
onUnmounted(() => { active = false; });

const heading = computed(() => !account.value ? words.allAccounts : draft.value?.kind === "limits" ? words.changeLimits
  : draft.value ? words.suspendAccount : words.account);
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
    const { status: code = 0, reason = "" } = e as { status?: number; reason?: string };
    if (code >= 400 && code < 500) settings.value.unsure = false;
    error.value = Object.hasOwn(words.reasons, reason) ? reason as Reason
      : code === 404 ? "missing"
      : "requestFailed";
  } finally {
    busy.value = false;
    await focus(error.value ? "operator-error" : "operator");
  }
}
function list(start = offset.value, by = filter.value) {
  return run(async () => {
    const query = new URLSearchParams({ offset: String(start) });
    if (by.search) query.set("search", by.search);
    if (by.suspended) query.set("suspended", "true");
    const data = await operatorRequest("?" + query);
    // Until then the old rows stay, with the page and search that they belong to.
    offset.value = start;
    filter.value = by;
    rows.value = data.accounts;
    total.value = data.total;
    account.value = undefined;
  });
}
function show(id: string) {
  return run(async () => { account.value = await operatorRequest("/" + id); });
}
/** Back to how it is now, without what was typed. */
function reload() {
  if (draft.value && !account.value) return show(draft.value.id);
  if (!discard()) return;
  resetSettings();
  return account.value ? show(account.value.id) : list();
}
function open(value: Draft) {
  settings.value = { draft: value, original: JSON.stringify(value) };
  void focus("operator");
}
function change(path: string, method: string, body: object, done: () => string) {
  return run(async () => {
    const form = settings.value;
    form.unsure = true;
    const now = await operatorRequest("/" + account.value!.id + path, method, body);
    if (settings.value !== form) return;
    resetSettings();
    account.value = now;
    status.value = done;
  });
}
function editLimits(a: HostedAccount) {
  open({ kind: "limits", id: a.id, limits: a.limits.map(l => ({ field: l.field,
    mode: l.own === null ? "default" : l.own === "unlimited" ? "unlimited" : "limit",
    value: typeof l.own === "number" ? String(l.own) : "" })) });
}
const chosen = (l: Limit) => l.mode === "limit" ? Number(l.value) : l.mode;
function saveLimits(d: Draft & { kind: "limits" }) {
  const before = (JSON.parse(settings.value.original!) as typeof d).limits;
  const body: Record<string, string | number> = {};
  // Another operator may have changed the others meanwhile.
  d.limits.forEach((l, n) => {
    if (chosen(l) !== chosen(before[n])) body[l.field] = chosen(l);
  });
  return change("/limits", "PUT", body, () => words.limitsChanged);
}
function suspend(d: Draft & { kind: "suspend" }) {
  return change("/suspension", "PUT", { level: d.level, reason: d.reason }, () => words.accountSuspended);
}
function resume(a: HostedAccount) {
  if (confirm(words.lift({ name: visible(a.name) })))
    return change("/suspension", "DELETE", {}, () => words.suspensionLifted);
}
const mebibytes = (n: number) => words.mib({ size: (n / 1048576).toLocaleString(locale(), { maximumFractionDigits: 1 }) });
const limit = (n: number | null) => n === null ? words.noLimit : number(n);
const shown = (l: HostedAccount["limits"][number]) => l.own === null ? words.defaultLimit({ limit: limit(l.default) })
  : l.own === "unlimited" ? words.noLimit : number(l.own);
onMounted(async () => {
  // What was typed outlives a hidden tab.
  const { unsure } = settings.value, form = draft.value;
  await (form ? show(form.id) : list());
  if (unsure && active) error.value ||= "unsure";
});
</script>

<template>
  <section>
    <h2 id="operator" tabindex="-1">{{ heading }}</h2>
    <p role="status">{{ busy ? common.working : status?.() }}</p>
    <p v-if="error" id="operator-error" tabindex="-1" role="alert">{{ error === "unsure" ? common.settingsUnsure : words.reasons[error] }}
      <button @click="reload">{{ words.loadAgain }}</button>
    </p>
    <fieldset :disabled="busy">
      <template v-if="account">
        <h3><bdi>{{ visible(account.name) }}</bdi></h3>
        <p><code>{{ account.id }}</code></p>
        <form v-if="draft?.kind === 'limits'" @submit.prevent="saveLimits(draft)">
          <p>{{ words.limitHelp }}</p>
          <div v-for="(l, n) in draft.limits" :key="l.field" role="group" :aria-labelledby="'limit-' + l.field" class="limit">
            <span :id="'limit-' + l.field">{{ names[l.field] ?? l.field }}</span>
            <select v-model="l.mode" :aria-label="words.kind({ name: names[l.field] ?? l.field })">
              <option value="default">{{ words.defaultLimit({ limit: limit(account.limits[n].default) }) }}</option>
              <option value="unlimited">{{ words.unlimited }}</option>
              <option value="limit">{{ words.atMost }}</option>
            </select>
            <input v-if="l.mode === 'limit'" v-model="l.value" :aria-label="words.max({ name: names[l.field] ?? l.field })"
              required inputmode="numeric" pattern="[0-9]{1,10}" :title="words.whole" />
          </div>
          <button>{{ words.saveLimits }}</button>{{ " " }}
          <button type="button" @click="reload">{{ words.cancel }}</button>
        </form>
        <form v-else-if="draft" @submit.prevent="suspend(draft)">
          <div role="radiogroup" aria-labelledby="level">
            <p id="level">{{ words.whatToStop }}</p>
            <label class="choice"><input v-model="draft.level" type="radio" name="level" value="sending" required />
              <span>{{ words.stopSending }}</span></label>
            <label class="choice"><input v-model="draft.level" type="radio" name="level" value="all" required />
              <span>{{ words.stopAll }}</span></label>
          </div>
          <label>{{ words.reason }} <input v-model="draft.reason" required maxlength="500" aria-describedby="reason-help" /></label>
          <p id="reason-help">{{ words.reasonHelp }}</p>
          <button>{{ words.suspendAccount }}</button>{{ " " }}
          <button type="button" @click="reload">{{ words.cancel }}</button>
        </form>
        <template v-else>
          <p v-if="account.suspension"><bdi>{{ words.since[account.suspension.level]({ date: localInstant(account.suspension.since), reason: visible(account.suspension.reason) }) }}</bdi></p>
          <dl>
            <dt>{{ words.made }}</dt><dd>{{ localInstant(account.created) }}</dd>
            <dt>{{ words.envelopesThisMonth }}</dt><dd>{{ words.all({ now: account.usage.envelopesThisMonth, total: account.usage.envelopes }) }}</dd>
            <dt>{{ words.recipientsToday }}</dt><dd>{{ words.all({ now: account.usage.recipientsToday, total: account.usage.recipients }) }}</dd>
            <dt>{{ words.usersWithOpenInvitations }}</dt><dd>{{ number(account.usage.users) }}</dd>
            <dt>{{ words.storedFiles }}</dt><dd>{{ mebibytes(account.usage.storedBytes) }}</dd>
          </dl>
          <p>{{ words.utc }}</p>
          <h3>{{ words.limits }}</h3>
          <dl>
            <template v-for="l in account.limits" :key="l.field"><dt>{{ names[l.field] ?? l.field }}</dt><dd>{{ shown(l) }}</dd></template>
          </dl>
          <button @click="editLimits(account)">{{ words.changeLimits }}</button>{{ " " }}
          <button @click="open({ kind: 'suspend', id: account.id, level: account.suspension?.level ?? '', reason: account.suspension?.reason ?? '' })">{{
            account.suspension ? words.changeSuspension : words.suspendAccount }}</button>{{ " " }}
          <button v-if="account.suspension" @click="resume(account)">{{ words.liftSuspension }}</button>{{ " " }}
          <button @click="list()">{{ words.backToAllAccounts }}</button>
        </template>
      </template>
      <template v-else>
        <form @submit.prevent="list(0, { ...typed })">
          <label>{{ words.nameOrWholeAccount }} <input v-model="typed.search" type="search" maxlength="200" /></label>
          <label class="choice"><input v-model="typed.suspended" type="checkbox" /> <span>{{ words.onlySuspendedAccounts }}</span></label>
          <button>{{ words.search }}</button>
        </form>
        <template v-if="rows">
          <p>{{ words.total({ total }) }}</p>
          <ul>
            <li v-for="a in rows" :key="a.id">
              <a :href="'#' + a.id" @click.prevent="show(a.id)"><bdi>{{ visible(a.name) }}</bdi></a>
              <strong v-if="a.suspended"> {{ levels[a.suspended] }}</strong>
              <div><code>{{ a.id }}</code></div>
              <div>{{ words.envelopesThisMonth }}: {{ number(a.envelopes) }} · {{ words.users }}: {{ number(a.users) }}</div>
            </li>
          </ul>
          <button v-if="offset" @click="list(Math.max(0, offset - size))">{{ words.previous }}</button>
          <button v-if="offset + size < total" @click="list(offset + size)">{{ words.next }}</button>
        </template>
        <button @click="emit('close')">{{ words.backToEnvelopes }}</button>
      </template>
    </fieldset>
  </section>
</template>

<style scoped>
fieldset { min-width: 0; }
code { overflow-wrap: anywhere; user-select: all; }
label, .limit { display: block; max-width: 100%; margin-block: .4rem; }
.limit { display: flex; flex-wrap: wrap; align-items: center; gap: .5rem; }
.limit > span { flex: 1 0 12rem; }
.choice { display: flex; align-items: center; gap: .5rem; }
.choice input { flex: none; margin: 0; }
ul { padding: 0; list-style: none; }
li { margin-block: 1rem; }
dd { margin: 0; }
</style>
