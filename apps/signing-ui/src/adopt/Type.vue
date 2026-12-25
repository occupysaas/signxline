<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { t } from "../strings.ts";
import { choices, scripts } from "./fonts.ts";
import { toPng } from "./image.ts";

const emit = defineEmits<{ ready: [value: boolean] }>();
const text = ref("");
const loaded = ref<string[]>([]);
scripts().then(names => loaded.value = names);
const options = computed(() => choices(text.value, loaded.value));
const font = ref("sans-serif");
watch(text, value => {
  if (!options.value.includes(font.value)) font.value = "sans-serif";
  emit("ready", !!value.trim());
});

function png() {
  const canvas = document.createElement("canvas");
  canvas.width = 1600;
  canvas.height = 600;
  const ctx = canvas.getContext("2d")!;
  ctx.font = "240px " + font.value;
  const width = ctx.measureText(text.value).width;
  ctx.font = Math.min(240, 1400 * 240 / width) + "px " + font.value;
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillText(text.value, 800, 300);
  return toPng(canvas);
}
defineExpose({ png, font });
</script>

<template>
  <label>{{ t("ink.typed") }}
    <input v-model="text" maxlength="150" autocomplete="off" dir="auto" />
  </label>
  <label>{{ t("ink.font") }}
    <select v-model="font">
      <option v-for="name in options" :key="name">{{ name }}</option>
    </select>
  </label>
  <p dir="auto" :style="{ fontFamily: font }">{{ text }}</p>
</template>

<style scoped>
p { font-size: 2rem; overflow-wrap: anywhere; }
select { font: inherit; max-width: 100%; min-height: 44px; }
</style>
