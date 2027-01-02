<script setup lang="ts">
import { words as section } from "./i18n";
import { computed, nextTick, onMounted, onUnmounted, ref } from "vue";
import { LostSession, settingsRequest } from "./api";
import { discard, type Group, type Profile, type Member, type Grant, type Save } from "./members";
import { resetSettings, settings } from "./queue";
import { common } from "./format";
import People from "./AccountPeople.vue";
import Groups from "./Groups.vue";
import SharedAccess from "./SharedAccess.vue";

const words = section("members");
type Reason = keyof typeof words.reasons;

defineProps<{ mail: boolean }>();
const emit = defineEmits<{ lost: []; refresh: []; close: [] }>();
const parts: Record<string, string> = words.parts;
const part = computed(() => settings.value.part ?? "people");
const groups = ref<Group[]>([]);
const profiles = ref<Profile[]>([]);
const brands = ref<{ id: string; name: string }[]>([]);
const members = ref<Member[]>([]);
const grants = ref<Grant[]>([]);
const offset = ref(0);
const total = ref(0);
const filter = ref({ search: "", status: "" });
const busy = ref(false);
const status = ref<() => string>();
const error = ref<Reason | "unsure">();
const version = ref(0);
let active = true;
onUnmounted(() => { active = false; });

async function request(path: string, method = "GET", revision?: string, body?: object) {
  const response = await settingsRequest("members", path, method, revision, JSON.stringify(body));
  settings.value.unsure = false;
  if (response.ok) return response;
  const reason = (await response.json().catch(() => null))?.reason;
  if (response.status === 401) throw new LostSession();
  if (response.status === 403 && !reason) throw new LostSession("403");
  if (response.status === 412) throw "stale";
  throw Object.hasOwn(words.reasons, reason) ? reason : "requestFailed";
}
async function run(task: () => Promise<void>) {
  if (busy.value) return;
  busy.value = true;
  error.value = status.value = undefined;
  try { await task(); }
  catch (e) {
    if (!active) return;
    if (e instanceof LostSession) return e.message === "403" ? emit("refresh") : emit("lost");
    error.value = typeof e === "string" && Object.hasOwn(words.reasons, e) ? e as Reason : "offline";
  } finally {
    busy.value = false;
    await nextTick();
    if (active) document.getElementById(error.value ? "member-error" : "part")?.focus();
  }
}
async function load() {
  if (part.value !== "shared") {
    const data = await (await request("groups")).json();
    groups.value = data.groups;
    profiles.value = data.profiles;
    brands.value = data.brands ?? [];
  }
  if (part.value !== "groups") {
    const path = part.value === "people" ? "members?" + new URLSearchParams(filter.value) + "&" : "grants?";
    const data = await (await request(path + "offset=" + offset.value)).json();
    total.value = data.total;
    members.value = data.members ?? [];
    grants.value = data.grants ?? [];
  }
  version.value++;
}
function show(name: string, start = 0, query = filter.value) {
  if (busy.value || !discard()) return;
  resetSettings(name);
  offset.value = start;
  filter.value = query;
  version.value = 0;
  void run(load);
}
const save: Save = (path, method, message, revision, body, leave) => run(async () => {
  const form = settings.value;
  form.unsure = true;
  await request(path, method, revision, body);
  if (settings.value === form) resetSettings(form.part);
  if (!active) return;
  if (leave) return emit("refresh");
  status.value = message;
  version.value = 0;
  await load();
});
onMounted(async () => {
  const unsure = settings.value.unsure;
  await run(load);
  if (unsure && active) error.value ||= "unsure";
});
</script>

<template>
  <section class="members">
    <h2>{{ words.managePeople }}</h2>
    <nav :aria-label="words.managePeople">
      <a v-for="(_, name) in parts" :key="name" href="#part" :aria-current="part === name ? 'page' : undefined"
        @click.prevent="show(name)">{{ parts[name] }}</a>
    </nav>
    <p role="status">{{ busy ? common.working : status?.() }}</p>
    <p v-if="error" id="member-error" tabindex="-1" role="alert">{{ error === "unsure" ? common.settingsUnsure : words.reasons[error] }}
      <button @click="show(part, offset)">{{ words.loadAgain }}</button>
    </p>
    <h3 id="part" tabindex="-1">{{ parts[part] }}</h3>
    <fieldset :disabled="busy">
      <template v-if="version">
        <People v-if="part === 'people'" :key="version" :rows="members" :groups :profiles :save :mail :filter
          @search="show(part, 0, $event)" />
        <Groups v-else-if="part === 'groups'" :key="version" :groups :profiles :brands :save />
        <SharedAccess v-else :rows="grants" :save />
        <template v-if="part !== 'groups'">
          <p>{{ words.total({ total }) }}</p>
          <button v-if="offset" @click="show(part, offset - 50)">{{ words.previous }}</button>
          <button v-if="offset + 50 < total" @click="show(part, offset + 50)">{{ words.next }}</button>
        </template>
      </template>
      <button @click="discard() && emit('close')">{{ words.backToEnvelopes }}</button>
    </fieldset>
  </section>
</template>

<style scoped>
nav { display: flex; gap: 1rem; flex-wrap: wrap; }
</style>
