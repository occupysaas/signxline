<script setup lang="ts">
import { nextTick, ref } from "vue";
import { choose, language, languages, words } from "./i18n";

const text = words("language");
const failed = ref(false);
async function change(event: Event) {
  const menu = event.target as HTMLSelectElement;
  failed.value = !await choose(menu.value);
  await nextTick();
  menu.value = language();
}
</script>

<template>
  <label class="language">{{ text.label }}
    <select name="language" :value="language()" @change="change">
      <option v-for="one in languages" :key="one.code" :value="one.code" :lang="one.code">{{ one.beta ? text.beta({ name: one.name }) : one.name }}</option>
    </select>
  </label>
  <p v-if="failed" role="alert">{{ text.failed }}</p>
</template>
