<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { t } from "../strings.ts";
import { choices, missingGlyph, scripts } from "./fonts.ts";
import { toPng } from "./image.ts";

const emit = defineEmits<{ preview: [png?: Promise<Blob>, font?: string] }>();
const text = ref("");
const loaded = ref<string[]>([]);
scripts().then(names => loaded.value = names);
const options = computed(() => choices(text.value, loaded.value));
const font = ref("sans-serif");
const error = ref("");
watch([text, font], ([value, face]) => {
  emit("preview");
  error.value = "";
  if (!options.value.includes(face)) {
    font.value = "sans-serif";
    return;
  }
  if (!value) return;
  if (!/[^\s\p{Cf}\p{Default_Ignorable_Code_Point}]/u.test(value)) {
    error.value = t("ink.visible");
    return;
  }
  if (missingGlyph(value, face)) {
    error.value = t("ink.missing");
    return;
  }
  const canvas = document.createElement("canvas");
  canvas.width = 1600;
  canvas.height = 600;
  const ctx = canvas.getContext("2d")!;
  ctx.font = "240px " + font.value;
  const sizeFor = (line: string) => Math.min(240, 1400 * 240 / ctx.measureText(line).width);
  let lines = [value];
  let size = sizeFor(value);
  if (size < 70) {
    // Prefer a word boundary, then try between graphemes for unspaced names.
    const segments = new Intl.Segmenter().segment(value);
    for (const wordsOnly of [true, false]) {
      for (const { index, segment } of segments) {
        if (!index || (wordsOnly && !/\s/u.test(segment))) continue;
        const pair = [value.slice(0, index).trimEnd(), value.slice(index).trimStart()];
        const fit = Math.min(...pair.map(sizeFor));
        if (fit > size) {
          lines = pair;
          size = fit;
        }
      }
      if (size >= 70) break;
    }
  }
  // Leave at least a 12px em when a full line is shown at 240px wide.
  if (size < 70) {
    error.value = t("ink.shorter");
    return;
  }
  ctx.font = size + "px " + face;
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  lines.forEach((line, i) => ctx.fillText(line, 800, lines.length === 1 ? 300 : 300 + size * 1.2 * (i - 0.5)));
  emit("preview", toPng(canvas), face);
}, { flush: "sync" });
</script>

<template>
  <label>{{ t("ink.name") }}
    <input v-model="text" maxlength="150" autocomplete="off" dir="auto" />
  </label>
  <label>{{ t("ink.font") }}
    <select v-model="font">
      <option v-for="name in options" :key="name">{{ name }}</option>
    </select>
  </label>
  <p v-if="error" role="alert">{{ error }}</p>
</template>

<style scoped>
select { font: inherit; max-width: 100%; min-height: 44px; }
</style>
