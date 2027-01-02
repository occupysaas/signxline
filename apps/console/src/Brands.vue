<script setup lang="ts">
import { words as section } from "./i18n";
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { brandRequest, LostSession, Refused, type Brand } from "./api";
import { editingSettings, settings } from "./queue";
import { common } from "./format";
import { visible } from "./switch";

const words = section("brands");
type Reason = keyof typeof words.reasons;

const emit = defineEmits<{ lost: []; close: [] }>();
const rows = ref<Brand[]>([]);
const draft = computed({
  get: () => settings.value.draft as Brand | undefined,
  set: draft => { settings.value = { draft, original: form(draft) }; },
});
// Logos save by themselves.
const form = (b?: Brand) => b && JSON.stringify([b.name, b.signing, b.sending,
  colors.map(c => b.colors[c] || "")]);
const busy = ref(false);
const error = ref<Reason | "unsure">();
const field = ref("");
const status = ref<() => string>();
const images = ref<Record<string, string>>({});
const slots = ["primary", "secondary", "email"] as const;
const pairs = ["header", "buttonPrimary"] as const;
const colors = ["headerBackground", "headerText", "buttonPrimaryBackground", "buttonPrimaryText"] as const;
const valid = (v: string) => /^#([a-f0-9]{3}){1,2}$/i.test(v);
const fallback = (key: string) => key.endsWith("Text") ? "#ffffff" : "#1a4f8b";
function hex(key: string) {
  const v = draft.value?.colors[key];
  if (!v || !valid(v)) return fallback(key);
  return v.length === 4 ? v.replace(/[^#]/g, "$&$&") : v;
}
function light(rgb: string) {
  return [1, 3, 5].reduce((sum, i, n) => {
    const c = parseInt(rgb.slice(i, i + 2), 16) / 255;
    return sum + [0.2126, 0.7152, 0.0722][n] * (c <= .04045 ? c / 12.92 : ((c + .055) / 1.055) ** 2.4);
  }, .05);
}
const samples = computed(() => pairs.map(key => {
  const background = hex(key + "Background"), text = hex(key + "Text");
  const bg = light(background), fg = light(text);
  const replacement = Math.max(bg, fg) / Math.min(bg, fg) < 4.5 ? (bg / .05 >= 1.05 / bg ? "black" : "white") : "";
  return { key, replacement: replacement as "black" | "white" | "", style: { backgroundColor: background, color: replacement || text } };
}));

async function focus(id: string) {
  await nextTick();
  document.getElementById(id)?.focus();
}
function release() {
  for (const url of Object.values(images.value)) URL.revokeObjectURL(url);
  images.value = {};
}
let active = true;
watch(() => !!draft.value && form(draft.value) !== settings.value.original, now => { editingSettings.value = now; }, { flush: "sync" });
onUnmounted(() => { active = false; release(); });
async function write(...request: Parameters<typeof brandRequest>) {
  settings.value.unsure = true;
  const response = await brandRequest(...request);
  settings.value.unsure = false;
  return response;
}
async function run(task: () => Promise<void>, target: string, problem: Reason) {
  if (busy.value) return;
  busy.value = true;
  status.value = error.value = undefined;
  field.value = "";
  try { await task(); }
  catch (e) {
    if (!active) return;
    if (e instanceof LostSession) return emit("lost");
    if (e instanceof Refused) settings.value.unsure = false;
    const code = e instanceof Refused ? e.status : 0;
    if ([400, 413].includes(code)) {
      field.value = target;
      const reason = e instanceof Refused ? e.logo : undefined;
      error.value = code === 413 || reason === "size" ? "logoTooLarge"
        : reason === "format" ? "logoUnreadable"
        : reason === "dimensions" ? "dimensions" : problem;
    } else {
      target = "brand-error";
      error.value = [404, 412].includes(code) ? "stale"
        : "requestFailed";
    }
  } finally {
    busy.value = false;
    if (active) await focus(!draft.value && !error.value ? "brands" : target);
  }
}
async function load() { rows.value = await (await brandRequest()).json(); }
async function list() {
  await load();
  release();
  draft.value = undefined;
}
function reload() { return run(list, "brands", "couldNotLoadBrands"); }
function back() { if (!editingSettings.value || confirm(common.abandon)) return reload(); }
onMounted(async () => {
  const unsure = settings.value.unsure;
  await (draft.value ? run(async () => {
    await load();
    for (const slot of draft.value!.logos) await image(draft.value!, slot);
  }, "brand-name", "loadLogos") : reload());
  if (unsure && active) error.value ||= "unsure";
});
function path(b: Brand, slot: string) { return "/" + b.id + "/logos/" + slot; }
async function image(b: Brand, slot: string) {
  const blob = await (await brandRequest(path(b, slot))).blob();
  if (active) images.value[slot] = URL.createObjectURL(blob);
}
function edit(b?: Brand) {
  return run(async () => {
    release();
    draft.value = b ? { ...b, colors: { ...b.colors } } :
      { id: "", name: "", signing: false, sending: false, colors: {}, logos: [], revision: "" };
    if (b) for (const slot of b.logos) await image(b, slot);
  }, "brand-name", "loadLogos");
}
function save(b: Brand) {
  const bad = colors.find(c => b.colors[c] && !valid(b.colors[c]));
  if (bad) {
    error.value = "colorError";
    field.value = bad;
    return focus(bad);
  }
  return run(async () => {
    await write(b.id ? "/" + b.id : "", b.id ? "PUT" : "POST", b.revision, JSON.stringify({
      brandName: b.name, isSigningDefault: b.signing, isSendingDefault: b.sending,
      colors: Object.entries(b.colors).filter(([, v]) => v).map(([name, value]) => ({ name, value })),
    }));
    await list();
    status.value = () => words.brandSaved;
  }, "brand-name", "nameError");
}
function remove(b: Brand) {
  if (!confirm(words.confirmDelete({ name: visible(b.name) }))) return;
  return run(async () => {
    await write("/" + b.id, "DELETE", b.revision);
    await list();
    status.value = () => words.brandDeleted;
  }, "brands", "deleteFailed");
}
function logo(b: Brand, slot: string, event?: Event) {
  const input = event?.target as HTMLInputElement | undefined;
  const file = input?.files?.[0];
  if (input && !file) return;
  if (input) input.value = "";
  return run(async () => {
    const saved: Brand = await (await write(path(b, slot), file ? "PUT" : "DELETE", b.revision, file)).json();
    b.revision = saved.revision;
    b.logos = saved.logos;
    if (images.value[slot]) URL.revokeObjectURL(images.value[slot]);
    delete images.value[slot];
    if (file) await image(b, slot);
    status.value = () => file ? words.logoSaved : words.logoRemoved;
  }, slot, "logoError");
}
</script>

<template>
  <h2 id="brands" tabindex="-1">{{ words.brands }}</h2>
  <p role="status">{{ busy ? common.working : status?.() }}</p>
  <p v-if="error" id="brand-error" tabindex="-1" role="alert">{{ error === "unsure" ? common.settingsUnsure : words.reasons[error] }}</p>
  <button v-if="error" :disabled="busy" @click="back">{{ words.reloadBrandList }}</button>
  <fieldset :disabled="busy">
    <legend>{{ draft ? (draft.id ? words.editBrand : words.newBrand) : words.accountBrands }}</legend>
    <template v-if="!draft">
      <button @click="edit()">{{ words.newBrand }}</button>
      <ul>
        <li v-for="b in rows" :key="b.id">
          <button @click="edit(b)"><bdi>{{ words.edit({ name: visible(b.name) }) }}</bdi></button>
          <span v-if="b.signing"> {{ words.signingDefault }}</span>
          <span v-if="b.sending"> {{ words.sendingDefault }}</span>
          <button @click="remove(b)"><bdi>{{ words.delete({ name: visible(b.name) }) }}</bdi></button>
        </li>
      </ul>
      <button @click="emit('close')">{{ words.backToEnvelopes }}</button>
    </template>
    <template v-else>
      <form @submit.prevent="save(draft)">
        <label>{{ words.brandName }} <input id="brand-name" v-model="draft.name" required
          :aria-describedby="field === 'brand-name' ? 'brand-error' : undefined" /></label>
        <label><input v-model="draft.signing" type="checkbox" /> {{ words.signingDefault }}</label>
        <label><input v-model="draft.sending" type="checkbox" /> {{ words.sendingDefault }}</label>
        <h3>{{ words.colours }}</h3>
        <p>{{ words.colorHint }}</p>
        <div v-for="c in colors" :key="c">
          <label>{{ words[c].label }} <input :id="c" v-model="draft.colors[c]" :placeholder="fallback(c)"
            :aria-invalid="field === c" :aria-describedby="field === c ? 'brand-error' : undefined" /></label>
          <label>{{ words[c].pick }} <input type="color" :value="hex(c)"
            @input="draft.colors[c] = ($event.target as HTMLInputElement).value" /></label>
        </div>
        <h3>{{ words.preview }}</h3>
        <div v-for="sample in samples" :key="sample.key">
          <span :style="sample.style" :class="{ button: sample.key === 'buttonPrimary' }">{{ words[sample.key].label }}</span>
          <p v-if="sample.replacement" role="status">{{ words[sample.key][sample.replacement] }}</p>
        </div>
        <button>{{ words.saveBrand }}</button>
      </form>
      <h3>{{ words.logos }}</h3>
      <p v-if="!draft.id">{{ words.saveTheBrandFirst }}</p>
      <template v-else>
        <p>{{ words.logoChangesSaveImmediately }}</p>
        <div v-for="slot in slots" :key="slot">
          <img v-if="images[slot]" :src="images[slot]" :alt="words[slot].alt" />
          <label>{{ draft.logos.includes(slot) ? words[slot].replace : words[slot].add }}
            <input :id="slot" type="file" accept="image/png,image/jpeg,image/gif" @change="logo(draft, slot, $event)"
              :aria-describedby="field === slot ? 'brand-error' : undefined" />
          </label>
          <button v-if="draft.logos.includes(slot)" @click="logo(draft, slot)">{{ words[slot].remove }}</button>
        </div>
      </template>
      <button @click="back">{{ words.backToBrands }}</button>
    </template>
  </fieldset>
</template>

<style scoped>
fieldset { min-width: 0; }
img { display: block; max-width: 100%; max-height: 8rem; }
label { display: inline-block; max-width: 100%; margin-block: .4rem; }
form span { display: block; padding: .75rem; margin-block: .5rem; }
.button { width: fit-content; border-radius: .4rem; }
</style>
