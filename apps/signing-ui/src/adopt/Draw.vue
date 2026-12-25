<script setup lang="ts">
import { onMounted, onUnmounted, ref } from "vue";
import { t } from "../strings.ts";
import { redraw, type Point } from "./strokes.ts";
import { toPng } from "./image.ts";

const emit = defineEmits<{ preview: [png?: Promise<Blob>] }>();
const pad = ref<HTMLCanvasElement>();
const strokes: Point[][] = [];
let pointer: number | undefined;
const observer = new ResizeObserver(paint);
onMounted(() => {
  observer.observe(pad.value!);
  paint();
});
onUnmounted(() => observer.disconnect());

function paint() {
  const canvas = pad.value;
  if (!canvas) return;
  const width = Math.max(1, Math.round(canvas.clientWidth * (window.devicePixelRatio || 1)));
  redraw(canvas, strokes, width, Math.ceil(width * 0.56));
}

function point(e: PointerEvent) {
  const canvas = pad.value;
  if (!canvas) return;
  if (e.type === "pointerdown" && pointer == null) {
    emit("preview");
    pointer = e.pointerId;
    canvas.setPointerCapture?.(pointer);
    strokes.push([]);
  }
  if (pointer !== e.pointerId) return;
  const rect = canvas.getBoundingClientRect();
  strokes[strokes.length - 1].push({
    x: (e.clientX - rect.left) / rect.width, y: (e.clientY - rect.top) / rect.width, t: e.timeStamp,
  });
  paint();
}

function end(e: PointerEvent) {
  if (pointer == null || pointer !== e.pointerId) return;
  pointer = undefined;
  emit("preview", toPng(pad.value!));
}

function clear() {
  strokes.length = 0;
  pointer = undefined;
  paint();
  emit("preview");
}
</script>

<template>
  <canvas ref="pad" :aria-label="t('ink.drawn')" @pointerdown="point" @pointermove="point"
    @lostpointercapture="end" @pointerup="end" @pointercancel="end" />
  <button type="button" @click="clear">{{ t("ink.clear") }}</button>
</template>

<style scoped>
canvas {
  width: 100%;
  aspect-ratio: 100 / 56;
  touch-action: none;
  background: white;
  outline: 1px solid var(--border);
}
</style>
