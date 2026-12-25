<script setup lang="ts">
import { t } from "../strings.ts";
import { photo } from "./image.ts";

const emit = defineEmits<{ preview: [png?: Promise<Blob>] }>();
function choose(event: Event) {
  const selected = (event.target as HTMLInputElement).files?.[0];
  emit("preview", selected && photo(selected));
}
</script>

<template>
  <label>{{ t("ink.uploaded") }}
    <input type="file" accept="image/png,image/jpeg" @change="choose" />
  </label>
</template>

<style scoped>
input { max-width: 100%; background: white; color: black; }
</style>
