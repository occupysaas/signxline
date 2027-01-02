<script setup lang="ts">
import { words as section } from "./i18n";
import { allowed } from "./rights";
import { computed, ref, watch } from "vue";
import type { FieldInfo, PageInfo, Person, PropertiesEdit } from "./api";
import { label } from "./display";
import { applicable, below, current, fonts, problem, same, sizes } from "./properties";
import { type as keep, type Work } from "./queue";
import { kinds } from "./format";
import { visible } from "./switch";

const words = section("properties");

const props = defineProps<{ field: FieldInfo; fields: FieldInfo[]; people: Person[]; page?: PageInfo; locked: boolean; work: Work }>();
const emit = defineEmits<{ apply: [edit: PropertiesEdit]; duplicate: []; remove: [] }>();

const stored = computed(() => current(props.field, props.fields));
const copy = (edit: PropertiesEdit): PropertiesEdit => JSON.parse(JSON.stringify(edit));
const form = ref(copy(props.work.settings?.[props.field.id] ?? stored.value));
const touched = computed(() => !same(form.value, stored.value));
watch(stored, (now, before) => {
  if (same(form.value, before)) form.value = copy(props.work.settings?.[now.id] ?? now);
  if (same(form.value, now)) keep(props.work, now.id);
});
// Kept while another field is looked at, and counted as not saved.
const warning = ref(false);
watch(form, now => {
  warning.value = false;
  keep(props.work, touched.value ? copy(now) : now.id, stored.value);
}, { deep: true });

const offered = computed(() => props.work.base?.fieldTypes.some(t => t.type === (props.field.groupId ? "radioGroup" : props.field.type)));
const has = (name: string) => applicable(props.field.type).includes(name);
const list = computed(() => props.field.type === "list");
const wrong = computed(() => touched.value ? problem(props.field.type, form.value) : undefined);
const text = computed(() => props.field.type === "note" ? words.note : words.text);
const options = computed(() => form.value.props.options ?? []);
const room = computed(() => {
  if (list.value || !props.page) return;
  const mine = options.value.flatMap(o => o.box ?? props.fields.filter(f => f.id === o.id && f.page === props.field.page).map(f => f.box));
  return below(mine.length ? mine : [props.field.box], props.page);
});
function more() {
  const taken = new Set(options.value.flatMap(o => [o.value, o.name]));
  let next = options.value.length + 1;
  while (taken.has(String(next))) next++;
  const value = String(next);
  options.value.push({ value, selected: false, ...list.value ? { name: value } : { box: room.value } });
}
function up(i: number) {
  options.value.splice(i - 1, 0, ...options.value.splice(i, 1));
}
function choose(chosen: number) {
  options.value.forEach((o, i) => { o.selected = i === chosen; });
}
function apply() {
  if (wrong.value) return;
  const originals = props.work.originals;
  const now = stored.value;
  if (originals?.[now.id] && !same(originals[now.id], now)) {
    originals[now.id] = copy(now);
    warning.value = true;
    return;
  }
  warning.value = false;
  const { props: p, ...edit } = copy(form.value);
  // An empty input is the default. A text may be empty on purpose.
  const given = Object.entries(p).filter(([, v]) => v !== "" && v !== null);
  emit("apply", { ...edit, props: Object.fromEntries(given) });
}
</script>

<template>
  <form @submit.prevent="apply">
    <fieldset>
      <legend>{{ words.title }}: {{ label(kinds, field.type) }}</legend>
      <p v-if="locked">{{ words.locked }}</p>
      <p v-if="Object.hasOwn(words.filled, field.type)">{{ label(words.filled, field.type) }}</p>
      <label v-if="allowed(work.base?.rights ?? [], 'owner')">{{ words.owner }}
        <select v-model="form.ownerId" name="owner" :disabled="locked">
          <option v-for="p in people" :key="p.id" :value="p.id">{{ visible(p.name) }}</option>
        </select>
      </label>
      <label>{{ field.groupId ? words.group : words.label }}
        <input v-model="form.label" name="label" autocomplete="off" :disabled="locked" /></label>
      <label v-if="has('required')"><input v-model="form.props.required" name="required" type="checkbox" /> {{ words.required }}</label>
      <label v-if="has('scale')">{{ words.scale }}
        <input v-model.number="form.props.scale" name="scale" type="number" min="0.5" max="2" step="any" required /></label>
      <label v-if="has('text')" class="wide">{{ text }}
        <textarea v-if="field.type === 'note' || field.type === 'text'" v-model="form.props.text" name="text" rows="3" />
        <input v-else v-model="form.props.text" name="text" autocomplete="off" :aria-describedby="Object.hasOwn(words.format, field.type) ? 'format' : undefined" />
      </label>
      <template v-if="has('decimal')">
        <label v-for="name in (['decimal', 'lower', 'upper'] as const)" :key="name">{{ words[name] }}
          <input v-model="form.props[name]" :name="name" inputmode="decimal" autocomplete="off" aria-describedby="format" /></label>
      </template>
      <p v-if="Object.hasOwn(words.format, field.type)" id="format">{{ label(words.format, field.type) }}</p>
      <label v-if="has('checked')"><input v-model="form.props.checked" name="checked" type="checkbox" /> {{ words.checked }}</label>
      <template v-if="has('font')">
        <label>{{ words.font }}
          <select v-model="form.props.font" name="font">
            <option :value="undefined">{{ words.usual }}</option>
            <option v-for="f in fonts" :key="f">{{ f }}</option>
          </select>
        </label>
        <label>{{ words.size }}
          <select v-model="form.props.size" name="size">
            <option :value="undefined">{{ words.usual }}</option>
            <option v-for="n in sizes" :key="n" :value="n">{{ words.points({ n: n }) }}</option>
          </select>
        </label>
      </template>
      <fieldset v-if="has('options')" class="wide">
        <legend>{{ words.options }}</legend>
        <ol>
          <li v-for="(o, i) in options" :key="i">
            <input v-if="list" v-model="o.name" :name="'name' + i" :aria-label="words.name({ n: i + 1 })" autocomplete="off" />
            <input v-model="o.value" :name="'value' + i" :aria-label="words.value({ n: i + 1 })" autocomplete="off" :disabled="locked" />
            <input type="radio" name="first" :checked="o.selected" :aria-label="words.first({ n: i + 1 })" @change="choose(i)" />
            <button v-if="list" type="button" :disabled="locked || !i" :aria-label="words.up({ n: i + 1 })" @click="up(i)">↑</button>
            <button type="button" :disabled="locked || options.length < 2" :aria-label="words.drop({ n: i + 1 })" @click="options.splice(i, 1)">×</button>
          </li>
        </ol>
        <label><input type="radio" name="first" :checked="!options.some(o => o.selected)" @change="choose(-1)" /> {{ words.none }}</label>
        <button type="button" :disabled="locked || (!list && (!offered || !room))" @click="more">{{ words.more }}</button>
        <p v-if="!list && page && !room">{{ words.full }}</p>
      </fieldset>
      <p v-if="wrong" role="alert">{{ words.problems[wrong] }}</p>
      <div class="wide">
        <p v-if="warning" role="alert"><bdi>{{ words.changed({ name: visible(stored.label) }) }}</bdi></p>
        <button :disabled="!touched || !!wrong">{{ words.apply }}</button>
        <button type="button" :disabled="!touched" @click="form = copy(stored)">{{ words.reset }}</button>
        <button v-if="offered && allowed(work.base?.rights ?? [], 'duplicate')" type="button" :disabled="locked || !page" @click="emit('duplicate')">{{ words.duplicate }}</button>
        <button v-if="allowed(work.base?.rights ?? [], 'delete')" type="button" :disabled="locked" @click="emit('remove')">{{ words.remove }}</button>
        <p v-if="field.groupId">{{ words.whole }}</p>
      </div>
    </fieldset>
  </form>
</template>

<style scoped>
fieldset { display: flex; flex-wrap: wrap; gap: 0.75rem; align-items: end; min-width: 0; }
fieldset > p, .wide { flex-basis: 100%; margin: 0; }
textarea { display: block; font: inherit; width: 100%; box-sizing: border-box; }
ol { padding-inline-start: 1.5rem; }
li { margin-block: 0.5rem; }
li input:not([type="radio"]) { max-width: 40%; box-sizing: border-box; }
li > * { vertical-align: middle; }
button { min-width: 2.75rem; min-height: 2.75rem; }
</style>
