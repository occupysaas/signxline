<script setup lang="ts">
import { ref } from "vue";
import { t } from "../strings.ts";
import { photo } from "./image.ts";

const emit = defineEmits<{ ready: [value: boolean] }>();
const preview = ref<HTMLCanvasElement>();
const error = ref(false);
let file: File | undefined;
let result: Blob;
async function choose(event: Event) {
  const selected = (event.target as HTMLInputElement).files?.[0];
  file = selected;
  emit("ready", false);
  error.value = false;
  preview.value!.hidden = true;
  if (!selected) return;
  try {
    const png = await photo(selected);
    const image = await createImageBitmap(png);
    const canvas = preview.value;
    if (file === selected && canvas) {
      canvas.width = image.width;
      canvas.height = image.height;
      canvas.getContext("2d")!.drawImage(image, 0, 0);
      canvas.hidden = false;
      result = png;
      emit("ready", true);
    }
    image.close();
  } catch {
    if (file === selected) error.value = true;
  }
}
defineExpose({ png: () => result });
</script>

<template>
  <label>{{ t("ink.uploaded") }}
    <input type="file" accept="image/png,image/jpeg" @change="choose" />
  </label>
  <p v-if="error" role="alert">{{ t("ink.error") }}</p>
  <canvas ref="preview" hidden :aria-label="t('ink.uploaded')" />
</template>

<style scoped>
canvas, input { max-width: 100%; background: white; color: black; }
</style>
