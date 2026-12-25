<script setup lang="ts">
import { computed, nextTick, onMounted, reactive, ref } from "vue";

import Shell from "../../src/parts/Shell.vue";
import fieldsUrl from "./fields.json?url";
import pageUrl from "./page.png";

interface Field {
  id: number;
  label: string;
  /** All four in percent of the page. */
  left: number;
  top: number;
  width: number;
  height: number;
}

interface Page {
  name: string;
  width: number;
  height: number;
  fields: Field[];
}

const page = ref<Page>();
const values = reactive<Record<number, string>>({});
const filled = computed(() => Object.values(values).filter((value) => value !== "").length);

// As the app will: first what is on the page, then its image.
onMounted(async () => {
  page.value = await (await fetch(fieldsUrl)).json();
  await nextTick();
  performance.mark("fields");
});

// The image is in the page only together with the fields, so they are there as well.
function usable() {
  // A frame's callback comes before its paint, and the timer after it.
  requestAnimationFrame(() => setTimeout(() => performance.mark("usable")));
}

function place(field: Field) {
  return {
    left: `${field.left}%`,
    top: `${field.top}%`,
    width: `${field.width}%`,
    height: `${field.height}%`,
  };
}
</script>

<template>
  <Shell>
    <template v-if="page">
      <h1>{{ page.name }}</h1>
      <div class="page">
        <img :src="pageUrl" :width="page.width" :height="page.height" alt="Page 1 of 1" @load="usable" />
        <input
          v-for="field in page.fields"
          :key="field.id"
          v-model="values[field.id]"
          :aria-label="field.label"
          :style="place(field)"
        />
      </div>
      <p role="status">{{ filled }} of {{ page.fields.length }} fields filled in</p>
    </template>
    <p v-else>Loading…</p>
  </Shell>
</template>

<style scoped>
.page {
  position: relative;
}

img {
  display: block;
  width: 100%;
  height: auto;
}

input {
  position: absolute;
  padding: 0 0.25rem;
  border: 1px solid var(--border);
  background: var(--background);
  color: var(--text);
  font: inherit;
}
</style>
