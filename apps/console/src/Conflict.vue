<script setup lang="ts">
import { words as section, number } from "./i18n";
import { computed, onMounted, ref } from "vue";
import { LostSession, type Edit } from "./api";
import { discard, isText, key, valid, reapply, stored, type Work } from "./queue";
import { label } from "./display";
import { checks, details, invitations, effect, kinds, labels, place } from "./format";
import { reveal, visible } from "./switch";

const words = section("conflict");

const props = defineProps<{ work: Work }>();
const emit = defineEmits<{ lost: []; discarded: []; retry: [] }>();

const heading = ref<HTMLElement>();
const chosen = ref<string[]>([]);
const selected = computed(() => props.work.pending.filter(e => chosen.value.includes(key(e))));
const open = computed(() => props.work.halted !== "gone" && !!props.work.fresh?.rights.includes("save"));

function describe(edit: Edit) {
  if (edit.op === "notices") return props.work.fresh ? effect(edit.value, props.work.fresh.defaults).join(" ") : "";
  if (edit.op === "person") {
    const { delivery, check } = edit;
    const parts = [edit.name, edit.email, number(edit.order)];
    if (delivery) {
      parts.push(invitations[delivery.method]);
      if (delivery.method !== "email") parts.push(delivery.address.countryCode + " " + delivery.address.number);
    }
    if (check) {
      parts.push(checks[check.method]);
      if (check.method !== "none") parts.push(...check.numbers);
    }
    return visible(parts.join(" · "));
  }
  if (edit.op === "place") return [label(kinds, edit.type), place.page(edit.page), place.at(edit.box.x, edit.box.y)].join(" · ");
  if (edit.op === "properties" || edit.op === "duplicate" || edit.op === "delete") {
    const field = props.work.fresh?.fields.find(f => f.id === edit.id);
    if (!field) return words.absent;
    return visible([label(kinds, field.type), edit.op === "properties" ? edit.label : field.label, place.page(field.page)].join(" · "));
  }
  if (!("id" in edit)) return "";
  const all = edit.op === "removePerson" ? props.work.fresh?.people : props.work.fresh?.documents;
  return visible(all?.find(one => one.id === edit.id)?.name ?? edit.id);
}
async function apply() {
  const fresh = props.work.fresh;
  if (!fresh) return;
  try {
    await reapply(fresh, selected.value);
  } catch (error) {
    if (error instanceof LostSession) emit("lost");
  }
}
function drop() {
  discard(props.work.id);
  emit("discarded");
}
onMounted(() => reveal(heading.value));
</script>

<template>
  <section role="group" aria-labelledby="conflict">
    <h3 id="conflict" ref="heading" tabindex="-1">{{ words.title }}</h3>
    <p>{{ words[work.halted!] }}</p>
    <p v-if="work.fresh && !open">{{ words.locked }}</p>
    <p v-if="work.halted !== 'gone' && !work.fresh" role="alert">
      {{ words.unloaded }} <button type="button" @click="emit('retry')">{{ words.retry }}</button>
    </p>
    <form @submit.prevent="apply">
      <section v-for="(edit, i) in work.pending" :key="i">
        <h4>{{ labels[edit.op] }}</h4>
        <template v-if="edit.op === 'person'">
          <p v-for="p in work.fresh?.people.filter(p => p.id === edit.id)" :key="p.id">
            {{ words.current }} · {{ visible(p.name) }} · {{ visible(p.email) }} · {{ number(p.order) }} · {{ details(p) }}
          </p>
          <p>{{ words.yours }} · {{ describe(edit) }}</p>
        </template>
        <template v-else-if="edit.op === 'setBrand'">
          <p v-if="work.fresh">{{ words.current }} · {{ visible(work.fresh.brand?.name ?? words.noneSignxline) }}</p>
          <p>{{ words.yours }} · {{ visible(work.base?.brands?.find(b => b.id === edit.value)?.name ?? edit.value) }}</p>
          <p v-if="work.fresh?.brandLock">{{ words.theBrandIsLocked }}</p>
          <p v-else-if="work.fresh && !work.fresh.brands?.some(b => b.id === edit.value)">{{ words.thisBrandIsUnavailable }}</p>
        </template>
        <p v-else-if="!isText(edit)">{{ describe(edit) }}</p>
        <div v-else class="versions">
          <div v-if="work.fresh"><strong>{{ words.current }}</strong>
            <p><bdi>{{ visible(stored(work.fresh, edit.op)) || words.empty }}</bdi></p></div>
          <div><strong>{{ words.yours }}</strong>
            <p><bdi>{{ visible(edit.value) || words.empty }}</bdi></p></div>
        </div>
        <label v-if="open && isText(edit) && edit.op === 'setMessage'">{{ labels.setMessage }}
          <textarea v-model="edit.value" :aria-invalid="!valid(edit)" />
          <span v-if="!valid(edit)" role="alert">{{ words.long }}</span>
        </label>
        <label v-if="open && (edit.op !== 'setBrand' || (!work.fresh?.brandLock && work.fresh?.brands?.some(b => b.id === edit.value)))"><input v-model="chosen" type="checkbox" :value="key(edit)" /> {{ words.use({ name: labels[edit.op] }) }}</label>
      </section>
      <button v-if="open" :disabled="!selected.length || !selected.every(valid)">{{ words.apply }}</button>
      <button type="button" @click="drop">{{ words.discard }}</button>
    </form>
  </section>
</template>

<style scoped>
.versions { display: grid; gap: 1rem; grid-template-columns: repeat(auto-fit, minmax(min(100%, 16rem), 1fr)); }
p { white-space: pre-wrap; }
label { display: block; padding-block: .5rem; }
</style>
