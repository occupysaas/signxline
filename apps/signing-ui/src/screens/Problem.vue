<!-- Why nothing can be opened, and what helps. -->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";

import { useSession } from "../session.ts";
import { t } from "../strings.ts";

const { state, busy, start, lost } = useSession();
const problem = computed(() => state.value.problem ?? "fault");
// The others stay as they are, however often one tries.
const passes = computed(() => ["offline", "too_many", "fault"].includes(problem.value));
const still = ref(false);

async function again() {
  if (busy.value) {
    return;
  }
  still.value = false;
  await start();
  still.value = true;
}

function online() {
  if (problem.value === "offline") {
    again();
  }
}

onMounted(() => window.addEventListener("online", online));
onBeforeUnmount(() => window.removeEventListener("online", online));
</script>

<template>
  <h1 tabindex="-1">{{ t(`problem.${problem}.title`) }}</h1>
  <p>{{ t(`problem.${problem}.text`) }}</p>
  <p v-if="problem === 'cookies' || problem === 'no_session'">{{ t("again") }}</p>
  <template v-if="lost.length">
    <p role="alert">{{ t("pages.lost") }}</p>
    <ul><li v-for="(name, index) in lost" :key="index">{{ name }}</li></ul>
  </template>
  <template v-if="passes">
    <p v-if="still" class="error" role="alert">{{ t("problem.still") }}</p>
    <button type="button" class="main" :aria-disabled="busy" @click="again">{{ t("retry") }}</button>
  </template>
</template>
