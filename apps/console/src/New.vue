<script setup lang="ts">
import { words as section } from "./i18n";
import { onMounted, ref } from "vue";
import { LostSession, Refused } from "./api";
import { choose, create, creation, CreationExpired } from "./queue";
import { reveal, mayLeave, visible } from "./switch";

const words = section("new");

const emit = defineEmits<{ back: []; open: [id: string]; lost: [] }>();

const heading = ref<HTMLElement>();
const busy = ref(false);
const error = ref<"" | "expired" | "failed" | "uncertain">("");
const saved = ref("");

function select(event: Event) {
  error.value = "";
  const input = event.target as HTMLInputElement;
  choose(input.files?.[0]);
  input.value = "";
}
function leave() {
  if (!mayLeave(!!creation.value, !!creation.value && window.confirm(words.abandon))) return;
  choose();
  emit("back");
}
async function start() {
  if (busy.value) return;
  busy.value = true;
  error.value = "";
  try {
    saved.value = await create() ?? "";
  } catch (failure) {
    if (failure instanceof LostSession) emit("lost");
    else if (failure instanceof CreationExpired) error.value = "expired";
    else error.value = failure instanceof Refused && failure.final ? "failed" : "uncertain";
  } finally { busy.value = false; }
}
onMounted(() => reveal(heading.value));
</script>

<template>
  <button :disabled="busy" @click="leave">{{ words.back }}</button>
  <h2 ref="heading" tabindex="-1">{{ words.title }}</h2>
  <p role="status">{{ busy ? words.busy : saved ? words.saved : "" }} <bdi>{{ saved }}</bdi></p>
  <button v-if="saved" @click="emit('open', saved)">{{ words.open }}</button>
  <template v-else>
    <label>{{ words.file }} <input type="file" :disabled="busy || !!creation?.attempt" @change="select"></label>
    <p v-if="creation"><bdi>{{ visible(creation.file.name) }}</bdi></p>
    <p v-if="error" role="alert">{{ words[error] }}</p>
    <button :disabled="busy || !creation" @click="start">{{ words.create }}</button>
  </template>
</template>
