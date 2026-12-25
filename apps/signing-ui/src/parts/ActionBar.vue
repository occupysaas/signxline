<script setup lang="ts">
import { computed } from "vue";
import { label } from "../fields/order.ts";
import type { Fields } from "../fields/store.ts";
import { t } from "../strings.ts";

const props = defineProps<{ fields: Fields; card?: number; busy: boolean; editing?: string; current?: string; following?: boolean; readonly: boolean }>();
const emit = defineEmits<{ next: []; finish: []; close: [] }>();
const progress = computed(() => {
  if (props.card) return t("pages.progress", { current: String(props.card), total: String(props.fields.fields.length) });
  const { done, total } = props.fields;
  return t("pages.progress", { current: String(Math.min(total, done + 1)), total: String(total) });
});
const message = computed(() => {
  const { fields, status, waiting } = props.fields;
  for (const state of ["invalid", "unsaved"] as const) {
    const names = fields.filter(f => status[f.id] === state && (state !== "unsaved" || f.id !== props.editing || props.fields.failed.has(f.id)))
      .map(f => {
        const value = props.fields.values[f.id];
        return state === "invalid" && typeof value === "string" && ["date", "radioGroup", "list"].includes(f.kind)
          ? label(f) + " (" + value + ")" : label(f);
      });
    if (names.length) return t(`pages.${state}`, { fields: names.join(", ") });
  }
  if (waiting || Object.values(status).includes("saving")) return t("pages.save");
  return props.fields.confirmed && !Object.values(status).includes("unsaved") ? t("pages.saved") : "";
});
</script>

<template>
  <div class="bar">
    <template v-if="!readonly">
      <div>
        <span v-if="card || fields.total">{{ progress }}</span>
        <div class="hint" :class="{ error: Object.values(fields.status).includes('invalid') }" role="status">{{ message }}</div>
        <div v-if="fields.warning" class="error" role="alert">{{ fields.warning }}</div>
      </div>
      <button v-if="following || fields.next(current)" type="button" class="main" :aria-disabled="busy"
        @click="!busy && emit('next')">{{ t("pages.next") }}</button>
      <button v-else type="button" class="main" :aria-disabled="busy"
        @click="!busy && emit('finish')">{{ t("pages.finish") }}</button>
    </template>
    <button v-if="readonly && following" type="button" :disabled="busy"
      @click="emit('next')">{{ t("pages.next") }}</button>
    <button v-if="readonly" type="button" class="main" :aria-disabled="busy"
      @click="!busy && emit('close')">{{ t("close") }}</button>
  </div>
</template>

<style scoped>
.bar {
  position: sticky;
  bottom: 0;
  z-index: 3;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 0.75rem;
  background: var(--background);
  padding: 0.5rem 0;
  border-top: 1px solid var(--border);
}
.bar > div {
  max-height: 22vh;
  overflow: auto;
}
.bar button {
  margin: 0;
  width: auto;
  flex: none;
}
</style>
